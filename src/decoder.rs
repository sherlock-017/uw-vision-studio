//! A decoder per input. Pipe frames out of FFmpeg, capture filtered PTS from
//! showinfo, never pass media URLs to a shell or expose decoder stderr in logs.
use crate::{
    analysis::Flag,
    gpu::QUALITY,
    model::{MAX_CAM, Plan},
    video::{ColorFrame, FrameSource, Request},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};
pub const DECODERS: [&str; 4] = ["自动", "CPU", "D3D11VA", "CUDA"];
pub const TOLERANCE: u64 = 20_000;
#[derive(Clone, Default, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(default)]
pub struct Binding {
    pub id: String,
    pub addr: String,
    pub enabled: bool,
    pub offset: i64,
    pub matte: Option<PathBuf>,
}
impl Binding {
    pub fn live(&self) -> bool {
        let s = self.addr.to_ascii_lowercase();
        s.starts_with("rtsp://") || s.starts_with("rtsps://")
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(self.offset.unsigned_abs() <= 60000, "同步修正限于 ±60 s");
        ensure!(
            !self.addr.is_empty()
                && self.addr.len() < 8192
                && !self.addr.chars().any(char::is_control),
            "输入为空或地址无效"
        );
        if self.live() {
            ensure!(
                self.addr
                    .split_once("://")
                    .is_some_and(|(_, t)| !t.is_empty() && !t.starts_with('/')),
                "RTSP 地址缺少主机"
            );
        } else {
            let p = Path::new(&self.addr);
            ensure!(p.is_absolute() && p.is_file(), "{} 未找到本地文件", self.id);
            let ext = p
                .extension()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            ensure!(
                [
                    "mp4", "mkv", "mov", "avi", "ts", "m4v", "webm", "h264", "h265", "hevc",
                    "m2ts", "flv", "mpg", "mpeg"
                ]
                .contains(&ext.as_str()),
                "请选择单个视频文件"
            );
        }
        Ok(())
    }
}
fn read_mask(path: &Path, w: u32, h: u32) -> Result<Vec<u8>> {
    let mut reader = png::Decoder::new(BufReader::new(std::fs::File::open(path)?)).read_info()?;
    let i = reader.info();
    let (a, b) = (i.width as usize, i.height as usize);
    ensure!(
        a > 0
            && b > 0
            && a <= 8192
            && b <= 8192
            && a * b <= 36_000_000
            && i.bit_depth == png::BitDepth::Eight
            && i.color_type == png::ColorType::Grayscale,
        "请使用 8 位灰度 PNG，白色参与融合，黑色排除"
    );
    let mut image = vec![0; a * b];
    reader.next_frame(&mut image)?;
    let mut mask = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h as usize {
        let row = (2 * y + 1) * b / (2 * h as usize) * a;
        for x in 0..w as usize {
            let sample = image[row + (2 * x + 1) * a / (2 * w as usize)];
            mask.push(if sample >= 128 { 255 } else { 0 });
        }
    }
    Ok(mask)
}
pub fn ffmpeg() -> Result<PathBuf> {
    let file = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let mut paths = Vec::new();
    if let Some(v) = std::env::var_os("UW_VISION_FFMPEG") {
        paths.push(PathBuf::from(v));
    }
    if let Ok(app) = std::env::current_exe()
        && let Some(dir) = app.parent()
    {
        paths.push(dir.join("tools").join(file));
    }
    if let Some(var) = std::env::var_os("PATH") {
        paths.extend(
            std::env::split_paths(&var)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(file)),
        );
    }
    paths
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file())
        .context("找不到 FFmpeg。请将 ffmpeg.exe 放在程序旁的 tools 目录或加入 PATH")
}
pub fn quiet(path: &Path) -> Command {
    let mut c = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c
}
pub struct Frame {
    pub pts: u64,
    pub bytes: Vec<u8>,
}
#[derive(Default, Clone)]
pub struct Status {
    pub message: String,
    pub count: usize,
    pub dropped: usize,
    pub restarts: usize,
    pub pts: Option<u64>,
    pub end: bool,
    pub error: bool,
    pub backend: String,
    pub duration: Option<f32>,
}
type Process = Arc<Mutex<Option<Child>>>;
#[derive(Default)]
struct Shared {
    frames: VecDeque<Frame>,
    state: Status,
}
struct ContextIn {
    matte: Option<Vec<u8>>,
    stop: Flag,
    pipe: Process,
    queue: Arc<Mutex<Shared>>,
    epoch: Instant,
    seek: u64,
    binding: Binding,
    quality: usize,
    backend: usize,
    executable: PathBuf,
    cap: usize,
}
fn seconds(text: &str) -> Option<f32> {
    let mut it = text.trim().split(':');
    let mut next = || {
        it.next()?
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|x| x.is_finite() && *x >= 0.)
    };
    Some(next()? * 3600. + next()? * 60. + next()?)
}
fn pts(s: &str) -> Option<i64> {
    if !s.contains("showinfo") {
        return None;
    }
    let v = s
        .split_once("pts_time:")?
        .1
        .split_whitespace()
        .next()?
        .parse::<f64>()
        .ok()?;
    (v.is_finite() && v.abs() <= 1e8).then_some((v * 1e6).round() as i64)
}
fn stop_child(handle: &Process) {
    if let Ok(mut h) = handle.lock()
        && let Some(child) = h.as_mut()
    {
        let _ = child.kill();
    }
}
impl ContextIn {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    fn update(&self, f: impl FnOnce(&mut Status)) {
        if let Ok(mut shared) = self.queue.lock() {
            f(&mut shared.state);
        }
    }
    fn command(&self, backend: usize, start: u64) -> Command {
        let (_, w, h, fps) = QUALITY[self.quality];
        let mut cmd = quiet(&self.executable);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd.args([
            "-nostdin",
            "-hide_banner",
            "-nostats",
            "-loglevel",
            "verbose",
            "-threads",
            "2",
            "-filter_threads",
            "1",
        ]);
        if backend != 1 {
            cmd.args([
                "-hwaccel",
                match backend {
                    2 => "d3d11va",
                    3 => "cuda",
                    _ => "auto",
                },
            ]);
        }
        if self.binding.live() {
            cmd.args([
                "-rtsp_transport",
                "tcp",
                "-timeout",
                "5000000",
                "-fflags",
                "+genpts",
                "-analyzeduration",
                "180000",
                "-probesize",
                "3000000",
            ]);
        } else {
            cmd.args(["-protocol_whitelist", "file,pipe"]);
            if start > 0 {
                cmd.arg("-ss").arg(format!("{:.6}", start as f64 / 1e6));
            }
        }
        cmd.arg("-i")
            .arg(&self.binding.addr)
            .args(["-map", "0:v:0", "-an", "-sn", "-dn"]);
        let cadence = if self.binding.live() {
            String::new()
        } else {
            format!("fps={fps},")
        };
        cmd.arg("-vf").arg(format!("setpts=PTS-STARTPTS,{cadence}scale={w}:{h}:flags=bilinear,format=rgba,showinfo=checksum=0"));
        cmd.args([
            "-threads",
            "1",
            "-fps_mode",
            "passthrough",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ]);
        cmd
    }
    fn push(&self, mut frame: Frame) -> bool {
        let cap = self.cap;
        while !self.stopped() {
            {
                let Ok(mut queue) = self.queue.lock() else {
                    return false;
                };
                if queue.frames.len() >= cap && self.binding.live() {
                    queue.frames.pop_front();
                    queue.state.dropped += 1;
                }
                if queue.frames.len() < cap {
                    queue.state.count += 1;
                    queue.state.message = "运行".into();
                    if queue.state.backend == "自动识别中" {
                        queue.state.backend = "未识别".into();
                    }
                    queue.state.error = false;
                    if self.binding.live()
                        && let Some(prev) = queue.state.pts
                    {
                        frame.pts = frame.pts.max(prev.saturating_add(1));
                    }
                    queue.state.pts = Some(frame.pts);
                    queue.frames.push_back(frame);
                    return true;
                }
            }
            thread::sleep(Duration::from_millis(4));
        }
        false
    }
    fn decode(&self, backend: usize) -> Result<usize> {
        let live = self.binding.live();
        let offset = self.binding.offset * 1000;
        let start = if live {
            0
        } else {
            (self.seek as i64 - offset).max(0) as u64
        };
        let (_, w, h, _) = QUALITY[self.quality];
        self.update(|s| {
            s.message = "连接中".into();
            s.backend = if backend == 1 {
                "CPU"
            } else {
                "自动识别中"
            }
            .into();
        });
        let mut child = self
            .command(backend, start)
            .spawn()
            .context("FFmpeg 启动失败")?;
        let mut out = child.stdout.take().context("无法读取解码数据")?;
        let err = child.stderr.take().context("无法读取帧时间")?;
        *self.pipe.lock().unwrap() = Some(child);
        if self.stopped() {
            stop_child(&self.pipe);
        }
        let (tx, rx) = mpsc::channel();
        let shared = self.queue.clone();
        let parser = thread::spawn(move || {
            let mut input = BufReader::new(err);
            let mut line = vec![];
            while let Ok(n) = input.read_until(b'\n', &mut line) {
                if n == 0 {
                    break;
                }
                let s = String::from_utf8_lossy(&line);
                if let Some(t) = pts(&s) {
                    if tx.send(t).is_err() {
                        break;
                    }
                } else if let Some(duration) = s
                    .trim_start()
                    .strip_prefix("Duration: ")
                    .and_then(|x| seconds(x.split(',').next()?))
                {
                    shared.lock().unwrap().state.duration = Some(duration);
                } else if s.contains("Reinit context")
                    && let Some((_, fmt)) = s.split_once("pix_fmt: ")
                {
                    let mode = match fmt.trim() {
                        "d3d11" | "d3d11va_vld" => Some("D3D11VA"),
                        "cuda" => Some("CUDA"),
                        "dxva2_vld" => Some("DXVA2"),
                        _ => None,
                    };
                    if let Some(name) = mode {
                        shared.lock().unwrap().state.backend = name.into();
                    }
                }
                line.clear();
            }
        });
        let mut anchor: Option<i64> = None;
        let mut decoded = 0;
        let mut bad_time = false;
        while !self.stopped() {
            let mut bytes = vec![0; w as usize * h as usize * 4];
            if out.read_exact(&mut bytes).is_err() {
                break;
            }
            let Ok(t) = rx.recv_timeout(Duration::from_secs(2)) else {
                bad_time = true;
                break;
            };
            // Demux probing releases a burst of frames. Estimate the clock mapping
            // from the earliest arrival minus its PTS instead of stamping the whole
            // burst with the latency of the first decoded picture.
            let first = if live {
                let obs = self.epoch.elapsed().as_micros() as i64 - t;
                let prev = anchor.unwrap_or(obs);
                let base = if obs - prev > 2_000_000 {
                    obs
                } else {
                    obs.min(prev + 25)
                };
                anchor = Some(base);
                base
            } else {
                start as i64
            };
            let ts = (first + t + offset).max(0) as u64;
            if let Some(mask) = &self.matte {
                for (px, &a) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(mask) {
                    px[3] = a;
                }
            }
            decoded += 1;
            if !self.push(Frame { pts: ts, bytes }) {
                break;
            }
        }
        drop(out);
        drop(rx);
        let own = self.pipe.lock().unwrap().take();
        let ok = if let Some(mut p) = own {
            if self.stopped() || bad_time {
                let _ = p.kill();
            }
            p.wait().is_ok_and(|s| s.success())
        } else {
            false
        };
        let _ = parser.join();
        ensure!(!bad_time, "未收到有效帧时间");
        ensure!(ok && !self.stopped(), "输入断开或解码失败");
        Ok(decoded)
    }
    fn work(self) {
        let mut backoff = 1u64;
        let mut backend = self.backend;
        while !self.stopped() {
            let pre = self.queue.lock().unwrap().state.count;
            let result = self.decode(backend);
            if self.stopped() {
                break;
            }
            let got = self.queue.lock().unwrap().state.count > pre;
            if !got && backend != 1 {
                backend = 1;
                self.update(|s| s.message = "改用 CPU".into());
                continue;
            }
            if !self.binding.live() {
                let ok = result.is_ok() && (got || self.seek > 0);
                self.update(|s| {
                    s.end = true;
                    s.error = !ok;
                    s.message = if ok {
                        "已读完"
                    } else {
                        "读取失败，请检查文件与解码器"
                    }
                    .into();
                });
                break;
            }
            if got {
                backoff = 1;
            }
            self.update(|s| {
                s.restarts += 1;
                s.error = true;
                s.message = format!("断流，{backoff} 秒后重试")
            });
            for _ in 0..backoff * 20 {
                if self.stopped() {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            backoff = (backoff * 2).min(8);
        }
    }
}

struct Worker {
    queue: Arc<Mutex<Shared>>,
    stop: Flag,
    pipe: Process,
    thread: Option<thread::JoinHandle<()>>,
    here: Option<Frame>,
    id: String,
}
impl Worker {
    fn new(ctx: ContextIn) -> Result<Self> {
        let id = ctx.binding.id.clone();
        let pipe = ctx.pipe.clone();
        let queue = ctx.queue.clone();
        let stop = ctx.stop.clone();
        let thread = thread::Builder::new()
            .name("video-input".into())
            .spawn(move || ctx.work())?;
        Ok(Self {
            id,
            pipe,
            queue,
            stop,
            thread: Some(thread),
            here: None,
        })
    }
    fn covered(&self, target: u64, tolerance: u64) -> bool {
        let q = self.queue.lock().unwrap();
        q.state.end
            || q.frames
                .iter()
                .any(|f| f.pts.saturating_add(tolerance) >= target)
    }
    fn update(&mut self, t: u64, tolerance: u64) {
        let mut q = self.queue.lock().unwrap();
        self.here = None;
        let mut consumed = 0;
        while let Some(f) = q.frames.front() {
            if f.pts > t.saturating_add(tolerance) {
                break;
            }
            if self
                .here
                .as_ref()
                .is_some_and(|p| p.pts.abs_diff(t) < f.pts.abs_diff(t))
            {
                break;
            }
            let f = q.frames.pop_front().unwrap();
            consumed += 1;
            if f.pts.abs_diff(t) <= tolerance {
                self.here = Some(f);
            }
        }
        q.state.dropped += consumed - usize::from(self.here.is_some());
    }
    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        stop_child(&self.pipe);
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.shutdown();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
/// Pick the largest set of distinct live sources that fit the timestamp
/// tolerance. Within that set prefer a tight time span over a first-camera
/// anchor. A few microseconds of jitter should not switch to an adjacent frame.
/// Only timestamps are copied. No decoder is blocked during the search.
fn group_time(
    target: u64,
    half_step: u64,
    last: Option<u64>,
    tolerance: u64,
    points: &mut Vec<(u64, usize)>,
) -> u64 {
    let min = target
        .saturating_sub(half_step)
        .max(last.map_or(0, |t| t.saturating_add(1)));
    let max = target.saturating_add(half_step);
    if min > max {
        return target;
    }
    points.retain(|&(pts, _)| {
        pts >= min.saturating_sub(tolerance) && pts <= max.saturating_add(tolerance)
    });
    points.sort_unstable();
    let mut counts = [0usize; MAX_CAM];
    let (mut first, mut distinct) = (0, 0usize);
    let mut best = None;
    for &(hi, slot) in points.iter() {
        distinct += usize::from(counts[slot] == 0);
        counts[slot] += 1;
        loop {
            let (lo, head) = points[first];
            if hi - lo <= 2 * tolerance && counts[head] == 1 {
                break;
            }
            counts[head] -= 1;
            distinct -= usize::from(counts[head] == 0);
            first += 1;
        }
        let lo = points[first].0;
        let span = hi - lo;
        let center = (lo + span / 2).clamp(min, max);
        let rank = (
            MAX_CAM - distinct,
            (span + 500) / 1000,
            center.abs_diff(target),
            span,
            center,
        );
        if best.is_none_or(|old| rank < old) {
            best = Some(rank)
        }
    }
    best.map_or(target, |r| r.4)
}
pub struct Session {
    pub audit: crate::field::Audit,
    channels: Vec<Option<Worker>>,
    start: Instant,
    last: Instant,
    pub pts: u64,
    pub playing: bool,
    pub live: bool,
    pub quality: usize,
    pub backend: usize,
    pub late_ms: u64,
    bindings: Vec<Binding>,
    pub finished: bool,
    rate: u64,
    first: bool,
    seek: u64,
}
impl Session {
    pub fn open(
        p: &Plan,
        bind: &[Binding],
        quality: usize,
        backend: usize,
        late_ms: u64,
        seek: u64,
        tolerance_ms: u64,
    ) -> Result<Self> {
        ensure!(
            quality < QUALITY.len() && backend < DECODERS.len() && late_ms <= 2000,
            "无效的解码选项"
        );
        ensure!(
            (1..=TOLERANCE / 1000).contains(&tolerance_ms),
            "同步组容差需在 1 至 20 ms 之间"
        );
        let mut live = false;
        let mut local = false;
        ensure!(
            p.units.len() <= MAX_CAM && p.units.len() == bind.len(),
            "输入与当前机位数量不符"
        );
        for (u, b) in p.units.iter().zip(bind) {
            ensure!(u.id == b.id, "机位顺序已变更，请重新绑定");
            if u.enabled && b.enabled {
                b.validate()?;
                if b.live() {
                    live = true;
                } else {
                    local = true;
                }
            }
        }
        ensure!(live || local, "至少启用一路已安装的相机输入");
        ensure!(
            !(live && local),
            "文件回放和网络实况具有不同的时钟，请分别启动"
        );
        let executable = ffmpeg()?;
        let count = p
            .units
            .iter()
            .zip(bind)
            .filter(|(u, b)| u.enabled && b.enabled)
            .count();
        let (_, w, h, _) = QUALITY[quality];
        let memory_cap = (768 * 1024 * 1024 / (count * w as usize * h as usize * 4)).clamp(4, 100);
        let start = Instant::now();
        let mut channels = vec![];
        for (u, b) in p.units.iter().zip(bind) {
            channels.push(if u.enabled && b.enabled {
                Some(Worker::new(ContextIn {
                    matte: b
                        .matte
                        .as_deref()
                        .map(|f| read_mask(f, w, h))
                        .transpose()
                        .with_context(|| format!("{} 遮罩读取失败", u.id))?,
                    stop: Flag::default(),
                    pipe: Default::default(),
                    queue: Default::default(),
                    epoch: start,
                    seek,
                    binding: b.clone(),
                    quality,
                    backend,
                    executable: executable.clone(),
                    cap: if live {
                        ((late_ms as i64 + b.offset).max(0) as usize * 60 / 1000 + 6)
                            .min(memory_cap)
                    } else {
                        3
                    },
                })?)
            } else {
                None
            });
        }
        Ok(Self {
            audit: crate::field::Audit::new(channels.iter().map(Option::is_some))
                .with_tolerance(tolerance_ms),
            channels,
            start,
            last: start,
            pts: seek,
            playing: true,
            live,
            quality,
            backend,
            late_ms,
            bindings: bind.to_vec(),
            finished: false,
            rate: QUALITY[quality].3 as u64,
            first: true,
            seek,
        })
    }
    pub fn restart(&mut self, p: &Plan, at: u64) -> Result<()> {
        let playing = self.playing;
        let mut next = Self::open(
            p,
            &self.bindings,
            self.quality,
            self.backend,
            self.late_ms,
            at,
            self.audit.tolerance_ms(),
        )?;
        next.playing = playing;
        *self = next;
        Ok(())
    }
    pub fn info(&self, index: usize) -> Option<Status> {
        let worker = self.channels.get(index)?.as_ref()?;
        let mut status = worker.queue.lock().ok()?.state.clone();
        status.pts = worker.here.as_ref().map(|v| v.pts);
        Some(status)
    }
    pub fn total(&self) -> Option<f32> {
        if self.live {
            return None;
        }
        self.channels
            .iter()
            .zip(&self.bindings)
            .filter_map(|(c, b)| {
                Some(c.as_ref()?.queue.lock().ok()?.state.duration? + b.offset as f32 / 1000.)
            })
            .filter(|n| *n > 0.)
            .max_by(f32::total_cmp)
    }
    pub fn step(&mut self, once: bool) -> bool {
        let now = Instant::now();
        let interval = 1_000_000u64.div_ceil(self.rate);
        if (!self.playing && !self.first && !once)
            || (!once
                && !self.first
                && now.duration_since(self.last).as_micros() < interval as u128)
        {
            return false;
        }
        let elapsed = now.duration_since(self.start).as_micros() as u64;
        let tolerance = self.audit.tolerance_ms() * 1000;
        let mut t = if self.live {
            elapsed.saturating_sub(self.late_ms * 1000)
        } else {
            self.seek
        };
        // Use rational frame positions for long recordings, without accumulating
        // the truncation of 1/fps in microseconds.
        if !self.live && !self.first {
            let frame = ((self.pts - self.seek) * self.rate + 500000) / 1_000_000 + 1;
            t = self.seek + (frame * 1_000_000 + self.rate / 2) / self.rate;
        }
        if self.live {
            let mut points = Vec::with_capacity(self.channels.len() * 4);
            for (i, c) in self.channels.iter().enumerate() {
                if let Some(c) = c
                    && let Ok(q) = c.queue.lock()
                {
                    points.extend(q.frames.iter().map(|f| (f.pts, i)));
                }
            }
            t = group_time(
                t,
                interval / 2 + 1000,
                (!self.first).then_some(self.pts),
                tolerance,
                &mut points,
            );
            if !self.first && t <= self.pts {
                return false;
            }
        } else {
            let completed = self.channels.iter().flatten().all(|c| {
                let q = c.queue.lock().unwrap();
                q.state.end && q.frames.is_empty()
            });
            if completed {
                self.finished = true;
                self.playing = false;
                return false;
            }
            if self
                .channels
                .iter()
                .flatten()
                .any(|w| !w.covered(t, tolerance))
                && self.last.elapsed() < Duration::from_secs(if self.first { 5 } else { 2 })
            {
                return false;
            }
        }
        for c in self.channels.iter_mut().flatten() {
            c.update(t, tolerance);
        }
        self.last = if !self.first
            && !once
            && now.duration_since(self.last).as_micros() < 2 * interval as u128
        {
            self.last + Duration::from_micros(interval)
        } else {
            now
        };
        self.audit.observe(
            t,
            self.channels
                .iter()
                .map(|c| Some(c.as_ref()?.here.as_ref()?.pts)),
            elapsed,
        );
        self.pts = t;
        self.first = false;
        true
    }
    pub fn input_mask(&self) -> u32 {
        self.channels
            .iter()
            .enumerate()
            .fold(0, |a, (i, c)| a | (u32::from(c.is_some()) << i))
    }
    pub fn mask(&self) -> u32 {
        self.channels.iter().enumerate().fold(0u32, |v, (i, c)| {
            if c.as_ref().is_none_or(|s| s.here.is_none()) {
                v | 1 << i
            } else {
                v
            }
        })
    }
    pub fn binding(&self, k: usize) -> Option<&Binding> {
        self.bindings.get(k)
    }
}
impl FrameSource for Session {
    fn timestamp_us(&self) -> u64 {
        self.pts
    }
    fn acquire(&mut self, r: &Request<'_>) -> Option<ColorFrame<'_>> {
        let c = self.channels.get(r.layer)?.as_ref()?;
        let f = c.here.as_ref()?;
        let (_, width, height, _) = QUALITY[self.quality];
        Some(ColorFrame {
            id: &c.id,
            pts_us: f.pts,
            width,
            height,
            rgba: &f.bytes,
        })
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        for ch in self.channels.iter_mut().flatten() {
            ch.shutdown();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn align_nearest_and_do_not_reuse_old_frames() {
        let mut w = Worker {
            queue: Default::default(),
            stop: Flag::default(),
            pipe: Default::default(),
            thread: None,
            here: None,
            id: "C01".into(),
        };
        w.queue.lock().unwrap().frames.extend(
            [0, 39000, 45000, 120000]
                .into_iter()
                .map(|pts| Frame { pts, bytes: vec![] }),
        );
        w.update(44000, TOLERANCE);
        assert_eq!(w.here.as_ref().unwrap().pts, 45000);
        assert_eq!(w.queue.lock().unwrap().state.dropped, 2);
        w.update(80000, TOLERANCE);
        assert!(w.here.is_none());
        w.update(100000, TOLERANCE);
        assert_eq!(w.here.as_ref().unwrap().pts, 120000);
        w.update(115000, TOLERANCE);
        assert!(w.here.is_none());
    }
    #[test]
    fn tighter_window_excludes_a_late_camera_and_never_reuses_it() {
        let mut times = vec![(88000, 0), (92000, 1), (115000, 2)];
        assert_eq!(group_time(100000, 20000, None, 20_000, &mut times), 101_500);
        assert_eq!(group_time(100000, 20000, None, 5_000, &mut times), 90_000);
        let mut worker = Worker {
            queue: Default::default(),
            stop: Flag::default(),
            pipe: Default::default(),
            thread: None,
            here: None,
            id: "C03".into(),
        };
        worker.queue.lock().unwrap().frames.push_back(Frame {
            pts: 115000,
            bytes: vec![],
        });
        worker.update(90_000, 5000);
        assert!(worker.here.is_none());
        worker.update(110_000, 5000);
        assert!(worker.here.is_some());
        worker.update(115_000, 5000);
        assert!(worker.here.is_none());
    }
    #[test]
    fn live_alignment_is_independent_of_device_order_and_fits_delayed_feeds() {
        // A camera at 100 ms would previously pick 81 and 119 ms from its
        // neighbours (38 ms spread). 100, 119, 121 have 21 ms spread.
        for order in [[0, 1, 2], [1, 0, 2], [2, 1, 0]] {
            let mut times = vec![
                (100000, order[0]),
                (81000, order[1]),
                (121000, order[1]),
                (119000, order[2]),
            ];
            assert_eq!(
                group_time(100000, 20000, None, TOLERANCE, &mut times),
                110500
            );
        }
        let mut split = vec![(104_000, 0), (111_000, 1), (138_000, 2)];
        assert_eq!(
            group_time(116_000, 20_000, Some(95_000), TOLERANCE, &mut split),
            121_000
        );
        let mut close = vec![(80_000, 0), (80_000, 1), (119_900, 1), (120_000, 0)];
        assert_eq!(
            group_time(115_000, 34_000, None, TOLERANCE, &mut close),
            119_950
        );
        let mut wide = vec![(8_000, 0), (110_000, 1), (152_001, 2), (108_000, 2)];
        assert_eq!(
            group_time(100_000, 18_000, Some(102_000), TOLERANCE, &mut wide),
            109_000
        );
        assert_eq!(group_time(0, 17_000, Some(0), TOLERANCE, &mut vec![]), 0);
    }

    #[test]
    fn live_alignment_finds_maximum_channel_count_even_at_window_edges() {
        let mut seed = 83u64;
        let mut rnd = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed >> 32
        };
        for _ in 0..512 {
            let start = 95_000 + rnd() % 11_000;
            let mut points: Vec<(u64, usize)> = (0..40)
                .map(|_| (40_000 + rnd() % 130_000, (rnd() % 9) as usize))
                .collect();
            let mut trial = points.clone();
            let tol = (1 + rnd() % 20) * 1000;
            let t = group_time(start, 20000, Some(86000), tol, &mut trial);
            let lower = 86001.max(start - 20000);
            let upper = start + 20000;
            assert!((lower..=upper).contains(&t));
            let visible = |t: u64| {
                points
                    .iter()
                    .fold(0u32, |bits, &(pts, slot)| {
                        if pts.abs_diff(t) <= tol {
                            bits | (1 << slot)
                        } else {
                            bits
                        }
                    })
                    .count_ones()
            };
            // Coverage can only increase when a left edge enters the search window.
            let optimum = points
                .iter()
                .map(|(pts, _)| visible(pts.saturating_sub(tol).clamp(lower, upper)))
                .max()
                .unwrap();
            assert_eq!(visible(t), optimum);
            points.reverse();
            assert_eq!(group_time(start, 20000, Some(86000), tol, &mut points), t);
        }
    }

    #[test]
    fn presentation_times_and_clock_domains() {
        assert_eq!(
            pts("[Parsed_showinfo_1] n: 12 pts: 3 pts_time:0.123456 duration: 1"),
            Some(123456)
        );
        assert_eq!(pts("url?pts_time:1.000"), None);
        assert_eq!(seconds("00:02:03.5"), Some(123.5));
        let mut link = Binding {
            addr: "rtsp://127.0.0.1:8554/camera".into(),
            ..Default::default()
        };
        assert!(link.live() && link.validate().is_ok());
        link.addr = "https://example.invalid/never-load".into();
        assert!(link.validate().is_err());
    }
}
