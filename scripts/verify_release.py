"""Offline consistency checks for the built Windows release. Python stdlib only.

Run from the repository root after scripts/package.ps1. This examines the
published copies, without extracting files, opening a workspace, or running the
executable. The visual and geometry tests are separate.
"""
import argparse
import base64
import csv
import hashlib
import io
import json
import math
import re
import statistics
import struct
import zipfile
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
PACKAGE = "UW-Vision-Studio"
EXE = f"{PACKAGE}.exe"


def check(condition, description):
    if not condition:
        raise ValueError(description)


def csv_rows(raw):
    return list(csv.DictReader(io.StringIO(raw.decode("utf-8-sig"))))


def check_performance(csv_raw, json_raw):
    table = csv_rows(csv_raw)
    records = json.loads(json_raw)["results"]
    check(len(table) == len(records) == 8, "Expected both layouts at four qualities")
    intervals = 0
    labels = set()
    fingerprints = set()
    for row, case in zip(table, records):
        gaps = case["gaps_ms"]
        check(len(gaps) == int(row["intervals"]) and all(v > 0 for v in gaps), "Frame count")
        intervals += len(gaps)
        seconds = sum(gaps) / 1000
        target = case["target_fps"]
        name = row["case_name"]
        labels.add((case["channels"], case["quality"]))
        fingerprints.add(case["layout"])
        check(seconds >= 48 and case["requested_seconds"] == 48, f"{name} duration")
        check(row["resolution"] == "x".join(map(str, case["resolution"])), name)
        check(int(row["channels"]) == case["channels"] and case["main"] == 1, name)
        check(int(row["target_fps"]) == target, f"{name} target")
        check(int(row["gaps_over_1_5_periods"]) == sum(v > 1500 / target for v in gaps), name)
        values = {
            "seconds": seconds,
            "fps": len(gaps) / seconds,
            "median_ms": statistics.median(gaps),
            "p95_ms": sorted(gaps)[math.ceil(len(gaps) * 0.95) - 1],
            "max_ms": max(gaps),
        }
        for k, v in values.items():
            check(abs(float(row[k]) - v) <= 0.005001, f"{name} CSV {k}")
            if k in case:
                check(math.isclose(case[k], v, abs_tol=1e-6), f"{name} JSON {k}")
    check(labels == {(n, q) for n in (9, 10) for q in range(4)}, "Benchmark combinations")
    check(len(fingerprints) == 2, "Unexpected layout changes between quality presets")
    print(f"Performance  {intervals:,} raw intervals match the eight CSV rows")


def check_equipment(plan, raw, filename):
    devices = plan["units"] + plan["lamps"]
    table = csv_rows(raw)
    check(len(table) == len(devices), f"{filename} equipment count")
    check(len(set(x["编号"] for x in table)) == len(devices), f"{filename} duplicate IDs")
    for d, row in zip(devices, table):
        label = f"{filename} {d['id']}"
        params = d.get("camera") or d["light"]
        check(row["编号"] == d["id"] and params["name"] == row["型号"], label)
        pose = d["pose"]
        values = pose["xyz"] + pose["angles"]
        cols = ["X mm", "Y mm", "Z mm", "左偏航 °", "下俯 °", "滚转 °"]
        for k, v in zip(cols, values):
            check(abs(float(row[k]) - v) <= 0.051, f"{label} {k}")
        if "light" in d:
            check(row["用途"] == "补光" and row["基准"] == "出光面中心", label)
            check(abs(float(row["灯具调光 %"]) - 100 * d["power"]) <= 0.051, label)
            continue
        role = "独立主视" if d["main"] else "环视"
        check(row["用途"] == role and row["基准"] == "后端面中心", label)
        yaw, pitch, _ = map(math.radians, pose["angles"])
        axis = (math.cos(yaw) * math.cos(pitch), math.sin(yaw) * math.cos(pitch), -math.sin(pitch))
        offset = float(row["距后端光心 mm"])
        for a, p, s in zip("XYZ", pose["xyz"], axis):
            check(abs(p + offset * s - float(row[f"光心 {a} mm"])) < 0.02, label)
    return len(devices)


