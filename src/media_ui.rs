//! Bind per-plan slots to simulation, external cameras, or a recorded take.
//! Sources are intentionally held in memory only. Project files contain no URLs.
use crate::{
    app::*,
    decoder::{self, Binding, DECODERS, Session},
    gpu::*,
    model::Plan,
    record::{self, Recorder, Replay, Row},
    sim::*,
    theme::*,
};
use anyhow::{Context as _, Result, ensure};
use egui::*;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

struct Previous {
    quality: usize,
    view: View,
    ocean: Ocean,
    channel: Option<usize>,
    wall: bool,
}
pub struct Media {
    pub open: bool,
    pub tab: usize,
    pub session: Option<Session>,
    pub archive: Option<Replay>,
    recording_audit: Option<crate::field::Audit>,
    pub record: Option<Recorder>,
    previous: Option<Previous>,
    bindings: Vec<Binding>,
    decoder: usize,
    quality: usize,
    delay: u64,
    tolerance_ms: u64,
    rate: u32,
    step: bool,
    pub(crate) problem: String,
    last: Option<PathBuf>,
    seek: Option<f32>,
    wall: Arc<AtomicBool>,
    wall_was_open: bool,
}
impl Default for Media {
    fn default() -> Self {
        Self {
            open: false,
            tab: 0,
            session: None,
            archive: None,
            recording_audit: None,
            record: None,
            previous: None,
            bindings: vec![],
            decoder: 0,
            quality: 1,
            delay: 100,
            tolerance_ms: 20,
            rate: 5,
            step: false,
            problem: String::new(),
            last: None,
            seek: None,
            wall: Default::default(),
            wall_was_open: false,
        }
    }
}

