//! Lossless recording. A row is committed only after all of its PNGs. An
//! interrupted take is playable up to the last complete newline in index.jsonl.
use crate::{
    gpu::{Gpu, QUALITY},
    model::*,
    sim::*,
    store::{self, Store},
    verify,
    video::{self, ColorFrame, FrameSource, Request},
};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Instant, SystemTime},
};
pub const FILE: &str = "recording.uwrec";

#[derive(Serialize, Deserialize)]
struct Metadata {
    version: u32,
    quality: usize,
    slots: Vec<String>,
    fps: u32,
    source: String,
    // Absent on early v1 recordings. The saved project then supplies the
    // selected set. A selected channel can legitimately be absent in all rows.
    #[serde(default)]
    inputs: Option<u32>,
    #[serde(default)]
    tolerance_ms: Option<u64>,
    overview: [u32; 2],
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Row {
    pub index: usize,
    pub t_us: u64,
    pub position_us: u64,
    pub mask: u32,
    pub pose: Vehicle,
    pub ocean: Ocean,
    pub view: View,
    pub camera_pts: Vec<Option<u64>>,
}
struct Packet {
    row: Row,
    pixels: Vec<(usize, Vec<u8>)>,
    fusion: Vec<u8>,
}
fn channel(dir: &Path, i: usize, n: usize) -> PathBuf {
    dir.join(format!("sensor-{:02}", i + 1))
        .join(format!("{n:08}.png"))
}
fn fusion(dir: &Path, n: usize) -> PathBuf {
    dir.join("fusion").join(format!("{n:08}.png"))
}
pub struct Recorder {
    pub dir: PathBuf,
    pub frames: usize,
    pub dropped: usize,
    quality: usize,
    slots: Vec<String>,
    fps: u32,
    from: Instant,
    next: u64,
    tx: Option<mpsc::SyncSender<Packet>>,
    pending: Arc<AtomicUsize>,
    worker: Option<thread::JoinHandle<Result<()>>>,
}
impl Recorder {
    pub fn new(
        parent: &Path,
        store: &Store,
        g: &Gpu,
        p: &Project,
        fps: u32,
        source: &str,
        requested: Option<(u32, u64)>,
    ) -> Result<Self> {
        ensure!(
            (1..=30).contains(&fps) && !p.plan().units.is_empty(),
            "录制要求当前方案已有相机且目标频率有效"
        );
        let enabled = enabled_mask(p.plan());
        let (inputs, tolerance_ms) =
            requested.unwrap_or((enabled, crate::decoder::TOLERANCE / 1000));
        ensure!(
            inputs != 0 && inputs & !enabled == 0,
            "视频输入与布局启用机位不符"
        );
        let tag = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_millis();
        fs::create_dir_all(parent)?;
        let dir = parent.join(format!("UW-REC-{tag}"));
        fs::create_dir(&dir)?;
        let info = Metadata {
            version: 1,
            quality: g.quality,
            slots: p.plan().units.iter().map(|u| u.id.clone()).collect(),
            fps,
            source: source.to_string(),
            inputs: Some(inputs),
            tolerance_ms: Some(tolerance_ms),
            overview: [g.views.w, g.views.h],
        };
        store.export(p, &dir.join("project.uwv"))?;
        fs::write(dir.join(FILE), serde_json::to_vec_pretty(&info)?)?;
        fs::create_dir(dir.join("fusion"))?;
        for j in 0..info.slots.len() {
            fs::create_dir(dir.join(format!("sensor-{:02}", j + 1)))?;
        }
        let folder = dir.clone();
        let mut file = File::create(dir.join("index.jsonl"))?;
        let (tx, rx) = mpsc::sync_channel::<Packet>(1);
        let pending = Arc::new(AtomicUsize::new(0));
        let count = pending.clone();
        let (_, w, h, _) = QUALITY[g.quality];
        let [fw, fh] = info.overview;
        let worker =
            thread::Builder::new()
                .name("record-png".into())
                .spawn(move || -> Result<()> {
                    for bundle in rx {
                        let k = bundle.row.index;
                        bundle.pixels.into_par_iter().try_for_each(|(i, b)| {
                            verify::png(&channel(&folder, i, k), w, h, &b)
                        })?;
                        verify::png(&fusion(&folder, k), fw, fh, &bundle.fusion)?;
                        let mut line = serde_json::to_vec(&bundle.row)?;
                        line.push(b'\n');
                        file.write_all(&line)?;
                        file.flush()?;
                        count.fetch_sub(1, Ordering::Release);
                    }
                    file.sync_all()?;
                    Ok(())
                })?;
        Ok(Self {
            dir,
            frames: 0,
            dropped: 0,
            fps,
            quality: g.quality,
            slots: info.slots,
            from: Instant::now(),
            next: 0,
            tx: Some(tx),
            pending,
            worker: Some(worker),
        })
    }
    pub fn drain(&self) -> Result<()> {
        while self.pending.load(Ordering::Acquire) > 0 {
            ensure!(!self.broken(), "录像中断");
            thread::sleep(std::time::Duration::from_millis(3));
        }
        Ok(())
    }
    pub fn elapsed(&self) -> u64 {
        self.from.elapsed().as_micros() as u64
    }
    pub fn broken(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| w.is_finished())
    }
    pub fn capture(&mut self, g: &Gpu, mut row: Row) -> Result<bool> {
        ensure!(
            g.quality == self.quality && row.camera_pts.len() == self.slots.len(),
            "通道或画质已变更，结束本段录制"
        );
        ensure!(!self.broken(), "录制线程已结束，请检查磁盘");
        let period = 1_000_000 / self.fps as u64;
        if self.next > row.t_us + 500 {
            return Ok(false);
        }
        let behind = row.t_us.saturating_sub(self.next) / period;
        self.dropped += behind as usize;
        self.next += period * (behind + 1);
        if self.pending.load(Ordering::Acquire) >= if self.quality > 1 { 1 } else { 2 } {
            self.dropped += 1;
            return Ok(false);
        }
        row.index = self.frames;
        let pixels = crate::gpu::read_sensors(g, self.slots.len(), row.mask)?;
        let picture = verify::read(&g.d, &g.q, &g.views.tex, 2)?;
        self.pending.fetch_add(1, Ordering::AcqRel);
        self.tx
            .as_ref()
            .context("录像已停止")?
            .send(Packet {
                row,
                pixels,
                fusion: picture,
            })
            .map_err(|_| anyhow::anyhow!("写入失败，请检查磁盘空间"))?;
        self.frames += 1;
        Ok(true)
    }
    pub fn finish(&mut self) -> Result<()> {
        self.tx.take();
        if let Some(w) = self.worker.take() {
            w.join().map_err(|_| anyhow::anyhow!("录制线程中止"))??;
        }
        Ok(())
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}
impl Row {
    pub fn new(t_us: u64, time: f32, p: &Plan, pose: Vehicle, ocean: Ocean, view: &View) -> Self {
        let position_us = video::timestamp(time);
        let mut mask = view.signal_loss;
        let camera_pts = p
            .units
            .iter()
            .enumerate()
            .map(|(i, u)| {
                if u.enabled && view.receiving(i) {
                    Some(position_us)
                } else {
                    mask |= 1 << i;
                    None
                }
            })
            .collect();
        Self {
            index: 0,
            t_us,
            position_us,
            mask,
            pose,
            ocean,
            view: view.clone(),
            camera_pts,
        }
    }
}
fn enabled_mask(p: &Plan) -> u32 {
    p.units
        .iter()
        .enumerate()
        .fold(0u32, |m, (i, u)| m | (u32::from(u.enabled) << i))
}

fn valid_row(row: &Row, n: usize, ix: usize, tolerance: u64) -> bool {
    row.index == ix
        && row.camera_pts.len() == n
        && row.t_us < 366 * 24 * 3600 * 1_000_000u64
        && row.pose.pos.is_finite()
        && row.pose.angles.is_finite()
        && row
            .camera_pts
            .iter()
            .enumerate()
            .all(|(i, p)| p.is_some() == (row.mask & (1u32 << i) == 0))
        && row
            .camera_pts
            .iter()
            .flatten()
            .all(|t| t.abs_diff(row.position_us) <= tolerance)
        && row.view.blend.mode <= 2
        && row.view.fusion.distance.is_finite()
        && row.view.fusion.target.is_finite()
        && row.ocean.set < 3
        && (0.1..=1000.).contains(&row.ocean.range)
        && (0.1..=10.).contains(&row.ocean.zoom)
}
fn read_frames(dir: &Path, row: &Row, quality: usize) -> Result<Vec<Option<Vec<u8>>>> {
    let (_, w, h, _) = QUALITY[quality];
    (0..row.camera_pts.len())
        .into_par_iter()
        .map(|i| {
            if row.mask & (1u32 << i) != 0 || row.camera_pts[i].is_none() {
                return Ok(None);
            }
            let path = channel(dir, i, row.index);
            let frame = video::load_image(&path, w, h)
                .with_context(|| format!("无法读取第 {} 帧，第 {} 路", row.index + 1, i + 1))?;
            Ok(Some(frame))
        })
        .collect()
}
type Loaded = Result<Vec<Option<Vec<u8>>>>;
pub struct Replay {
    directory: PathBuf,
    pub quality: usize,
    pub rows: Vec<Row>,
    inputs: Option<u32>,
    pub tolerance_ms: u64,
    slots: Vec<String>,
    pub playing: bool,
    pub current: usize,
    planes: Vec<Option<Vec<u8>>>,
    since: Instant,
    clock: Option<u64>,
    request: Option<mpsc::SyncSender<usize>>,
    frames: mpsc::Receiver<(usize, Loaded)>,
    waiting: Option<usize>,
    goal: Option<usize>,
    pub dropped: usize,
    pub error: Option<String>,
}
impl Replay {
    pub fn open(path: &Path) -> Result<Self> {
        let directory = path.parent().context("未找到录制目录")?.to_owned();
        let info: Metadata = serde_json::from_slice(&store::read_limited(path)?)?;
        let n = info.slots.len();
        let q = info.quality;
        ensure!(
            info.version == 1 && q < QUALITY.len() && (1..=MAX_CAM).contains(&n),
            "录制版本、通道或画质不支持"
        );
        let all = u32::MAX >> (MAX_CAM - n);
        let tolerance_ms = info
            .tolerance_ms
            .unwrap_or(crate::decoder::TOLERANCE / 1000);
        ensure!(
            (1..=crate::decoder::TOLERANCE / 1000).contains(&tolerance_ms),
            "录制时间容差无效"
        );
        ensure!(
            (1..=30).contains(&info.fps) && info.inputs.is_none_or(|m| m != 0 && m & !all == 0),
            "录像中的机位或采集频率不正确"
        );
        let f = File::open(directory.join("index.jsonl"))?;
        ensure!(f.metadata()?.len() <= 120 * 1024 * 1024, "录制索引过大");
        let mut reader = BufReader::new(f);
        let mut rows: Vec<Row> = vec![];
        let mut text = String::new();
        loop {
            text.clear();
            if reader.read_line(&mut text)? == 0 || !text.ends_with('\n') {
                break;
            }
            let row: Row = serde_json::from_str(&text)?;
            ensure!(
                valid_row(&row, n, rows.len(), tolerance_ms * 1000)
                    && info.inputs.is_none_or(|m| (!row.mask & all & !m) == 0)
                    && rows.last().is_none_or(|p| row.t_us > p.t_us),
                "录像索引错误，行 {}",
                rows.len() + 1
            );
            rows.push(row);
        }
        ensure!(!rows.is_empty(), "没有完整的录制帧");
        let images = read_frames(&directory, &rows[0], q)?;
        let (tx, rx) = mpsc::sync_channel(1);
        let (output, frames) = mpsc::channel();
        let source = directory.clone();
        let meta: Vec<_> = rows
            .iter()
            .map(|r| (r.mask, r.camera_pts.clone()))
            .collect();
        thread::Builder::new()
            .name("playback".into())
            .spawn(move || {
                while let Ok(k) = rx.recv() {
                    let (mask, times): &(u32, Vec<Option<u64>>) = &meta[k];
                    let tmp = Row {
                        index: k,
                        t_us: 0,
                        position_us: 0,
                        mask: *mask,
                        pose: Vehicle::default(),
                        ocean: Ocean::default(),
                        view: View::default(),
                        camera_pts: times.clone(),
                    };
                    if output.send((k, read_frames(&source, &tmp, q))).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            directory,
            quality: q,
            rows,
            inputs: info.inputs,
            tolerance_ms,
            slots: info.slots,
            playing: true,
            current: 0,
            planes: images,
            since: Instant::now(),
            clock: None,
            request: Some(tx),
            frames,
            waiting: None,
            goal: None,
            dropped: 0,
            error: None,
        })
    }
    pub fn path(&self) -> PathBuf {
        self.directory.join("project.uwv")
    }
    pub fn same_ids(&self, p: &Plan) -> bool {
        self.slots.iter().eq(p.units.iter().map(|c| &c.id))
            && self.inputs.is_none_or(|m| m & !enabled_mask(p) == 0)
    }
    pub fn included(&self, i: usize) -> bool {
        i < self.slots.len() && self.inputs.is_none_or(|m| m & (1u32 << i) != 0)
    }
    pub fn row(&self) -> &Row {
        &self.rows[self.current]
    }
    pub fn duration(&self) -> f32 {
        self.rows.last().unwrap().t_us as f32 * 1e-6
    }
    pub fn seek(&mut self, t: u64) {
        self.clock = None;
        self.goal = Some(self.rows.partition_point(|r| r.t_us <= t).saturating_sub(1));
        self.error = None;
    }
    pub fn advance(&mut self, once: bool) -> bool {
        let mut dirty = false;
        if let Ok((k, frames)) = self.frames.try_recv() {
            self.waiting = None;
            if self.goal.is_none_or(|g| g == k) {
                match frames {
                    Ok(images) => {
                        if k > self.current + 1 && self.playing && self.clock.is_some() {
                            self.dropped += k - self.current - 1;
                        }
                        self.current = k;
                        self.planes = images;
                        self.error = None;
                        dirty = true;
                    }
                    Err(e) => {
                        self.error = Some(e.to_string());
                        self.playing = false;
                    }
                }
                self.goal = None;
            }
        }
        if self.playing && !self.pending() && self.current + 1 == self.rows.len() {
            self.playing = false;
        }
        if once && self.current + 1 < self.rows.len() {
            self.goal = Some(self.current + 1);
        }
        if self.waiting.is_none() {
            let next = self.current + 1;
            if !self.playing {
                self.clock = None;
            }
            if self.playing && self.goal.is_none() && next < self.rows.len() {
                let start = self.row().t_us;
                if self.clock.is_none() {
                    self.since = Instant::now();
                    self.clock = Some(start);
                }
                let t = self.clock.unwrap_or(start) + self.since.elapsed().as_micros() as u64;
                if t >= self.rows[next].t_us {
                    self.goal = Some(self.rows.partition_point(|v| v.t_us <= t).saturating_sub(1));
                }
            }
            if let Some(k) = self.goal
                && let Some(tx) = &self.request
            {
                if tx.try_send(k).is_ok() {
                    self.waiting = Some(k);
                } else {
                    self.error = Some("读取录制帧失败".into());
                    self.playing = false;
                }
            }
        }
        dirty
    }
    pub fn pending(&self) -> bool {
        self.goal.is_some() || self.waiting.is_some()
    }
}
impl FrameSource for Replay {
    fn timestamp_us(&self) -> u64 {
        self.row().t_us
    }
    fn acquire(&mut self, r: &Request<'_>) -> Option<ColorFrame<'_>> {
        let (_, width, height, _) = QUALITY[self.quality];
        Some(ColorFrame {
            id: self.slots.get(r.layer)?,
            pts_us: self.row().t_us,
            width,
            height,
            rgba: self.planes.get(r.layer)?.as_ref()?,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn consistent_recording_layout() {
        let p = crate::samples::reference().unwrap();
        let n = p.plan().units.len();
        let mut row = Row::new(
            20,
            1.,
            p.plan(),
            Vehicle::default(),
            Ocean::default(),
            &View {
                signal_loss: 1,
                ..Default::default()
            },
        );
        assert!(valid_row(&row, n, 0, 20_000));
        assert!(!valid_row(&row, n, 1, 20_000));
        assert!(!valid_row(&row, n - 1, 0, 20_000));
        assert_eq!(row.camera_pts[0], None);
        row.camera_pts[0] = Some(0);
        assert!(!valid_row(&row, n, 0, 20_000));
    }
}