def check_cases(read):
    archive = read("examples/ARV-2500.uwv")
    check(archive[:4] == b"UWV1", "Missing project signature")
    check(struct.unpack_from("<Q", archive, 4)[0] == len(archive) - 12, "Unexpected project size")
    check(archive == (ROOT / "assets/initial.uwv").read_bytes(), "Embedded sample mismatch")
    project = json.loads(archive[12:])
    results = json.loads(read("examples/results.json"))
    check(project["current"] == 1 and len(project["studies"]) == 2, "Missing example study")
    check(len(results["layouts"]) == 15 and len(results["solver"]) == 2, "Layout count")
    files = set()
    equipment = 0
    for n, s in enumerate(results["solver"]):
        key = str(n)
        study = project["studies"][key]
        baseline = project["plans"][n]
        check(baseline == study["source"], "Source layout mismatch")
        check(s["group"] == "AB"[n], "Unexpected example order")
        output = study["output"]
        for k in ("min", "candidates", "tested"):
            check(s[k] == output[k], f"Stored solver value {k}")
        selected = project["preview"] if n == project["current"] else project["viewed"][key]
        rows = [r for r in results["layouts"] if r["group"] == s["group"]]
        check(len(rows) == len(output["rows"]) + 1, "Missing proposal")
        check([i for i, r in enumerate(rows) if r["recommended"]] == [selected + 1], "Default row")
        check([i for i, r in enumerate(rows) if r["original"]] == [0], "Missing original")
        good = []
        for i, row in enumerate(rows):
            file = "examples/" + row["file"]
            files.add(file)
            case = output["rows"][i - 1] if i else {"plan": baseline, "near": study["base_near"]}
            plan, stats = case["plan"], case["near"]
            # The project serializes coordinates as f32. The general JSON value
            # uses a widening f64 conversion. Verify the underlying f32 bits.
            def normalized(score):
                if isinstance(score, dict):
                    return {key: struct.pack("<3f", *v) if key == "first" and v is not None
                            else normalized(v) for key, v in score.items()}
                if isinstance(score, list):
                    return [normalized(v) for v in score]
                return score

            check(normalized(stats) == normalized(row["near"]), file)
            count = row["surround_cameras"]
            check(sum(u["enabled"] and not u["main"] for u in plan["units"]) == count, file)
            check(sum(u["main"] for u in plan["units"]) == row["main_cameras"] == 1, file)
            check(len(plan["lamps"]) == row["lamps"], file)
            check(stats["samples"] == sum(stats["counts"]), file)
            blind = 100 * stats["counts"][0] / stats["samples"]
            check(math.isclose(blind, row["near_blind_pct"], abs_tol=1e-6), file)
            if i:
                check(not row["issues"], f"{file} assembly warning")
                if blind <= s["constraints"]["tolerance"]:
                    good.append(count)
            surfaces = dict(row["maps"])
            for target in (["Wall"] if n == 0 else ["Wall", "Floor", "Sphere"]):
                score = surfaces[target]
                check(score["samples"] == 641 * 321 and score["counts"][0] == 0, file)
            equipment += check_equipment(plan, read(file), file)
        check(min(good) == s["recommended"] == rows[selected + 1]["surround_cameras"], "Recommendation")
        html = read(f"examples/UW-Assessment-{n + 1:02}.html").decode("utf-8")
        check("<script" not in html.lower() and html.count("<article>") == 7, "Report pages")
        check(f"{s['recommended']} 台环视" in html, "Report camera count")
        check(f"{rows[selected+1]['near_blind_pct']:.2f}%" in html, "Report blind rate")
        sources = re.findall(r'(?:src|href)="([^"]*)"', html)
        check(len(sources) >= 12, "Missing report images")
        for src in sources:
            check(src.startswith("data:image/png;base64,"), "External reference in report")
            png = base64.b64decode(src.split(",", 1)[1], validate=True)
            check(png.startswith(b"\x89PNG\r\n\x1a\n") and png[-8:-4] == b"IEND", "PNG payload")
        print(f"Example {s['group']}    {len(rows)} layouts, {len(sources)} embedded images, "
              f"minimum {s['min']}, recommended {s['recommended']}")
    check(len(files) == 15, "Duplicate layout paths")
    track = json.loads(read("examples/inspection-48s.json"))
    check(track["rate"] == 60 and len(track["poses"]) == 2881, "Inspection track")
    print(f"Equipment    {equipment} camera or lamp rows matched to archived layouts")
    return files



