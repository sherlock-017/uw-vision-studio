"""Exercise RTSP inputs through FFmpeg using an in-memory local H.264 test card.

No network camera, firewall rule or external service is required. Bind only to
127.0.0.1, close the first connection on purpose and verify a new connection
supplies frames after the gap.
"""
from argparse import ArgumentParser
from base64 import b64encode
import json
import os
from pathlib import Path
import re
import socketserver
import struct
import subprocess
import threading
import time


def fixture():
    data = subprocess.check_output([
        os.environ.get("UW_VISION_FFMPEG", "ffmpeg"), "-nostdin", "-hide_banner",
        "-loglevel", "error", "-f", "lavfi", "-i",
        "testsrc2=size=640x360:rate=25", "-t", "4", "-an",
        "-c:v", "libx264", "-preset", "ultrafast", "-threads", "2",
        "-bf", "0", "-g", "10", "-pix_fmt", "yuv420p",
        "-x264-params", "slices=1", "-f", "h264", "pipe:1"])
    return tuple(n for n in re.split(b"\x00\x00\x00?\x01", data) if n)


def rtp_payloads(nal):
    if len(nal) < 1200:
        yield nal, True
        return
    for i in range(1, len(nal), 1196):
        end = (i + 1196) >= len(nal)
        yield bytes(((nal[0] & 0xE0) | 28,
                     (nal[0] & 31) | (128 if i == 1 else 0) |
                     (64 if end else 0))) + nal[i:i+1196], end


class Source(socketserver.StreamRequestHandler):
    def handle(self):
        self.connection.settimeout(15)
        try:
            self.serve()
        except (ConnectionError, TimeoutError, OSError):
            pass

    def serve(self):
        nals = self.server.nals
        params = ",".join(b64encode(next(
            n for n in nals if n[0] & 31 == i)).decode() for i in (7, 8))
        sdp = (
            "v=0\r\no=- 11 1 IN IP4 127.0.0.1\r\ns=Local fixture\r\n"
            "c=IN IP4 127.0.0.1\r\nt=0 0\r\na=control:*\r\n"
            "m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\n"
            f"a=fmtp:96 packetization-mode=1;sprop-parameter-sets={params}\r\n"
            "a=control:trackID=0\r\n"
        )
        while True:
            cmd = self.rfile.readline(4096).split()
            if not cmd:
                return
            cseq = "1"
            while True:
                line = self.rfile.readline(4096).strip()
                if not line:
                    break
                if line.startswith(b"CSeq:"):
                    cseq = line.split(b":")[1].strip().decode()
            head = f"RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\n"
            content = ""
            if cmd[0] == b"OPTIONS":
                head += "Public: OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN\r\n"
            elif cmd[0] == b"DESCRIBE":
                head += f"Content-Base: {self.server.url}/\r\n"
                head += f"Content-Type: application/sdp\r\nContent-Length: {len(sdp)}\r\n"
                content = sdp
            elif cmd[0] == b"SETUP":
                head += ("Transport: RTP/AVP/TCP;unicast;interleaved=0-1\r\n"
                         "Session: 01237788;timeout=30\r\n")
            elif cmd[0] == b"PLAY":
                head += ("Session: 01237788\r\nRange: npt=0.000-\r\n"
                         f"RTP-Info: url={self.server.url}/trackID=0;seq=10;rtptime=0\r\n")
            else:
                return
            self.wfile.write((head + "\r\n" + content).encode())
            if cmd[0] == b"PLAY":
                break
        with self.server.lock:
            self.server.plays += 1
            limited = self.server.plays <= self.server.channels
        seq, frame = 10, 0
        epoch = time.monotonic()
        for nal in nals * (3 + self.server.seconds // 4):
            video = nal[0] & 31 in (1, 5)
            for payload, end in rtp_payloads(nal):
                marker = 128 if video and end else 0
                packet = struct.pack("!BBHII", 128, 96 | marker, seq & 65535,
                                     frame * 3600, 123456) + payload
                self.wfile.write(b"$\x00" + struct.pack("!H", len(packet)) + packet)
                seq += 1
            if video:
                frame += 1
                if limited and frame == 50:
                    return
                time.sleep(max(0, epoch + frame / 25 - time.monotonic()))


if __name__ == "__main__":
    args = ArgumentParser()
    args.add_argument("binary", type=Path)
    args.add_argument("out", type=Path)
    args.add_argument("--channels", default=1, type=int)
    args.add_argument("--backend", default=1, type=int)
    args.add_argument("--quality", default=0, type=int, choices=range(4))
    args.add_argument("--seconds", default=0, type=int, help="0 for a short disconnect check, or 10 to 600 s for a sustained run")
    args.add_argument("--sync-ms", default=20, type=int, choices=range(1,21))
    config = args.parse_args()
    if config.seconds and not 10 <= config.seconds <= 600:
        args.error("duration must be zero or between 10 and 600")
    with socketserver.ThreadingTCPServer(("127.0.0.1", 0), Source) as server:
        server.daemon_threads = True
        server.channels = config.channels
        server.seconds = config.seconds
        server.url = f"rtsp://127.0.0.1:{server.server_address[1]}/card"
        server.plays = 0
        server.lock = threading.Lock()
        server.nals = fixture()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        config.out.mkdir(parents=True, exist_ok=True)
        cmd = [str(config.binary.resolve()), "--media-test", "--out",
               str(config.out.resolve()), "--channels", str(config.channels),
               "--quality", str(config.quality), "--backend", str(config.backend),
               "--seconds", str(config.seconds), "--sync-ms", str(config.sync_ms),
               "--reconnect", "--input", server.url]
        try:
            proc = subprocess.run(cmd, timeout=55+config.seconds,
                                  env=dict(os.environ, UW_VISION_HOME=str(
                                      config.out.resolve() / "user")),
                                  creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        finally:
            server.shutdown()
        report = config.out / "media.json"
        if report.is_file():
            print(report.read_text(encoding="utf8"))
        if proc.returncode:
            for name in ("error.log", "crash.log"):
                f = config.out / "user" / name
                if f.is_file():
                    print(f.read_text(encoding="utf8"))
        proc.check_returncode()
        assert server.plays >= config.channels + 1
        check = json.loads(report.read_text(encoding="utf8"))
        assert check["pixel_exact"] and check["recovered"]
        assert check["max_skew_us"] <= config.sync_ms * 1000
        audit = json.loads((config.out / "field.json").read_text(encoding="utf8"))
        take = json.loads((config.out / "recorded.json").read_text(encoding="utf8"))
        assert audit["groups"] > audit["complete_groups"] > 0
        assert audit["complete_groups"] == check["frames"]
        assert len(take["channels"]) == len(audit["channels"]) == config.channels
        assert take["groups"] == take["complete_groups"] == check["recorded"]
        stats_to_check = [audit, take]
        if config.seconds:
            after = json.loads((config.out / "after-6s.json").read_text(encoding="utf8"))
            stats_to_check.append(after)
            assert after["groups"] >= after["complete_groups"] > 0
            print("After 6s", {key: after[key] for key in (
                "groups", "complete_groups", "empty_groups", "spread_p95_ms",
                "spread_max_ms", "observed_groups_per_second")})
        for stats in stats_to_check:
            assert stats["tolerance_ms"] == config.sync_ms
            if config.channels > 1:
                assert 0 <= stats["spread_p95_ms"] <= stats["spread_max_ms"] <= config.sync_ms * 2
            for c in stats["channels"]:
                assert 0 <= c["abs_error_p95_ms"] <= c["abs_error_max_ms"] <= config.sync_ms
