//! Camera source contract and full-resolution simulation snapshots.
//! The adapter should supply synchronized RGBA8 frames with the same projection,
//! crop and size as the active camera. No network access is performed here.
use crate::{gpu::*, model::*, sim::*, store::Store, verify};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    thread::JoinHandle,
    time::SystemTime,
};

pub fn timestamp(time: f32) -> u64 {
    (time as f64 * 1_000_000.).round() as u64
}
pub struct Request<'a> {
    pub unit: &'a Unit,
    pub layer: usize,
    pub pts_us: u64,
    pub width: u32,
    pub height: u32,
}
pub struct ColorFrame<'a> {
    pub id: &'a str,
    pub pts_us: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}
impl ColorFrame<'_> {
    pub fn matches(&self, r: &Request) -> bool {
        self.id == r.unit.id
            && (self.width, self.height) == (r.width, r.height)
            && self.rgba.len() == r.width as usize * r.height as usize * 4
            && self.pts_us.abs_diff(r.pts_us) <= 20_000
    }
}
/// Producer implementations can pop the closest frame from their decoded
/// queues without blocking the UI. Return None for unavailable inputs.
pub trait FrameSource {
    fn timestamp_us(&self) -> u64;
    fn acquire(&mut self, r: &Request<'_>) -> Option<ColorFrame<'_>>;
}
#[derive(Serialize, Deserialize)]
struct Channel {
    id: String,
    slot: usize,
    enabled: bool,
    main: bool,
    revision: String,
    #[serde(default)]
    pts_us: Option<u64>,
}
#[derive(Serialize, Deserialize)]
struct Manifest {
    version: u32,
    seq: u64,
    #[serde(default)]
    source: String,
    pts_us: u64,
    time_s: f32,
    quality: usize,
    width: u32,
    height: u32,
    format: String,
    pose: Vehicle,
    environment: Ocean,
    view: View,
    channels: Vec<Channel>,
}
pub type Writer = JoinHandle<Result<PathBuf>>;
fn filename(i: usize) -> String {
    format!("sensor-{:02}.png", i + 1)
}
fn pixels(g: &Gpu, im: &Images, i: usize) -> Result<Vec<u8>> {
    verify::read(&g.d, &g.q, &im.tex, i as u32)
}
/// Copy the rendered images while still at the same pose. Only user-requested
/// snapshots use readback. Encoding and filesystem writes run on a worker.
pub fn snapshot(parent: &Path, store: &Store, g: &Gpu, input: Inputs<'_>) -> Result<Writer> {
    snapshot_timed(parent, store, g, input, None)
}
pub fn snapshot_timed(
    parent: &Path,
    store: &Store,
    g: &Gpu,
    input: Inputs<'_>,
    media: Option<&crate::media_ui::Media>,
) -> Result<Writer> {
    let external = media.filter(|m| m.external());
    let pts_us = external.map_or_else(|| timestamp(input.time), |m| m.original_pts());
    let Inputs {
        project,
        craft: pose,
        time,
        ocean,
        view,
        ..
    } = input;
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_millis();
    let dir = parent.join(format!("UW-{now}"));
    fs::create_dir_all(parent)?;
    fs::create_dir(&dir)?;
    store.export(project, &dir.join("project.uwv"))?;
    let index = project.current;
    let revision = match project.selection() {
        Some(k) => format!("project.uwv#studies/{index}/output/rows/{k}/plan"),
        None => format!("project.uwv#plans/{index}"),
    };
    let mut sensors = vec![];
    let mut channels = vec![];
    for (i, c) in project.plan().units.iter().enumerate() {
        let enabled = c.enabled && view.receiving(i);
        if enabled {
            sensors.push((i, pixels(g, &g.streams, i)?));
        }
        channels.push(Channel {
            id: c.id.clone(),
            slot: i,
            enabled,
            main: c.main,
            revision: format!("{revision}/units/{i}"),
            pts_us: enabled.then(|| external.and_then(|m| m.frame_pts(i)).unwrap_or(pts_us)),
        });
    }
    let world = if external.is_none() {
        Some(pixels(g, &g.views, 0)?)
    } else {
        None
    };
    let fused = pixels(g, &g.views, 2)?;
    let manifest = Manifest {
        version: 1,
        seq: g.frames,
        pts_us,
        source: external.map_or("三维仿真", |m| m.label()).into(),
        time_s: time,
        quality: g.quality,
        width: g.streams.w,
        height: g.streams.h,
        format: "RGBA8".into(),
        pose,
        environment: ocean,
        view: view.clone(),
        channels,
    };
    let (vw, vh) = (g.views.w, g.views.h);
    Ok(std::thread::spawn(move || {
        for (i, b) in sensors {
            verify::png(&dir.join(filename(i)), manifest.width, manifest.height, &b)?;
        }
        if let Some(world) = world {
            verify::png(&dir.join("scene.png"), vw, vh, &world)?;
        }
        verify::png(&dir.join("fusion.png"), vw, vh, &fused)?;
        fs::write(
            dir.join("frame.json"),
            serde_json::to_vec_pretty(&manifest)?,
        )?;
        Ok(dir)
    }))
}
struct Recording {
    manifest: Manifest,
    planes: Vec<Option<Vec<u8>>>,
}
impl FrameSource for Recording {
    fn timestamp_us(&self) -> u64 {
        self.manifest.pts_us
    }
    fn acquire(&mut self, r: &Request<'_>) -> Option<ColorFrame<'_>> {
        let m = &self.manifest;
        let c = m.channels.get(r.layer)?;
        if c.slot != r.layer || !c.enabled {
            return None;
        }
        Some(ColorFrame {
            id: &c.id,
            pts_us: c.pts_us.unwrap_or(m.pts_us),
            width: m.width,
            height: m.height,
            rgba: self.planes.get(r.layer)?.as_ref()?,
        })
    }
}
pub(crate) fn load_image(path: &Path, width: u32, height: u32) -> Result<Vec<u8>> {
    let file = std::io::BufReader::new(fs::File::open(path)?);
    let mut decoder = png::Decoder::new(file).read_info()?;
    let info = decoder.info();
    ensure!(
        info.width == width
            && info.height == height
            && info.color_type == png::ColorType::Rgba
            && info.bit_depth == png::BitDepth::Eight,
        "帧分辨率或格式错误"
    );
    let mut buf = vec![0; height as usize * width as usize * 4];
    decoder.next_frame(&mut buf)?;
    Ok(buf)
}
/// Re-run fusion on archived color data. A missing file drops that channel.
pub fn replay(dir: &Path, out: &Path, mode: Option<&str>) -> Result<()> {
    let m: Manifest =
        serde_json::from_slice(&crate::store::read_limited(&dir.join("frame.json"))?)?;
    ensure!(
        m.version == 1 && m.quality < QUALITY.len() && m.format == "RGBA8",
        "采集包版本不匹配"
    );
    let (_, w, h, _) = QUALITY[m.quality];
    ensure!(
        m.width == w && m.height == h && m.channels.len() <= MAX_CAM && m.environment.set < 3,
        "采集规格不匹配"
    );
    fs::create_dir_all(out)?;
    let mut store = Store::open_memory()?;
    let proj = store.import(&dir.join(if dir.join("project.uwv").is_file() {
        "project.uwv"
    } else {
        "project.arv"
    }))?;
    ensure!(
        m.channels.len() == proj.plan().units.len(),
        "采集通道与工程不匹配"
    );
    let mesh = crate::mesh::read_hull(proj.robot.bytes(&store.assets)?, Some(proj.robot.scale()))?;
    let mut view = m.view.clone();
    view.stitch = match mode {
        Some("bowl") => Stitch::Bowl,
        Some("flat") => Stitch::Flat,
        Some("ring") => Stitch::Ring,
        Some("sphere") => Stitch::Sphere,
        None if view.stitch == Stitch::Depth => Stitch::Bowl,
        None => view.stitch,
        _ => anyhow::bail!("支持 bowl、flat、ring、sphere"),
    };
    let mut frames = vec![];
    for i in 0..m.channels.len() {
        let path = dir.join(filename(i));
        frames.push(if path.is_file() {
            Some(load_image(&path, w, h).with_context(|| filename(i))?)
        } else {
            None
        });
    }
    let (_, d, q) = verify::device()?;
    let mut g = Gpu::new(d, q, &proj, &mesh, m.quality);
    let input = Inputs {
        project: &proj,
        craft: m.pose,
        time: m.time_s,
        ocean: m.environment,
        view: &view,
        output: Output::Monitor,
    };
    let mut record = Recording {
        manifest: m,
        planes: frames,
    };
    let active = g.render_video(input, &mut record)?;
    verify::save(&g, &g.views, 2, &out.join("reprojected.png"))?;
    fs::write(
        out.join("replay.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"mode":view.stitch,"inputs":active,"timestamp_us":record.manifest.pts_us}),
        )?,
    )?;
    Ok(())
}