def verify_docx(read):
    import xml.etree.ElementTree as etree
    w = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
    with zipfile.ZipFile(io.BytesIO(read("examples/UW-Vision-Report.docx"))) as doc:
        check(doc.testzip() is None, "Word CRC")
        xml = {n: etree.fromstring(doc.read(n)) for n in doc.namelist() if n.endswith((".xml", ".rels"))}
        check(all(a.attrib.get("TargetMode") != "External" for root in xml.values()
                  for a in root.iter()), "Unexpected external document link")
        styles = {v.get(w+"styleId"): v for v in xml["word/styles.xml"].iter(w+"style")}
        for k in ["Normal", "Heading1", "Heading2", "Title"]:
            check(styles[k].find(".//"+w+"rFonts").get(w+"eastAsia") == "宋体", k+" font")
            check(styles[k].find(".//"+w+"color").get(w+"val") == "000000", k+" color")
        normal = styles["Normal"]
        check(normal.find(".//"+w+"sz").get(w+"val") == "24", "Body text size")
        check(normal.find(".//"+w+"spacing").get(w+"line") == "312", "Body line spacing")
        check(normal.find(".//"+w+"ind").get(w+"firstLineChars") == "200", "Body indent")
        content = xml["word/document.xml"]
        text = "".join(content.itertext())
        figures = [n for n in doc.namelist() if n.startswith("word/media/")]
        check(len(figures) == 34 and len(list(content.iter(w+"drawing"))) == len(figures),
              "Embedded image count")
        check(len(list(content.iter(w+"tbl"))) == 13, "Editable Word tables")
        check(all(term in text for term in ["水平环视", "全方向覆盖", "4.63%", "4.75%", "22.63%",
              "C04", "GY-H12Z-1835DHX10", "500 m 定制", "SW-S97K8-2D6X10-WJ-500",
              "可见且照度达标", "单路故障", "UW Vision Studio 0.7.0"]), "Report facts")
        for i in range(1,19):
            check(f"图 {i}　" in text, "Missing figure caption")
        for n in figures:
            png = doc.read(n)
            check(png[:8] == b"\x89PNG\r\n\x1a\n" and png[-8:-4] == b"IEND", n)
        print(f"Word         13 editable tables, {len(figures)} images, 18 captions, XML and styles valid")


def verify_streams(read):
    paths = set()

    def get(name):
        path = "examples/videos/" + name
        paths.add(path)
        return read(path)

    manifest = json.loads(get("take/recording.uwrec"))
    project = read("examples/ARV-2500.uwv")
    check(get("project.uwv") == get("take/project.uwv") == project, "Video project mismatch")
    slots = [f"C{i:02}" for i in range(1,10)] + ["M01"]
    check(manifest.get("inputs", 1023) == 1023, "Recording selection includes all ten slots")
    check(manifest["slots"] == slots and manifest["quality"] == 0 and manifest["fps"] == 15
          and manifest["source"] == "仿真", "Offline take metadata")
    lines = get("take/index.jsonl").splitlines()
    check(len(lines) == 30, "Offline take length")
    for i, raw in enumerate(lines):
        row = json.loads(raw)
        t = round(i * 1_000_000/15)
        check(row["index"] == i and row["t_us"] == t and row["mask"] == 0, "Recording clock")
        check(row["camera_pts"] == [row["position_us"]]*10, "Missing sample video frame")
        check(abs(row["position_us"] - t) <= 1, "Unexpected clock offset")
    hashes = set()
    for channel in slots:
        video = get(channel+".mp4")
        check(video[4:8] == b"ftyp" and b"avc1" in video and b"soun" not in video, channel)
        hashes.add(hashlib.sha256(video).hexdigest())
        matte = get(channel+"-mask.png")
        check(struct.unpack_from(">2I2B", matte, 16) == (640,360,8,0), "Incorrect grayscale mask")
    check(len(hashes) == 10, "Duplicate MP4 streams")
    for subdir in ["fusion"]+[f"sensor-{i:02}" for i in range(1,11)]:
        shape = tuple(manifest["overview"]) if subdir == "fusion" else (384,216)
        for i in range(30):
            png = get(f"take/{subdir}/{i:08}.png")
            check(png[:8] == b"\x89PNG\r\n\x1a\n" and png[-8:-4] == b"IEND" and
                  struct.unpack_from(">2I", png, 16) == shape, f"{subdir} frame {i}")
    print("Video        10 distinct MP4 streams, 10 masks, 30 groups of 11 PNGs, two matched projects")
    return paths