fn timed(t: f32) -> String {
    let t = (t * 1000.).round().max(0.) as u64;
    format!("{:02}:{:02}.{:03}", t / 60_000, t / 1000 % 60, t % 1000)
}
fn source_files() -> rfd::FileDialog {
    rfd::FileDialog::new()
        .set_title("选择与机位对应的视频文件")
        .add_filter(
            "视频",
            &[
                "mp4", "mkv", "mov", "avi", "ts", "m4v", "webm", "h264", "h265", "hevc", "flv",
                "m2ts", "mpg", "mpeg",
            ],
        )
}
fn map_files(units: &mut [Binding], plan: &Plan, files: &[PathBuf]) -> Result<usize> {
    ensure!(
        units.len() == plan.units.len() && units.iter().zip(&plan.units).all(|(b, u)| b.id == u.id),
        "机位顺序已变更，请重新打开视频源"
    );
    let mut copy = units.to_vec();
    let mut assigned = std::collections::BTreeSet::new();
    let mut waiting = vec![];
    // Reserve every exact match before distributing unnamed files. An earlier
    // generic file must never steal a later Cxx/Mxx slot.
    for path in files {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        if let Some(i) = units.iter().position(|b| b.id.eq_ignore_ascii_case(&stem)) {
            ensure!(
                plan.units[i].enabled,
                "{} 在当前布局中已停用，未更改绑定",
                units[i].id
            );
            ensure!(assigned.insert(i), "多个文件对应同一机位，未更改绑定");
            replace_video(&mut copy[i], path);
        } else {
            let canonical = stem
                .as_bytes()
                .first()
                .is_some_and(|c| matches!(c, b'C' | b'c' | b'M' | b'm'))
                && stem.len() >= 3
                && stem.as_bytes()[1..].iter().all(u8::is_ascii_digit);
            ensure!(
                !canonical,
                "布局中没有机位 {stem}，请用单路文件按钮指定，未更改绑定"
            );
            waiting.push(path);
        }
    }
    let mut slots = (0..units.len()).filter(|i| plan.units[*i].enabled && !assigned.contains(i));
    for path in waiting {
        let i = slots.next().context("视频数量超过启用机位，未更改绑定")?;
        replace_video(&mut copy[i], path);
    }
    units.clone_from_slice(&copy);
    Ok(files.len())
}
fn replace_video(b: &mut Binding, path: &Path) {
    let file = path.to_string_lossy();
    if b.addr != file {
        b.addr = file.into_owned();
        b.offset = 0;
        b.matte = None;
    }
    b.enabled = true;
}
impl Media {
    pub fn audit(&self) -> Option<&crate::field::Audit> {
        self.session
            .as_ref()
            .map(|s| &s.audit)
            .or(self.recording_audit.as_ref())
    }
    pub fn external(&self) -> bool {
        self.archive.is_some() || self.session.is_some()
    }
    pub fn playing(&self) -> bool {
        self.session.as_ref().is_some_and(|x| x.playing)
            || self.archive.as_ref().is_some_and(|x| x.playing)
    }
    pub fn pause(&mut self) {
        if let Some(s) = &mut self.session {
            s.playing = false;
        }
        if let Some(s) = &mut self.archive {
            s.playing = false;
        }
    }
    pub fn label(&self) -> &'static str {
        if let Some(s) = &self.session {
            if s.live {
                "RTSP 实况"
            } else {
                "本地视频"
            }
        } else if self.archive.is_some() {
            "录制回放"
        } else {
            "三维仿真"
        }
    }
    pub fn frame(&self, craft: Vehicle, t: f32) -> (Vehicle, f32) {
        if let Some(a) = &self.archive {
            (a.row().pose, a.row().t_us as f32 * 1e-6)
        } else if let Some(s) = &self.session {
            let mut body = Vehicle::default();
            body.pos.z = craft.pos.z;
            (body, s.pts as f32 * 1e-6)
        } else {
            (craft, t)
        }
    }
    pub fn original_pts(&self) -> u64 {
        if let Some(a) = &self.archive {
            return a.row().position_us;
        }
        self.session.as_ref().map_or(0, |s| s.pts)
    }
    pub fn frame_pts(&self, i: usize) -> Option<u64> {
        if let Some(a) = &self.archive {
            return a.row().camera_pts.get(i).copied().flatten();
        }
        self.session.as_ref()?.info(i)?.pts
    }
    fn mask(&self) -> u32 {
        if let Some(s) = &self.session {
            s.mask()
        } else {
            self.archive.as_ref().map_or(0, |a| a.row().mask)
        }
    }
    pub fn render(&mut self, g: &mut Gpu, input: Inputs<'_>) -> Result<()> {
        if let Some(s) = &mut self.session {
            g.render_video(input, s)?;
        } else if let Some(a) = &mut self.archive {
            g.render_video(input, a)?;
        } else {
            g.render(input);
        }
        Ok(())
    }
    pub fn write(&mut self, g: &Gpu, input: Inputs<'_>) -> Result<()> {
        let Some(r) = &mut self.record else {
            return Ok(());
        };
        let mut row = Row::new(
            r.elapsed(),
            input.time,
            input.project.plan(),
            input.craft,
            input.ocean,
            input.view,
        );
        if let Some(s) = &self.session {
            row.position_us = s.pts;
            for (i, t) in row.camera_pts.iter_mut().enumerate() {
                if t.is_some() {
                    *t = s.info(i).and_then(|v| v.pts);
                }
            }
        }
        if row.camera_pts.iter().any(|t| t.is_some()) || r.frames > 0 {
            r.capture(g, row)?;
        }
        Ok(())
    }
    pub fn stop_record(&mut self) -> Result<Option<String>> {
        if let Some(mut r) = self.record.take() {
            r.finish()?;
            ensure!(r.frames > 0, "本段没有收到有效帧");
            self.last = Some(r.dir.join(record::FILE));
            return Ok(Some(format!(
                "录制完成    {} 帧    跳过 {} 帧    {}",
                r.frames,
                r.dropped,
                r.dir.display()
            )));
        }
        Ok(None)
    }
    pub fn reset_bindings(&mut self) {
        self.bindings.clear();
    }
    pub fn signal_label(&self, i: usize) -> &'static str {
        if let Some(s) = &self.session {
            if s.binding(i).is_none_or(|b| !b.enabled) {
                return "未接入";
            }
            if s.finished {
                return "输入已结束";
            }
            if let Some(info) = s.info(i) {
                if info.error {
                    return if s.live {
                        "断流 · 重连中"
                    } else {
                        "读取失败"
                    };
                }
                if info.end {
                    return "已读完";
                }
                if info.count == 0 {
                    return "等待输入";
                }
            }
            return "未对齐";
        }
        if let Some(a) = &self.archive {
            if !a.included(i) {
                return "未录制该路";
            }
            "该帧缺失"
        } else {
            "模拟断流"
        }
    }
    pub fn channel(&self, i: usize) -> String {
        if let Some(s) = &self.session {
            if let Some(info) = s.info(i) {
                if let Some(t) = info.pts {
                    return format!(
                        "{}     {}     Δ {:+.1} ms",
                        info.backend,
                        timed(t as f32 * 1e-6),
                        (t as f64 - s.pts as f64) / 1000.
                    );
                }
                return info.message;
            }
            return "未绑定视频源".into();
        }
        if let Some(a) = &self.archive
            && let Some(Some(t)) = a.row().camera_pts.get(i)
        {
            return format!(
                "原始时间    {}     第 {} 帧",
                timed(*t as f32 * 1e-6),
                a.current + 1
            );
        }
        "无视频输入".into()
    }
    fn position(&self) -> f32 {
        self.frame(Vehicle::default(), 0.).1
    }
    fn duration(&self) -> Option<f32> {
        self.session
            .as_ref()
            .and_then(|s| s.total())
            .or_else(|| self.archive.as_ref().map(|a| a.duration()))
    }
    fn seek_time(&mut self, p: &Plan, t: f32) -> Result<()> {
        let us = (t as f64 * 1e6).round() as u64;
        if let Some(a) = &mut self.archive {
            a.seek(us);
        }
        if let Some(s) = &mut self.session
            && !s.live
        {
            let limit = s
                .total()
                .map_or(u64::MAX, |total| (total as f64 * 1e6) as u64);
            s.restart(
                p,
                us.min(limit.saturating_sub(1_000_000 / QUALITY[s.quality].3 as u64)),
            )?;
        }
        Ok(())
    }
    fn toggle_play(&mut self, p: &Plan) -> Result<()> {
        if let Some(a) = &mut self.archive {
            if !a.playing && a.current + 1 == a.rows.len() {
                a.seek(0);
            }
            a.playing = !a.playing;
        }
        if let Some(s) = &mut self.session {
            if s.finished {
                s.restart(p, 0)?;
            }
            s.playing = !s.playing;
        }
        Ok(())
    }
    fn wall_active(&self) -> bool {
        self.wall.load(Ordering::Relaxed)
    }
    pub fn close_wall(&mut self) {
        self.wall.store(false, Ordering::Relaxed);
    }
}
impl Studio {
    pub fn open_media(&mut self, tab: usize) {
        let p = self.state.plan();
        if !self
            .media
            .bindings
            .iter()
            .map(|b| &b.id)
            .eq(p.units.iter().map(|u| &u.id))
        {
            self.media.bindings = p
                .units
                .iter()
                .map(|u| Binding {
                    id: u.id.clone(),
                    ..Default::default()
                })
                .collect();
        }
        self.media.quality = self.quality;
        self.media.open = true;
        self.media.tab = tab;
        self.media.problem.clear();
        self.track_popup = false;
        self.params = false;
    }
    pub fn finish_media(&mut self) {
        match self.media.stop_record() {
            Ok(Some(t)) => self.note(t),
            Ok(None) => {}
            Err(e) => self.warn(format!("录制已停止 · {e}")),
        }
        self.media.open = false;
        self.media.session = None;
        self.media.archive = None;
        self.media.recording_audit = None;
        self.media.seek = None;
        self.media.step = false;
        if let Some(last) = self.media.previous.take() {
            self.view = last.view;
            self.quality = last.quality;
            self.ocean = last.ocean;
            self.leftcam = last.channel;
            self.wall = last.wall;
            self.source_pin = None;
            self.focus = None;
            self.dirty = true;
        }
    }
    fn begin_external(&mut self, quality: usize, first: Option<usize>) {
        self.media.previous = Some(Previous {
            quality: self.quality,
            view: self.view.clone(),
            ocean: self.ocean,
            channel: self.leftcam,
            wall: self.wall,
        });
        self.quality = quality;
        self.flow.probe = None;
        self.flow.frame_pair = None;
        self.wall = false;
        self.leftcam = first;
        self.source_pin = None;
        self.focus = None;
        self.video_page = 0;
        self.sim.control().playing = false;
        self.view.signal_loss = u32::MAX;
        if self.view.stitch == Stitch::Depth {
            self.view.stitch = Stitch::Bowl;
        }
        self.media.open = false;
        self.dirty = true;
    }
    pub fn connect_media(&mut self) -> Result<()> {
        ensure!(self.media.record.is_none(), "请先结束当前录制");
        let data = &self.media;
        let p = self.state.plan();
        let session = Session::open(
            p,
            &data.bindings,
            data.quality,
            data.decoder,
            data.delay,
            0,
            data.tolerance_ms,
        )?;
        let first = p
            .units
            .iter()
            .zip(&data.bindings)
            .position(|(u, b)| u.enabled && b.enabled);
        self.finish_media();
        self.begin_external(session.quality, first);
        self.media.session = Some(session);
        Ok(())
    }
    pub fn open_take(&mut self, file: &Path) -> Result<()> {
        ensure!(self.media.record.is_none(), "请先结束当前录制");
        let a = Replay::open(file)?;
        let project = self.store.import(&a.path())?;
        ensure!(a.same_ids(project.plan()), "机位顺序与录像不符");
        self.finish_media();
        if self.state.plan() != project.plan() || self.state.project().robot != project.robot {
            if let Some(i) = self
                .state
                .projects
                .iter()
                .position(|p| p.robot == project.robot && p.plan() == project.plan())
            {
                self.state.active = i;
                self.changed_plan();
            } else {
                self.add_project(project);
                self.note("录像使用另一套布局，已导入配套工程副本");
            }
            self.align_analysis_scene();
        }
        self.switch(Page::Sim);
        self.begin_external(
            a.quality,
            a.row().camera_pts.iter().position(Option::is_some),
        );
        self.ocean = a.row().ocean;
        let row = &a.row().view;
        self.view.fusion = row.fusion;
        self.view.body = row.body;
        self.view.blend = row.blend;
        self.view.sources = row.sources;
        self.view.radius = row.radius;
        if row.stitch != Stitch::Depth {
            self.view.stitch = row.stitch;
        } else {
            self.view.stitch = Stitch::Bowl;
            self.note("录像仅保存彩色输入，回放使用碗面投影，录制时的深度融合图保留在 fusion 目录");
        }
        self.media.recording_audit = Some(crate::field::Audit::replay(&a, self.state.plan()));
        self.media.archive = Some(a);
        self.media.last = Some(file.to_owned());
        Ok(())
    }
    pub fn begin_record(&mut self, parent: &Path) -> Result<()> {
        ensure!(self.media.archive.is_none(), "回放时请使用同步抓帧");
        ensure!(self.media.record.is_none(), "已在录制");
        ensure!(
            self.state.plan().units.iter().any(|u| u.enabled),
            "请先启用相机"
        );
        let r = Recorder::new(
            parent,
            &self.store,
            &self.gpu,
            self.state.project(),
            self.media.rate,
            self.media.label(),
            self.media
                .session
                .as_ref()
                .map(|s| (s.input_mask(), s.audit.tolerance_ms())),
        )?;
        self.media.record = Some(r);
        self.media.open = false;
        self.dirty = true;
        if let Some(s) = &mut self.media.session {
            s.playing = true;
        } else {
            self.sim.control().playing = true;
        }
        Ok(())
    }
    pub fn media_tick(&mut self, ctx: &Context) {
        if self.media.record.as_ref().is_some_and(|r| r.broken()) {
            let problem = self
                .media
                .stop_record()
                .err()
                .map_or_else(|| "录制意外停止".into(), |e| e.to_string());
            self.warn(problem);
        }
        if !self.media.external() || self.page != Page::Sim || self.seams.is_some() {
            return;
        }
        let m = &mut self.media;
        let mut err = None;
        if !m.open
            && !self.help
            && !ctx.wants_keyboard_input()
            && ctx.input(|i| i.key_pressed(Key::Space))
            && let Err(e) = m.toggle_play(self.state.plan())
        {
            err = Some(e.to_string());
        }
        if let Some(s) = &mut m.session {
            let advanced = s.step(m.step);
            self.dirty |= advanced;
            if m.step && !advanced && !s.finished {
                ctx.request_repaint_after(Duration::from_millis(10));
                return;
            }
            if s.finished && m.record.is_some() {
                match m.stop_record() {
                    Ok(Some(t)) => self.note(t),
                    Err(e) => self.warn(e.to_string()),
                    _ => {}
                }
                return;
            }
        }
        if let Some(a) = &mut m.archive {
            self.dirty |= a.advance(m.step);
            self.ocean = a.row().ocean;
        }
        m.step = false;
        self.view.signal_loss = m.mask();
        if m.playing()
            || m.session.as_ref().is_some_and(|s| s.live)
            || m.archive.as_ref().is_some_and(|a| a.pending())
        {
            ctx.request_repaint_after(Duration::from_millis(if m.playing() { 9 } else { 175 }));
        }
        if let Some(e) = err {
            self.warn(e);
        }
    }
}
pub(crate) fn demo_bindings(dir: &Path, plan: &Plan) -> Result<Vec<Binding>> {
    let mut bindings: Vec<_> = plan
        .units
        .iter()
        .map(|u| Binding {
            id: u.id.clone(),
            ..Default::default()
        })
        .collect();
    for b in &mut bindings {
        ensure!(
            b.id.bytes().all(|c| c.is_ascii_alphanumeric()),
            "示例机位名称不匹配"
        );
        b.addr = dir
            .join(format!("{}.mp4", b.id))
            .to_string_lossy()
            .into_owned();
        b.offset = 0;
        b.enabled = true;
        b.matte = Some(dir.join(format!("{}-mask.png", b.id)));
        b.validate()?;
    }
    Ok(bindings)
}
pub(crate) fn demo_directory() -> Option<PathBuf> {
    let override_path = std::env::var_os("UW_VISION_EXAMPLES").map(PathBuf::from);
    let root = override_path.or_else(|| {
        Some(
            std::env::current_exe()
                .ok()?
                .parent()?
                .join("examples")
                .join("videos"),
        )
    })?;
    (root.is_absolute() && root.join("project.uwv").is_file()).then_some(root)
}
impl Studio {
    pub fn load_demo_media(&mut self) -> Result<()> {
        let dir = demo_directory().context("未找到随发布包提供的 examples/videos 文件夹")?;
        let project = self.store.import(&dir.join("project.uwv"))?;
        ensure!(self.media.record.is_none(), "请先结束录制");
        ensure!(
            project.plan() == crate::samples::reference()?.plan(),
            "样片清单与当前版示例不符"
        );
        let bindings = demo_bindings(&dir, project.plan())?;
        if self.state.plan() != project.plan() || self.state.project().robot != project.robot {
            self.finish_media();
            if let Some(i) = self
                .state
                .projects
                .iter()
                .position(|p| p.robot == project.robot && p.plan() == project.plan())
            {
                self.state.active = i;
                self.changed_plan();
            } else {
                self.add_project(project);
            }
            self.align_analysis_scene();
            self.switch(Page::Sim);
            self.note("已切换至 ARV 2500 示例，当前工程保留在工程中心");
        }
        self.open_media(0);
        self.media.bindings = bindings;
        Ok(())
    }
    pub fn media_dialog(&mut self, ctx: &Context) {
        if !self.media.open {
            return;
        }
        let w = (ctx.content_rect().width() - 90.).clamp(838., 1084.);
        let h = (ctx.content_rect().height() - 95.).clamp(480., 680.);
        let mut close = false;
        let m = Modal::new(Id::new("media-dialog"))
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(20.)
                    .corner_radius(10.)
                    .stroke(Stroke::new(1_f32, EDGE)),
            )
            .show(ctx, |ui| {
                ui.set_min_size(vec2(w, h));
                ui.set_max_width(w);
                let p = ui.painter().clone();
                let r = ui.max_rect();
                let x = r.left();
                let y = r.top();
                let edge = x + w;
                strong(
                    &p,
                    pos2(x, y + 17.),
                    Align2::LEFT_CENTER,
                    "视频与录制",
                    19.,
                    TEXT,
                );
                let status = format!(
                    "{}    ·    {} 个机位",
                    self.media.label(),
                    self.state.plan().units.len()
                );
                txt(
                    &p,
                    pos2(x + 127., y + 18.),
                    Align2::LEFT_CENTER,
                    status,
                    13.,
                    MINT,
                );
                if let Some(k) = segment(
                    ui,
                    rect(edge - 420., y, 366., 35.),
                    "media-tab",
                    &["接入配置", "通道状态", "录制与回放"],
                    self.media.tab,
                ) {
                    self.media.tab = k;
                    self.media.problem.clear();
                }
                if command(
                    ui,
                    rect(edge - 34., y, 34., 34.),
                    "media-close",
                    Some(Icon::Close),
                    "",
                    Tone::Quiet,
                )
                .clicked()
                {
                    close = true;
                }
                let stage = rect(x, y + 52., w, h - 118.);
                let foot = rect(x, y + h - 52., w, 52.);
                divider(&p, foot);
                match self.media.tab {
                    0 => self.binding_list(ui, stage),
                    1 => self.stream_status(ui, stage),
                    _ => self.record_settings(ui, stage),
                }
                let n = self.media.bindings.iter().filter(|b| b.enabled).count();
                let desc = if !self.media.problem.is_empty() {
                    self.media.problem.clone()
                } else if self.media.tab == 0 {
                    format!("已选 {n} 路    ·    地址仅留在本次会话，密码会传给本机 FFmpeg 进程")
                } else if self.media.tab == 1 {
                    if let Some(a) = self.media.audit(){
                        let limit=a.tolerance_ms();
                        format!("组容差 ±{limit} ms    ·    两路间最多 {} ms    ·    缺失或超差的输入不参与融合",limit*2)
                    }else{
                        "仿真使用同一场景时刻。外部视频可在接入配置中设置组容差。".to_owned()
                    }
                } else {
                    "每段建立新目录，保留工程、原图、融合图与时间索引。".to_string()
                };
                let note = rect(x, foot.top() + 12., w - 330., 39.);
                fit_text(
                    &p,
                    note,
                    &desc,
                    FontId::proportional(13.),
                    if self.media.problem.is_empty() {
                        SUB
                    } else {
                        AMBER
                    },
                );
                ui.interact(note, ui.make_persistent_id("media-warning"), Sense::hover())
                    .on_hover_text(desc);
                let end = rect(edge - 142., foot.top() + 14., 142., 36.);
                let back = rect(edge - 291., foot.top() + 14., 138., 36.);
                if self.media.tab == 2 {
                    if command(
                        ui,
                        back,
                        "pick-recording",
                        Some(Icon::Folder),
                        "打开录像",
                        Tone::Secondary,
                    )
                    .clicked()
                        && let Some(file) = rfd::FileDialog::new()
                            .set_title("打开 recording.uwrec")
                            .add_filter("UW 录像", &["uwrec"])
                            .pick_file()
                        && let Err(e) = self.open_take(&file)
                    {
                        self.media.problem = format!("{e:#}");
                    }
                    if self.media.record.is_some() {
                        if command(
                            ui,
                            end,
                            "finish-take",
                            Some(Icon::Stop),
                            "结束录制",
                            Tone::Danger,
                        )
                        .clicked()
                        {
                            self.stop_recording();
                        }
                    } else if self.media.archive.is_some() {
                        if command(
                            ui,
                            end,
                            "exit-recording",
                            Some(Icon::Back),
                            "返回仿真",
                            Tone::Primary,
                        )
                        .clicked()
                        {
                            self.finish_media();
                        }
                    } else if command(
                        ui,
                        end,
                        "start-take",
                        Some(Icon::Record),
                        "选择目录录制",
                        Tone::Primary,
                    )
                    .clicked()
                        && let Some(folder) = rfd::FileDialog::new()
                            .set_title("选择录制目录")
                            .pick_folder()
                        && let Err(e) = self.begin_record(&folder)
                    {
                        self.media.problem = e.to_string();
                    }
                } else {
                    if self.media.external()
                        && command(
                            ui,
                            back,
                            "return-sim",
                            Some(Icon::Back),
                            "返回仿真",
                            Tone::Secondary,
                        )
                        .clicked()
                    {
                        self.finish_media();
                    }
                    if self.media.tab == 1 {
                        if command(
                            ui,
                            end,
                            "media-done",
                            Some(Icon::Check),
                            "关闭",
                            Tone::Primary,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    } else if command(
                        ui,
                        end,
                        "connect",
                        Some(Icon::Play),
                        if self.media.session.is_some() {
                            "重新接入"
                        } else {
                            "开始接入"
                        },
                        Tone::Primary,
                    )
                    .clicked()
                        && let Err(e) = self.connect_media()
                    {
                        self.media.problem = format!("{e:#}");
                    }
                }
            });
        if m.should_close() || close {
            self.media.open = false;
        }
    }
    fn binding_list(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        let x = r.left();
        let y = r.top();
        let end = r.right();
        let w = r.width();
        let row = rect(x, y, w, 40.);
        let mut options = child(ui, rect(x, y + 1., w - 270., 39.), "media-options");
        let m = &mut self.media;
        options.horizontal(|ui| {
            sub(ui, "解码");
            ComboBox::from_id_salt("decoder")
                .selected_text(DECODERS[m.decoder])
                .width(110.)
                .show_ui(ui, |ui| {
                    for (j, name) in DECODERS.iter().enumerate() {
                        ui.selectable_value(&mut m.decoder, j, *name);
                    }
                });
            ui.add_space(6.);
            sub(ui, "输出");
            let (_, a, b, hz) = QUALITY[m.quality];
            ComboBox::from_id_salt("decode-quality")
                .selected_text(format!("{a} × {b}   /   {hz} fps"))
                .width(178.)
                .show_ui(ui, |ui| {
                    for (j, (_, a, b, hz)) in QUALITY.iter().enumerate() {
                        ui.selectable_value(&mut m.quality, j, format!("{a} × {b}   /   {hz} fps"));
                    }
                });
            ui.add_space(6.);
            sub(ui, "缓存");
            ui.add(DragValue::new(&mut m.delay).range(0..=1000).suffix(" ms"))
                .on_hover_text("网络流的对齐等待时间。过小会增加缺帧，过大可能超过内存队列。");
            ui.add_space(6.);
            sub(ui,"组容差");
            ui.add(DragValue::new(&mut m.tolerance_ms).range(1..=20).prefix("±").suffix(" ms"))
                .on_hover_text("每路与组时间的最大偏差。两路之间最多相差此值的两倍。调小可减少时差，同时可能增加缺帧。修改后请重新接入。");
        });
        if command(
            ui,
            rect(end - 257., y, 127., 34.),
            "media-demo",
            Some(Icon::Play),
            "示例视频",
            Tone::Secondary,
        )
        .on_hover_text("切换至 ARV 2500 全方向推荐方案并载入 10 路样片与机身遮罩")
        .clicked()
            && let Err(e) = self.load_demo_media()
        {
            self.media.problem = e.to_string();
        }
        if command(
            ui,
            rect(end - 123., y, 123., 34.),
            "select-files",
            Some(Icon::Folder),
            "批量选取",
            Tone::Secondary,
        )
        .on_hover_text("优先匹配同名机位。其余按顺序分配。换源将清除该路旧遮罩和时间偏移。")
        .clicked()
            && let Some(files) = source_files().pick_files()
        {
            self.media.problem =
                match map_files(&mut self.media.bindings, self.state.plan(), &files) {
                    Ok(_) => String::new(),
                    Err(e) => e.to_string(),
                };
        }
        let head = rect(x, row.bottom() + 7., w, 32.);
        p.rect_filled(head, 5, BAR);
        for (off, text) in [
            (13., "启用"),
            (64., "相机机位"),
            (211., "本地文件或 RTSP 地址"),
            (w - 276., "源文件"),
            (w - 208., "偏移 / ms"),
            (w - 105., "融合遮罩"),
        ] {
            txt(
                &p,
                head.left_center() + vec2(off, 0.),
                Align2::LEFT_CENTER,
                text,
                12.5,
                SUB,
            );
        }
        let table = rect(x, head.bottom() + 1., w, r.bottom() - head.bottom() - 46.);
        let mut area = child(ui, table, "source-table");
        area.spacing_mut().item_spacing.y = 0.;
        let plan = self.state.plan();
        ScrollArea::vertical()
            .id_salt("bindings")
            .auto_shrink([false, false])
            .show(&mut area, |ui| {
                for (i, (b, u)) in self.media.bindings.iter_mut().zip(&plan.units).enumerate() {
                    let item = pad_row(ui, 44.);
                    let y = item.center().y;
                    let p = ui.painter().clone();
                    if i % 2 == 1 {
                        p.rect_filled(item, 3, rgb(0x1c242f));
                    }
                    let mut check = child(ui, rect(x + 16., y - 14., 38., 30.), ("bind-en", i));
                    check
                        .add_enabled(u.enabled, Checkbox::without_text(&mut b.enabled))
                        .on_disabled_hover_text("该机位在安装方案中已停用");
                    fit_text(
                        &p,
                        rect(x + 64., y - 17., 143., 34.),
                        format!("{}   {}", u.id, u.label),
                        FontId::proportional(13.5),
                        if u.enabled { TEXT } else { DIM },
                    );
                    let slot = rect(x + 210., y - 15., w - 499., 30.);
                    let mut entry = child(ui, slot, ("source", i));
                    let hide = b.addr.is_empty() || b.live() || b.addr.contains('@');
                    let paste = entry.add_sized(
                        slot.size(),
                        TextEdit::singleline(&mut b.addr)
                            .password(hide)
                            .hint_text("粘贴地址或选择文件"),
                    );
                    if paste.changed() {
                        b.matte = None;
                        b.offset = 0;
                        b.enabled = u.enabled && !b.addr.is_empty();
                    }
                    let pick = rect(end - 281., y - 15., 53., 30.);
                    if command(
                        ui,
                        pick,
                        ("video-file", i),
                        Some(Icon::Folder),
                        "",
                        Tone::Quiet,
                    )
                    .on_hover_text("指定本地视频")
                    .clicked()
                        && let Some(path) = source_files().pick_file()
                    {
                        replace_video(b, &path);
                        b.enabled = u.enabled;
                    }
                    let mut adj = child(ui, rect(end - 207., y - 14., 85., 29.), ("clock", i));
                    adj.add_sized(
                        [75., 28.],
                        DragValue::new(&mut b.offset).range(-60000..=60000),
                    )
                    .on_hover_text("正值延后显示。网络流的负偏移绝对值应小于缓存时间。");
                    let clear = b.matte.is_some();
                    if command(
                        ui,
                        rect(end - 108., y - 15., 85., 30.),
                        ("mask", i),
                        Some(if clear { Icon::Check } else { Icon::Plus }),
                        if clear { "已载入" } else { "遮罩" },
                        if clear { Tone::Selected } else { Tone::Quiet },
                    )
                    .on_hover_text(if clear {
                        "单击移除当前遮罩"
                    } else {
                        "选择 8 位灰度 PNG。白色参与拼接，黑色排除。"
                    })
                    .clicked()
                    {
                        b.matte = if clear {
                            None
                        } else {
                            rfd::FileDialog::new()
                                .add_filter("8 位灰度遮罩", &["png"])
                                .pick_file()
                        };
                    }
                }
            });
        let ready = decoder::ffmpeg().is_ok();
        let msg = if ready {
            "批量文件优先按机位编号匹配。文件和网络流分开接入，修改后需重新接入。"
        } else {
            "未找到 FFmpeg。将 ffmpeg.exe 放入程序旁的 tools 目录，或添加到 PATH。"
        };
        txt(
            &p,
            pos2(x, r.bottom() - 20.),
            Align2::LEFT_CENTER,
            msg,
            13.,
            if ready { DIM } else { AMBER },
        );
        if command(
            ui,
            rect(end - 106., r.bottom() - 36., 106., 30.),
            "reset-input",
            Some(Icon::Reset),
            "清空配置",
            Tone::Quiet,
        )
        .clicked()
        {
            self.media.reset_bindings();
            self.open_media(0);
        }
    }
    fn stream_status(&mut self, ui: &mut Ui, r: Rect) {
        let plan = self.state.plan();
        let m = &self.media;
        let x = r.left();
        let y = r.top();
        let w = r.width();
        let p = ui.painter().clone();
        let valid = plan
            .units
            .iter()
            .enumerate()
            .filter(|(i, u)| u.enabled && self.view.receiving(*i))
            .count();
        let (_, a, b, fps) = QUALITY[self.quality];
        let title = format!(
            "有效输入    {valid} / {}            输出    {a} × {b}    ·    上限 {fps} fps            组时间    {}",
            m.audit().map_or_else(
                || plan.units.iter().filter(|u| u.enabled).count(),
                |a| a.active_count()
            ),
            timed(m.frame(self.sim.pose, self.sim.clock().t).1)
        );
        txt(&p, pos2(x, y + 17.), Align2::LEFT_CENTER, title, 14., TEXT);
        if let Some(session) = &m.session {
            txt(
                &p,
                pos2(r.right() - 6., y + 17.),
                Align2::RIGHT_CENTER,
                if session.live {
                    format!("缓存 {} ms", session.late_ms)
                } else {
                    "文件时钟".to_owned()
                },
                13.,
                SUB,
            );
        }
        let head = rect(x, y + 44., w, 32.);
        p.rect_filled(head, 4, BAR);
        let widths = [0.018, 0.20, 0.401, 0.53, 0.655, 0.755, 0.86, 0.94];
        for (off, name) in widths.into_iter().zip([
            "机位",
            "状态",
            "解码",
            "时间 / s",
            "差值 / ms",
            "已收帧",
            "跳过",
            "重连",
        ]) {
            txt(
                &p,
                head.left_center() + vec2(w * off, 0.),
                Align2::LEFT_CENTER,
                name,
                12.5,
                SUB,
            );
        }
        let list = rect(
            x,
            head.bottom(),
            w,
            r.bottom() - head.bottom() - if m.audit().is_some() { 85. } else { 52. },
        );
        let mut area = child(ui, list, "status-body");
        area.spacing_mut().item_spacing.y = 0.;
        ScrollArea::vertical()
            .id_salt("status-list")
            .auto_shrink([false, false])
            .show(&mut area, |ui| {
                for (i, u) in plan.units.iter().enumerate() {
                    let row = pad_row(
                        ui,
                        ((list.height() - 2.) / plan.units.len().max(1) as f32)
                            .floor()
                            .clamp(29., 37.),
                    );
                    if let Some(tip) = m.audit().and_then(|a| a.tip(i)) {
                        ui.interact(
                            row,
                            ui.make_persistent_id(("channel-timing", i)),
                            Sense::hover(),
                        )
                        .on_hover_text(tip);
                    }
                    let p = ui.painter();
                    if i % 2 != 0 {
                        p.rect_filled(row, 3, rgb(0x1c242f));
                    }
                    let active = u.enabled && self.view.receiving(i);
                    let s = m.session.as_ref().and_then(|s| s.info(i));
                    let stamp = s
                        .as_ref()
                        .and_then(|v| v.pts)
                        .or_else(|| m.archive.as_ref().and_then(|a| a.row().camera_pts[i]))
                        .or_else(|| {
                            (!m.external() && active)
                                .then(|| crate::video::timestamp(self.sim.clock().t))
                        });
                    let delta = if let Some(session) = &m.session {
                        session.pts
                    } else if let Some(a) = &m.archive {
                        a.row().position_us
                    } else {
                        stamp.unwrap_or(0)
                    };
                    let label = if !u.enabled {
                        "布局已停用".into()
                    } else if let Some(st) = &s {
                        if active {
                            st.message.clone()
                        } else {
                            m.signal_label(i).into()
                        }
                    } else if active {
                        "有效".into()
                    } else {
                        m.signal_label(i).into()
                    };
                    let backend =
                        s.as_ref()
                            .map(|s| s.backend.as_str())
                            .unwrap_or(if m.archive.is_some() {
                                "PNG"
                            } else if !m.external() {
                                "GPU"
                            } else {
                                "—"
                            });
                    let info =
                        |v: Option<usize>| v.map_or_else(|| "—".to_owned(), |n| format!("{n}"));
                    let cells = [
                        format!("{}  {}", u.id, u.label),
                        label,
                        backend.into(),
                        stamp.map_or_else(|| "—".to_owned(), |v| format!("{:.3}", v as f64 * 1e-6)),
                        stamp.map_or_else(
                            || "—".to_owned(),
                            |v| format!("{:+.1}", (v as f64 - delta as f64) / 1000.),
                        ),
                        info(s.as_ref().map(|s| s.count)),
                        info(s.as_ref().map(|s| s.dropped)),
                        info(s.as_ref().map(|s| s.restarts)),
                    ];
                    for (j, c) in cells.into_iter().enumerate() {
                        let col = if j == 1 {
                            if active {
                                MINT
                            } else if u.enabled {
                                AMBER
                            } else {
                                DIM
                            }
                        } else if j == 0 {
                            TEXT
                        } else {
                            SUB
                        };
                        fit_text(
                            p,
                            rect(
                                x + widths[j] * w,
                                row.top(),
                                w * (widths.get(j + 1).copied().unwrap_or(1.) - widths[j]) - 5.,
                                row.height(),
                            ),
                            c,
                            FontId::proportional(13.),
                            col,
                        );
                    }
                }
            });
        let info = if m.session.as_ref().is_some_and(|s| s.live) {
            "RTSP 使用解码时间戳与本机到达时刻估计相对时钟。跳过含降帧、超时及队列溢出，实机仍需同步标定。"
        } else if m.session.is_some() {
            "文件从各自第一帧计时，按输出帧率重采样。差值是修正后各路帧时间减去组时间。"
        } else if m.archive.is_some() {
            "显示采集时各通道的原始时间。回放按录制索引重新融合。"
        } else {
            "仿真相机使用同一场景时刻。接入文件或网络流后可查看每路解码、时差和重连状态。"
        };
        txt(
            &p,
            pos2(x, r.bottom() - 22.),
            Align2::LEFT_CENTER,
            info,
            13.,
            DIM,
        );
        if let Some(audit) = m.audit() {
            let note = rect(x, r.bottom() - 74., w - 156., 32.);
            fit_text(
                &p,
                note,
                audit.headline(m.archive.is_some()),
                FontId::proportional(13.),
                TEXT,
            );
            ui.interact(note,ui.make_persistent_id("audit-hint"),Sense::hover()).on_hover_text("齐帧表示统计范围内各路均有图像。至少两路有效时统计路间最大时间差。P95 指 95% 的这些组不超过所示数值。文件重新定位会重新计数。");
            if command(
                ui,
                rect(r.right() - 141., r.bottom() - 76., 141., 31.),
                "field-export",
                Some(Icon::Export),
                "导出复测记录",
                Tone::Secondary,
            )
            .on_hover_text(
                "导出 CSV 或 JSON，含缺帧、连续缺失、重连、实际解码与时差统计。不会保存视频地址。",
            )
            .clicked()
                && let Some(file) = rfd::FileDialog::new()
                    .set_title("保存多路视频复测记录")
                    .add_filter("复测表", &["csv"])
                    .add_filter("复测数据", &["json"])
                    .set_file_name("UW-视频复测")
                    .save_file()
            {
                let path = if file
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("json"))
                {
                    file
                } else {
                    file.with_extension("csv")
                };
                match audit
                    .summary(m.session.as_ref(), plan, self.quality)
                    .write(&path)
                {
                    Ok(()) => self.note(format!("复测记录已保存  {}", path.display())),
                    Err(e) => self.media.problem = format!("复测记录未保存 · {e}"),
                }
            }
        }
    }
    fn stop_recording(&mut self) {
        match self.media.stop_record() {
            Ok(Some(t)) => {
                self.media.open = false;
                self.note(t);
            }
            Ok(None) => {}
            Err(e) => {
                self.media.problem = e.to_string();
                self.warn(e.to_string());
            }
        }
    }
    fn record_settings(&mut self, ui: &mut Ui, r: Rect) {
        let y = r.top();
        let x = r.left();
        let w = r.width();
        let p = ui.painter().clone();
        let n = self.state.plan().units.iter().filter(|u| u.enabled).count();
        let (_, a, b, rate) = QUALITY[self.quality];
        let count = self.state.plan().units.len();
        let stage = rect(x, y, w * 0.5, r.height());
        let detail = rect(stage.right() + 22., y, w * 0.5 - 22., r.height());
        p.rect_filled(stage, 8, BAR);
        let fit = image_rect(stage.shrink2(vec2(12., 42.)), self.gpu.views.aspect());
        if self.previous_output == Some(Output::Monitor) {
            pic(&p, fit, self.gpu.views.ids[2]);
        } else if let Some(id) = self.gpu.streams.ids.first() {
            pic(&p, image_rect(fit, self.gpu.streams.aspect()), *id);
        }
        txt(
            &p,
            stage.left_top() + vec2(16., 21.),
            Align2::LEFT_CENTER,
            if self.previous_output == Some(Output::Monitor) {
                "当前融合画面"
            } else {
                "第一路输入"
            },
            14.,
            TEXT,
        );
        txt(
            &p,
            stage.left_bottom() + vec2(16., -22.),
            Align2::LEFT_CENTER,
            format!(
                "{}   ·   已启用 {n} / {count} 路   ·   {a} × {b}",
                self.media.label()
            ),
            13.,
            SUB,
        );
        let mut options = child(ui, detail, "rec-options");
        let mut recent = None;
        ScrollArea::vertical().auto_shrink([false,false]).show(&mut options,|ui|{
            title(ui,"多路无损录制");
            ui.add_space(5.);
            if let Some(r)=&self.media.record{
                tag(ui,format!("录制中    {}    ·    {} 帧    ·    跳过 {} 帧",timed(r.elapsed()as f32*1e-6),r.frames,r.dropped),MINT);
                sub(ui,r.dir.display().to_string());
            }else if let Some(a)=&self.media.archive{
                tag(ui,format!("正在回放    {} / {} 帧    ·    已跳过 {} 帧",a.current+1,a.rows.len(),a.dropped),MINT);
            }else{
                self.media.rate=self.media.rate.min(rate);
                sub(ui,"目标采集频率");
                let rates=[1,5,10,15,25,30];
                ui.horizontal_wrapped(|ui|{
                    for hz in rates {
                        if hz<=rate&&chip(ui,format!("{hz} fps"),hz==self.media.rate).clicked(){self.media.rate=hz;}
                    }
                });
                let bw=(a*b*n as u32+self.gpu.views.w*self.gpu.views.h)as f64*4.*self.media.rate as f64/(1024.*1024.);
                tag(ui,format!("压缩前约 {bw:.1} MiB/s    ·    建议先录制 5 秒"),AMBER);
            }
            ui.add_space(6.);
            sub(ui,"保存当前输出分辨率的原图和融合图。写盘跟不上时会跳帧并记录数量，切换方案或退出时会结束录制。");
            line(ui);
            title(ui,"回放与重新拼接");
            ui.add_space(5.);
            sub(ui,"选择 recording.uwrec，保留同目录工程与图像文件。若布局不同会载入配套工程副本。回放支持四种彩色投影。");
            if let Some(dir)=demo_directory(){
                let demo=dir.join("take").join(record::FILE);
                if demo.is_file(){
                    ui.add_space(7.);
                    let button=chip(ui,"回放 10 路示例    ·    无需 FFmpeg",false);
                    crate::shots::track("play-take",button.interact_rect);
                    if button.clicked(){recent=Some(demo);}
                }
            }
            if let Some(file)=&self.media.last{
                ui.add_space(8.);
                if chip(ui,"回放最近一段",false).on_hover_text(file.display().to_string()).clicked(){recent=Some(file.clone());}
            }
        });
        if let Some(file) = recent
            && let Err(e) = self.open_take(&file)
        {
            self.media.problem = e.to_string();
        }
    }
    pub fn source_buttons(&mut self, ui: &mut Ui, b: Rect) {
        let x = b.left();
        let y = b.top();
        let w = b.width();
        let compact = w < 201.;
        let ww = if compact { 87. } else { 104. };
        if command(
            ui,
            rect(x, y, ww, 34.),
            "media",
            Some(Icon::Wave),
            "视频源",
            if self.media.external() {
                Tone::Selected
            } else {
                Tone::Quiet
            },
        )
        .on_hover_text("接入本地视频或 RTSP，查看通道状态和回放")
        .clicked()
        {
            self.open_media(usize::from(self.media.external()));
        }
        let taking = self.media.record.is_some();
        let button = rect(
            x + ww + 4.,
            y,
            if compact {
                32.
            } else if w >= 247. {
                92.
            } else {
                70.
            },
            34.,
        );
        if command(
            ui,
            button,
            "record-media",
            Some(if taking { Icon::Stop } else { Icon::Record }),
            if compact {
                ""
            } else if taking {
                "停止"
            } else {
                "录制"
            },
            if taking { Tone::Danger } else { Tone::Quiet },
        )
        .on_hover_text(if taking {
            "结束多路录制"
        } else {
            "多路录制与回放"
        })
        .clicked()
        {
            if taking {
                self.stop_recording();
            } else {
                self.open_media(2);
            }
        }
        if w >= 159. {
            let window = rect(button.right() + 3., y, 32., 34.);
            let on = self.media.wall_active();
            if action(ui, window, "pop-wall", Icon::Expand, "", on)
                .on_hover_text(if on {
                    "收回独立视频墙"
                } else {
                    "在独立窗口打开视频墙"
                })
                .clicked()
            {
                self.media.wall.store(!on, Ordering::Relaxed);
            }
        }
    }
    pub fn external_monitor(&mut self, ui: &mut Ui, r: Rect) {
        let x = r.left();
        let y = r.top();
        let w = r.width();
        let end = r.right();
        let p = ui.painter().clone();
        if self.focus.is_some() {
            if action(
                ui,
                rect(x, y, 110., 34.),
                "exit",
                Icon::Back,
                "返回总览",
                true,
            )
            .clicked()
            {
                self.focus = None;
            }
        } else if let Some(k) = segment(
            ui,
            rect(x, y, 208., 34.),
            "media-display",
            &["原图与融合", "视频墙"],
            usize::from(self.wall),
        ) {
            self.wall = k == 1;
        }
        if command(
            ui,
            rect(x + 222., y, 111., 34.),
            "snapshot",
            Some(Icon::Camera),
            if self.writer.is_some() {
                "保存中"
            } else {
                "同步抓帧"
            },
            Tone::Quiet,
        )
        .clicked()
        {
            self.request_snapshot();
        }
        self.source_buttons(ui, rect(x + 340., y, 247., 34.));
        if command(
            ui,
            rect(end - 117., y, 117., 34.),
            "disconnect",
            Some(Icon::Back),
            "返回仿真",
            Tone::Secondary,
        )
        .on_hover_text("关闭视频输入并恢复原仿真设置")
        .clicked()
        {
            self.finish_media();
            return;
        }
        let valid = self
            .state
            .plan()
            .units
            .iter()
            .enumerate()
            .filter(|(i, u)| u.enabled && self.view.receiving(*i))
            .count();
        let n = self.state.plan().units.len();
        let selected = self.media.audit().map_or(n, |a| a.active_count());
        let label = format!(
            "{}      {valid} / {selected} 路     {} × {}",
            self.media.label(),
            self.gpu.streams.w,
            self.gpu.streams.h
        );
        fit_text(
            &p,
            rect(x + 599., y, w - 728., 34.),
            label,
            FontId::proportional(13.),
            if valid > 0 { MINT } else { AMBER },
        );
        let ctrl = rect(x, r.bottom() - 57., w, 57.);
        let stage = rect(x, y + 46., w, ctrl.top() - y - 58.);
        self.external_transport(ui, ctrl);
        if let Some(f) = self.focus {
            self.big(ui, stage, f, true);
        } else if self.wall {
            self.wall_view(ui, stage);
        } else if n > 0 {
            let row_h = (stage.height() * 0.232).clamp(104., 176.);
            let strip = rect(x, stage.bottom() - row_h, w, row_h);
            let half = (w - 12.) * 0.5;
            let height = stage.height() - row_h - 10.;
            let k = self.leftcam.unwrap_or(0).min(n - 1);
            self.big(
                ui,
                rect(x, stage.top(), half, height),
                Focus::Camera(k),
                false,
            );
            if self.page != Page::Sim {
                return;
            }
            self.big(
                ui,
                rect(x + half + 12., stage.top(), half, height),
                Focus::Fuse,
                false,
            );
            self.film(ui, strip);
        }
    }
    fn external_transport(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        plate(&p, r, BAR);
        let x = r.left() + 12.;
        let y = r.center().y - 17.;
        let end = r.right() - 12.;
        let live = self.media.session.as_ref().is_some_and(|s| s.live);
        let playing = self.media.playing();
        if action(
            ui,
            rect(x, y, 36., 34.),
            "play-media",
            if playing { Icon::Pause } else { Icon::Play },
            "",
            true,
        )
        .on_hover_text("播放或暂停    空格")
        .clicked()
            && let Err(e) = self.media.toggle_play(self.state.plan())
        {
            self.warn(e.to_string());
        }
        if !live
            && action(
                ui,
                rect(x + 45., y, 34., 34.),
                "next-media",
                Icon::Next,
                "",
                false,
            )
            .on_hover_text("下一帧")
            .clicked()
        {
            self.media.pause();
            self.media.step = true;
            ui.ctx().request_repaint();
        }
        if !live
            && action(
                ui,
                rect(x + 85., y, 34., 34.),
                "reset-media",
                Icon::Reset,
                "",
                false,
            )
            .on_hover_text("从头播放")
            .clicked()
        {
            if let Err(e) = self.media.seek_time(self.state.plan(), 0.) {
                self.warn(e.to_string());
            }
            self.dirty = true;
        }
        let pos = self.media.position();
        let t = self.media.seek.unwrap_or(pos);
        if let Some(duration) = self.media.duration() {
            mono(
                &p,
                pos2(x + 135., y + 17.),
                Align2::LEFT_CENTER,
                format!("{}  /  {}", timed(t), timed(duration)),
                13.,
                TEXT,
            );
            let slider = rect(x + 339., y, end - x - 585., 34.);
            let response = ui
                .interact(
                    slider,
                    ui.make_persistent_id("media-seek"),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if (response.dragged() || response.clicked())
                && let Some(at) = response.interact_pointer_pos()
            {
                self.media.seek =
                    Some(((at.x - slider.left()) / slider.width()).clamp(0., 1.) * duration);
            }
            if (response.drag_stopped() || response.clicked())
                && let Some(t) = self.media.seek.take()
            {
                if let Err(e) = self.media.seek_time(self.state.plan(), t) {
                    self.warn(e.to_string());
                }
                self.dirty = true;
            }
            let value = (t / duration.max(0.001)).clamp(0., 1.);
            fill_bar(
                &p,
                rect(slider.left(), slider.center().y - 2., slider.width(), 4.),
                value,
                BLUE,
            );
            p.circle_filled(
                pos2(slider.left() + value * slider.width(), slider.center().y),
                5.,
                BLUE,
            );
        } else {
            let s = if live {
                if playing {
                    "实时接收"
                } else {
                    "画面冻结，恢复后跳至当前实况"
                }
            } else {
                "读取视频"
            };
            txt(
                &p,
                pos2(x + if live { 55. } else { 134. }, y + 17.),
                Align2::LEFT_CENTER,
                format!("{s}        {}", timed(pos)),
                14.,
                if playing { MINT } else { AMBER },
            );
        }
        let mut warning = false;
        let status = if let Some(r) = &self.media.record {
            format!("录制 {} 帧  ·  跳过 {}", r.frames, r.dropped)
        } else if let Some(a) = &self.media.archive {
            if let Some(err) = &a.error {
                warning = true;
                err.clone()
            } else {
                format!(
                    "第 {} / {} 帧    跳过 {}",
                    a.current + 1,
                    a.rows.len(),
                    a.dropped
                )
            }
        } else if let Some(s) = &self.media.session {
            let errors = (0..self.state.plan().units.len())
                .filter_map(|i| s.info(i))
                .filter(|v| v.error)
                .count();
            if errors > 0 {
                warning = true;
                format!("{errors} 路异常    查看通道状态")
            } else if s.finished {
                "播放结束    点击播放重看".to_owned()
            } else {
                let max = (0..self.state.plan().units.len())
                    .filter_map(|i| s.info(i)?.pts)
                    .map(|t| t.abs_diff(s.pts))
                    .max();
                max.map_or_else(
                    || format!("等待对齐    ±{} ms", s.audit.tolerance_ms()),
                    |v| format!("最大组内偏差    {:.1} ms", v as f32 / 1000.),
                )
            }
        } else {
            String::new()
        };
        let area = rect(end - 221., y, 213., 34.);
        fit_text(
            &p,
            area,
            &status,
            FontId::proportional(13.),
            if warning { AMBER } else { SUB },
        );
        if hit(ui, area, "inspect-streams")
            .on_hover_text(status)
            .clicked()
        {
            self.open_media(1);
        }
    }
    pub fn wall_window(&mut self, ctx: &Context) {
        let id = ViewportId::from_hash_of("uw-aux");
        if self.page != Page::Sim || self.profile.open || self.flow.frame_pair.is_some() {
            self.media.close_wall();
        }
        if !self.media.wall_active() {
            if self.media.wall_was_open {
                ctx.send_viewport_cmd_to(id, ViewportCommand::Close);
            }
            self.media.wall_was_open = false;
            return;
        }
        self.media.wall_was_open = true;
        let open = self.media.wall.clone();
        let inputs: Vec<_> = self
            .state
            .plan()
            .units
            .iter()
            .enumerate()
            .zip(&self.gpu.streams.ids)
            .map(|((i, u), &id)| {
                (
                    format!("{}   {}", u.id, u.label),
                    id,
                    u.enabled && self.view.receiving(i),
                    u.camera.width as f32 / u.camera.height.max(1) as f32,
                )
            })
            .collect();
        let label = self.media.label();
        let t = self.media.frame(self.sim.pose, self.sim.clock().t).1;
        let title = format!(
            "{}   ·   视频墙     /     UW Vision Studio",
            short(&self.state.project().name, 25)
        );
        ctx.show_viewport_deferred(
            id,
            ViewportBuilder::default()
                .with_title(title)
                .with_inner_size([1200., 764.])
                .with_min_inner_size([650., 430.]),
            move |ctx, _| {
                if ctx.input(|i| i.viewport().close_requested() || i.key_pressed(Key::Escape)) {
                    open.store(false, Ordering::Relaxed);
                    ctx.request_repaint_of(ViewportId::ROOT);
                    return;
                }
                CentralPanel::default()
                    .frame(Frame::new().inner_margin(12.).fill(BG))
                    .show(ctx, |ui| {
                        let mut r = ui.max_rect();
                        let n = inputs.len();
                        let p = ui.painter();
                        let received = inputs.iter().filter(|v| v.2).count();
                        strong(
                            p,
                            r.min + vec2(6., 14.),
                            Align2::LEFT_CENTER,
                            format!("视频墙      {label}     ·     {received} / {n} 路"),
                            15.,
                            TEXT,
                        );
                        mono(
                            p,
                            r.right_top() + vec2(-6., 14.),
                            Align2::RIGHT_CENTER,
                            timed(t),
                            14.,
                            MINT,
                        );
                        if n == 0 {
                            return;
                        }
                        r.min.y += 42.;
                        let cols = ((n as f32 * r.aspect_ratio() / 1.65).sqrt().ceil() as usize)
                            .clamp(1, n);
                        let w = (r.width() + 8.) / cols as f32;
                        let h = (r.height() + 8.) / n.div_ceil(cols) as f32;
                        for (i, (name, id, on, aspect)) in inputs.iter().enumerate() {
                            let area = rect(
                                r.left() + (i % cols) as f32 * w,
                                r.top() + (i / cols) as f32 * h,
                                w - 8.,
                                h - 8.,
                            );
                            p.rect_filled(area, 5, BAR);
                            let mut img = area;
                            img.min.y += 27.;
                            if *on {
                                pic(p, image_rect(img, *aspect), *id);
                            } else {
                                txt(p, img.center(), Align2::CENTER_CENTER, "无输入", 13., DIM);
                            }
                            fit_text(
                                p,
                                rect(area.left() + 9., area.top(), area.width() - 18., 27.),
                                name,
                                FontId::proportional(13.),
                                if *on { TEXT } else { AMBER },
                            );
                        }
                    });
            },
        );
        ctx.request_repaint_of(id);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_order_and_named_channels_are_checked_before_assignment() {
        let p = crate::samples::reference().unwrap();
        let mut slots: Vec<_> = p
            .plan()
            .units
            .iter()
            .map(|u| Binding {
                id: u.id.clone(),
                ..Default::default()
            })
            .collect();
        assert_eq!(
            map_files(
                &mut slots,
                p.plan(),
                &[PathBuf::from("M01.mp4"), PathBuf::from("C02.mp4")]
            )
            .unwrap(),
            2
        );
        assert!(slots[0].addr.is_empty());
        assert_eq!(slots[1].addr, "C02.mp4");
        let original = slots.clone();
        assert!(
            map_files(
                &mut slots,
                p.plan(),
                &[PathBuf::from("C01.mp4"), PathBuf::from("C01.mp4")]
            )
            .is_err()
        );
        assert!(original == slots);
        map_files(&mut slots, p.plan(), &[PathBuf::from("test.mkv")]).unwrap();
        assert_eq!(slots[0].addr, "test.mkv");
        slots[0].matte = Some("previous.png".into());
        slots[0].offset = 44;
        map_files(
            &mut slots,
            p.plan(),
            &["generic.mp4".into(), "M01.mp4".into(), "c01.mp4".into()],
        )
        .unwrap();
        assert_eq!(slots[0].addr, "c01.mp4");
        assert_eq!(slots[0].matte, None);
        assert_eq!(slots[0].offset, 0);
        assert_eq!(slots[1].addr, "generic.mp4");
        let old = slots.clone();
        assert!(map_files(&mut slots, p.plan(), &["C99.mov".into()]).is_err());
        assert!(slots == old);
        let mut disabled = p.plan().clone();
        disabled.units[0].enabled = false;
        assert!(map_files(&mut slots, &disabled, &["C01.mov".into()]).is_err());
        assert!(slots == old);
    }
}