def verify_calibration(read):
    rows = csv_rows(read("examples/rays-synthetic-640x360.csv"))
    result = json.loads(read("examples/intrinsics.json"))
    check([result["width"], result["height"]] == [640,360] and len(result["k"]) == 4,
          "Intrinsic parameters")
    stats = result["residuals"]
    check(stats["test"] == sum(int(r["check"]) == 1 for r in rows) == 33, "Test points")
    check(stats["train"] == len(rows) - stats["test"] == 132, "Training points")
    check(0 <= stats["holdout"] < 0.01 and 0 <= stats["rms"] < 0.01, "Synthetic residuals")
    print("Calibration  132 fitting points plus 33 independent synthetic controls")


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--complete", action="store_true", help="Require video and machine data")
    opts = args.parse_args()
    archive = ROOT / "dist" / f"{PACKAGE}-win-x64.zip"
    with zipfile.ZipFile(archive) as z:
        def read(name):
            return z.read(f"{PACKAGE}/{name}")

        required = {
            EXE, "使用指南.md", "快速开始.txt", "THIRD-PARTY-NOTICES.txt",
            "examples/ARV-2500.uwv", "examples/results.json", "examples/inspection-48s.json",
            "examples/UW-Assessment-01.html", "examples/UW-Assessment-02.html",
            "更新记录.md", "examples/UW-Vision-Report.docx",
            "examples/rays-synthetic-640x360.csv", "examples/intrinsics.json",
        }
        required |= check_cases(read)
        required |= verify_streams(read)
        verify_docx(read)
        verify_calibration(read)
        optional = {"操作演示.mp4", "操作图解.html", "examples/performance.json", "examples/performance.csv"}
        for name in z.namelist():
            check(name.startswith(PACKAGE + "/") and ".." not in name.split("/") and
                  "\\" not in name and ":" not in name, f"Invalid release member {name}")
        actual = {path.removeprefix(PACKAGE + "/") for path in z.namelist()}
        check(len(z.infolist()) == len(actual), "Duplicate archive members")
        check(required <= actual <= required | optional, "Unexpected release contents")
        if opts.complete:
            check(actual == required | optional, "Missing video or performance records")
        if "examples/performance.json" in actual:
            check_performance(read("examples/performance.csv"), read("examples/performance.json"))
        if "操作演示.mp4" in actual:
            video = read("操作演示.mp4")
            check(video[4:8] == b"ftyp" and b"avc1" in video and b"tx3g" in video, "MP4 tracks")
            check(video == (ROOT / "out/tour/UW-Vision-Studio.mp4").read_bytes(), "Packaged video")
        if "操作图解.html" in actual:
            guide = read("操作图解.html").decode("utf-8")
            images = re.findall(r'image:"data:image/png;base64,([^"]+)"', guide)
            check(guide.count('{tab:"') == 12 and len(images) == len(set(images)) == 11,
                  "Guide topics and unique screenshots")
            names = re.findall(r'image:"([a-z0-9-]+\.png)"',
                               (ROOT / "docs/guide/template.html").read_text("utf8"))
            check(len(names) == len(images), "Guide source figures")
            for name, data in zip(names, images):
                png = base64.b64decode(data, validate=True)
                check(png == (ROOT / "docs/guide" / name).read_bytes() and
                      struct.unpack_from(">2I", png, 16) == (1440, 900), name)
            cues = json.loads(re.search(r'^const cues=(\[.*\]);', guide, flags=re.M)[1])
            subtitles = (ROOT / "out/tour/tour.srt").read_text("utf8").strip().split("\n\n")
            check(len(cues) == len(subtitles) == 33, "Guide and SRT cue counts")
            for (start, line), block in zip(cues, subtitles):
                header, stamp, text = block.splitlines()
                hours, minutes, sec = stamp.split(" ")[0].replace(",", ".").split(":")
                real = int(hours) * 3600 + int(minutes) * 60 + float(sec)
                check(text == line and abs(real - start) < 0.0001, f"Guide video cue {header}")
            print("Guide        12 topics, 11 embedded screenshots and 33 timed captions")
            check("操作演示.mp4" in guide and "../../dist" not in guide, "Guide paths")
            for link in re.findall(r'(?:src|href)="([^"]+)"', guide):
                check(link in actual, f"Guide target missing {link}")
        for file in sorted(actual):
            check(read(file) == (ROOT / "dist" / PACKAGE / file).read_bytes(), file)
        check(read(EXE)[:2] == b"MZ", "Windows executable")
        print(f"Bundle       {len(actual)} files identical in the directory and ZIP")
        print(f"EXE SHA256   {hashlib.sha256(read(EXE)).hexdigest()}")
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    checksum = archive.with_suffix(".zip.sha256")
    if opts.complete or checksum.is_file():
        check(checksum.read_text("ascii").strip() == f"{digest}  {archive.name}",
              "Published archive checksum mismatch")
    print(f"ZIP SHA256   {digest}")


if __name__ == "__main__":
    main()
