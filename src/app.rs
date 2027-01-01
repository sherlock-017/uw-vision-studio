use crate::{analysis_ui::Analysis, gpu::*, mesh::*, model::*, sim::*, store::*, theme::*};
use eframe::egui_wgpu::RenderState;
use egui::*;
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Sim,
    Layout,
    Analyze,
    Devices,
    Project,
    Setup,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Focus {
    Scene,
    Fuse,
    Camera(usize),
}
#[derive(Clone, PartialEq, Debug)]
pub enum EditType {
    Robot,
    Unit(usize),
    Light(usize),
}
pub struct History {
    pub(crate) saved: Workspace,
    pub(crate) undo: Vec<Workspace>,
    pub(crate) redo: Vec<Workspace>,
    since: Option<Instant>,
    dragging: bool,
}
pub struct Studio {
    pub word: Option<crate::word::Export>,
    pub vault: Option<crate::archive_ui::Vault>,
    pub media: crate::media_ui::Media,
    pub seams: Option<crate::quality::Review>,
    pub lighting: Option<crate::light_ui::Lighting>,
    pub precision: Option<crate::precision::Tools>,
    pub splits: [f32; 3],
    pub flow: crate::workflow::Workflow,
    pub profile: crate::profile::Profile,
    pub rs: RenderState,
    pub gpu: Gpu,
    pub state: Workspace,
    pub store: Store,
    pub hull: Arc<crate::mesh::Mesh>,
    pub sim: Simulation,
    pub view: View,
    pub ocean: Ocean,
    pub page: Page,
    pub wall: bool,
    pub focus: Option<Focus>,
    pub leftcam: Option<usize>,
    /// Fusion coordinate and contributions, valid until the next GPU frame.
    pub source_pin: Option<([f32; 2], Origin)>,
    pub offline_animation: bool,
    pub params: bool,
    pub track_popup: bool,
    pub help: bool,
    pub quality: usize,
    pub step: bool,
    pub dirty: bool,
    pub editor: EditType,
    pub fovs: usize,
    pub markers: bool,
    pub draft: crate::library::Draft,
    pub category: usize,
    pub analysis: Analysis,
    pub fps: f32,
    pub notice: Option<(String, Instant, bool)>,
    pub history: History,
    pub capture_dir: Option<std::path::PathBuf>,
    pub writer: Option<crate::video::Writer>,
    pub video_page: usize,
    pub picker: Option<crate::spatial::Bvh>,
    pub snap: Option<EditType>,
    pub snap_normal: bool,
    pub snap_fit: crate::solver::Fit,
    pub cone_distance: f32,
    last: Instant,
    next: Instant,
    sample: Instant,
    count: usize,
    pub board: String,
    pub previous_output: Option<Output>,
    pub ask: Option<crate::library::Confirm>,
}
impl Studio {
    pub fn new(
        ctx: &Context,
        rs: RenderState,
        dir: &Path,
        quality: Option<usize>,
    ) -> anyhow::Result<Self> {
        setup(ctx);
        let mut store = Store::open(dir)?;
        let quality = quality.or_else(|| store.preferred_quality()).unwrap_or(1);
        let mut msg = None;
        if dir == data_dir()
            && std::env::var_os("UW_VISION_HOME").is_none()
            && std::env::var_os("ARV_DATA_DIR").is_none()
            && let Some(prev) = directories::ProjectDirs::from("", "ARV", "ARV Studio")
        {
            match store.migrate_previous(&prev.data_local_dir().join("studio.sqlite3")) {
                Ok(true) => {
                    msg = Some((
                        "已从旧版复制工程和设备库，原数据保持不变".into(),
                        Instant::now(),
                        false,
                    ))
                }
                Ok(false) => {}
                Err(e) => {
                    msg = Some((
                        format!("旧版工程自动迁移未完成，可手动导入 .arv · {e}"),
                        Instant::now(),
                        true,
                    ))
                }
            }
        }
        let (state, notice) = store.load_safe()?;
        if let Some(note) = notice {
            msg = Some((note, Instant::now(), true));
        }
        let rob = &state.project().robot;
        let hull = Arc::new(read_hull(rob.bytes(&store.assets)?, Some(rob.scale()))?);
        let gpu = Gpu::new(
            rs.device.clone(),
            rs.queue.clone(),
            state.project(),
            &hull,
            quality,
        );
        let mut analysis = Analysis::default();
        analysis.load_options(&state);
        let history = History {
            saved: state.clone(),
            undo: vec![],
            redo: vec![],
            since: None,
            dragging: false,
        };
        let info = rs.adapter.get_info();
        let board = format!("{} · {:?}", info.name, info.backend);
        let t = Instant::now();
        let mut sim = Simulation::new();
        let cfg = state.project().base().scenario.settings;
        sim.match_altitude(cfg.altitude);
        let mut view = View {
            radius: cfg.radius,
            ..Default::default()
        };
        view.editor = Orbit::new(-56., 26., rob.scale().max_element() * 1.57);
        let editor = if state.plan().units.is_empty() {
            EditType::Robot
        } else {
            EditType::Unit(
                state
                    .plan()
                    .units
                    .iter()
                    .position(|u| u.enabled && !u.main)
                    .unwrap_or(0),
            )
        };
        Ok(Self {
            word: None,
            vault: None,
            media: Default::default(),
            seams: None,
            lighting: None,
            precision: None,
            splits: store.splits(),
            flow: Default::default(),
            profile: Default::default(),
            rs,
            gpu,
            state,
            store,
            hull,
            sim,
            view,
            ocean: Ocean::default(),
            page: Page::Project,
            wall: false,
            focus: None,
            leftcam: None,
            source_pin: None,
            offline_animation: false,
            params: false,
            track_popup: false,
            help: false,
            quality,
            step: false,
            dirty: true,
            editor,
            fovs: 0,
            markers: true,
            draft: Default::default(),
            category: 1,
            analysis,
            fps: 0.,
            notice: msg,
            history,
            capture_dir: None,
            writer: None,
            video_page: 0,
            picker: None,
            snap: None,
            snap_normal: true,
            snap_fit: crate::solver::Fit::Half,
            cone_distance: 0.8,
            last: t,
            next: t,
            sample: t,
            count: 0,
            board,
            previous_output: None,
            ask: None,
        })
    }
    pub fn apply_quality(&mut self, id: usize) {
        if self.media.record.is_some() || self.media.external() {
            self.warn("请先停止当前录制或外部输入");
            return;
        }
        if id >= QUALITY.len() {
            return;
        }
        self.quality = id;
        self.dirty = true;
        self.fps = 0.;
        self.count = 0;
        self.sample = Instant::now();
        if let Err(e) = self.store.save_quality(id) {
            self.warn(format!("已切换画质，无法保存本机偏好 · {e}"));
        }
    }
    pub fn note(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now(), false))
    }
    pub fn warn(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now(), true))
    }
    pub fn save_data(&mut self, notify: bool) {
        if notify && self.page == Page::Devices && self.model_pending() && !self.save_model() {
            return;
        }
        match self.store.save(&self.state) {
            Ok(_) => {
                self.history.saved = self.state.clone();
                self.history.since = None;
                if notify {
                    self.note("工程与设备库已保存到本机")
                }
            }
            Err(e) => {
                self.history.since = Some(Instant::now());
                self.warn(format!("保存失败 · {e}"))
            }
        }
    }
    pub fn switch(&mut self, p: Page) {
        if self.page == Page::Devices && p != self.page && self.model_pending() {
            self.device_action(crate::library::DeviceAction::Leave(p));
            return;
        }
        if p == Page::Devices && self.page != Page::Devices {
            self.flow.before_library = self.page;
        }
        if self.page != p {
            self.flow.expanded = false;
            if p != Page::Setup
                && p != Page::Devices
                && let Some(setup) = self.flow.setup.take()
            {
                self.view.editor = setup.original_orbit;
            }
        }
        if self.page == Page::Layout && p != Page::Layout {
            self.clear_trace();
        }
        if p != self.page && (p != Page::Sim || self.page != Page::Layout) {
            self.sim.control().playing = false;
        }
        if p != Page::Sim {
            self.finish_media();
            self.media.close_wall();
            self.flow.frame_pair = None;
            self.view.signal_loss = 0;
        }
        if self.page != p {
            self.flow.probe = None;
        }
        self.page = p;
        self.precision = None;
        self.seams = None;
        self.lighting = None;
        self.flow.review = None;
        self.analysis.comparison = None;
        self.analysis.diagnostic = None;
        self.snap = None;
        self.focus = None;
        self.params = false;
        self.track_popup = false;
        self.dirty = true;
        self.last = Instant::now();
    }
    pub fn changed_plan(&mut self) {
        self.finish_media();
        self.media.reset_bindings();
        self.view.blend = Default::default();
        self.precision = None;
        self.seams = None;
        self.lighting = None;
        self.flow.review = None;
        self.clear_trace();
        if self.view.signal_loss != 0 {
            self.flow.frame_pair = None;
            self.view.signal_loss = 0;
        }
        self.flow.probe = None;
        self.flow.editing = false;
        self.flow.table = false;
        self.flow.request_search = false;
        self.flow.request_review = false;
        self.analysis.reset_for(&self.state);
        self.snap_fit = self.state.plan().scenario.fit;
        self.source_pin = None;
        self.focus = None;
        self.leftcam = None;
        self.video_page = 0;
        self.snap = None;
        self.editor = if self.state.plan().units.is_empty() {
            EditType::Robot
        } else {
            let selected = self
                .state
                .plan()
                .units
                .iter()
                .position(|u| u.enabled && !u.main)
                .unwrap_or(0);
            EditType::Unit(selected)
        };
        self.dirty = true;
    }
    pub fn load_project(&mut self, path: &Path) -> anyhow::Result<()> {
        let p = self.store.import(path)?;
        self.add_project(p);
        self.align_analysis_scene();
        self.note("已导入工程副本");
        Ok(())
    }
    pub(crate) fn add_project(&mut self, mut p: Project) {
        let title = p.name.clone();
        let mut i = 1;
        while self.state.projects.iter().any(|t| t.name == p.name) {
            p.name = if i == 1 {
                format!("{title} · 导入")
            } else {
                format!("{title} · 导入 {i}")
            };
            i += 1;
        }
        self.state.active = self.state.projects.len();
        self.state.projects.push(p);
        self.changed_plan();
    }
    pub(crate) fn history(&mut self, redo: bool) {
        if self.page == Page::Devices && self.model_pending() {
            self.warn("请先保存或撤回型号草稿，再撤销工作区修改");
            return;
        }
        let h = &mut self.history;
        let (from, to) = if redo {
            (&mut h.redo, &mut h.undo)
        } else {
            (&mut h.undo, &mut h.redo)
        };
        if let Some(next) = from.pop() {
            let preserve = self.state.active == next.active
                && self.state.project().current == next.project().current
                && self.state.project().name == next.project().name;
            let edit = preserve && self.flow.editing && next.project().selection().is_none();
            let selected = self.editor.clone();
            let camera = self.leftcam;
            let precision = if edit && next.project().robot == self.state.project().robot {
                self.precision.take()
            } else {
                None
            };
            to.push(std::mem::replace(&mut self.state, next));
            self.draft = Default::default();
            self.changed_plan();
            self.precision = precision;
            if preserve {
                self.editor = selected;
                self.leftcam = camera;
                self.flow.editing = edit;
            } else {
                self.align_analysis_scene();
            }
        }
    }
    pub fn request_snapshot(&mut self) {
        if self.writer.is_some() {
            self.note("正在写入上一帧");
            return;
        }
        self.capture_dir = rfd::FileDialog::new()
            .set_title("选择同步帧的保存目录")
            .pick_folder();
        self.dirty = true;
        self.last = Instant::now();
    }
    fn writer_status(&mut self, ctx: &Context) {
        if let Some(writer) = &self.writer {
            if writer.is_finished() {
                match self.writer.take().unwrap().join() {
                    Ok(Ok(path)) => self.note(format!("同步帧与工程已保存至 {}", path.display())),
                    Ok(Err(e)) => self.warn(format!("写入图像失败 · {e}")),
                    Err(_) => self.warn("图像后台任务意外终止"),
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
    }
    fn tick(&mut self, ctx: &Context, dt: f32) {
        if self.media.external() || self.flow.frame_pair.is_some() {
            self.sim.control().playing = false;
            return;
        }
        if self.page != Page::Sim
            && !(self.page == Page::Layout && self.flow.preview_strip && !self.flow.expanded)
        {
            return;
        }
        let manual = !self.media.open
            && self.seams.is_none()
            && self.page == Page::Sim
            && !ctx.wants_keyboard_input()
            && !self.help
            && !self.params
            && self.ask.is_none()
            && !self.track_popup
            && !ctx.input(|i| i.modifiers.command || i.modifiers.alt)
            && !egui::Popup::is_any_open(ctx);
        let (axis, turn, toggle) = ctx.input(|i| {
            let pair = |a, b| (i.key_down(a) as i32 - i.key_down(b) as i32) as f32;
            (
                bevy_math::Vec3::new(
                    pair(Key::W, Key::S),
                    pair(Key::A, Key::D),
                    pair(Key::R, Key::F),
                ),
                bevy_math::Vec3::new(
                    pair(Key::Q, Key::E),
                    pair(Key::ArrowDown, Key::ArrowUp),
                    pair(Key::ArrowRight, Key::ArrowLeft),
                ),
                i.key_pressed(Key::Space),
            )
        });
        let mut c = self.sim.control();
        c.axis = if manual { axis } else { Default::default() };
        c.turn = if manual { turn } else { Default::default() };
        if manual
            && c.mode == Mode::Pilot
            && (axis.length_squared() > 0. || turn.length_squared() > 0.)
            && !toggle
        {
            c.playing = true;
        }
        if toggle && manual {
            c.playing = !c.playing;
            self.dirty = true;
        }
        let restart =
            toggle && manual && c.playing && c.mode == Mode::Replay && c.replay >= c.trace.len();
        if restart {
            self.sim.reset(Mode::Replay)
        }
        let ran = self.sim.clock().playing;
        self.sim.step(dt, self.step);
        self.step = false;
        if ran && !self.sim.clock().playing {
            self.dirty = true
        }
    }
    fn update_render(&mut self, ctx: &Context, now: Instant) {
        let draft = if self.page == Page::Setup {
            self.flow.setup.as_ref().map(|w| w.preview(&self.state))
        } else if self.page == Page::Devices
            && let crate::library::Form::Robot(r) = &self.draft.form
        {
            let mut plan = self.state.plan().clone();
            plan.units.clear();
            plan.lamps.clear();
            Some(Project::single(r.name.clone(), r.clone(), plan))
        } else {
            None
        };
        let proj = draft.as_ref().unwrap_or_else(|| self.state.project());
        let p = proj.plan();
        let n = p.units.len();
        if draft.is_none() && self.leftcam.is_some_and(|k| k >= n) {
            self.leftcam = None;
        }
        if let Some(Focus::Camera(k)) = self.focus
            && k >= n
        {
            self.focus = None
        }
        if draft.is_none()
            && (matches!(self.editor,EditType::Unit(i) if i>=n)
                || matches!(self.editor,EditType::Light(i) if i>=p.lamps.len()))
        {
            self.editor = EditType::Robot;
        }
        if proj.robot != self.gpu.last_robot {
            let rob = &proj.robot;
            match rob
                .bytes(&self.store.assets)
                .and_then(|b| read_hull(b, Some(rob.scale())))
            {
                Ok(mesh) => {
                    self.picker = None;
                    self.snap = None;
                    self.gpu.set_hull(rob, &mesh);
                    self.hull = Arc::new(mesh);
                    if self.page != Page::Setup && self.page != Page::Devices {
                        self.view.editor = Orbit::new(-56., 26., rob.scale().max_element() * 1.57);
                    }
                    self.dirty = true;
                }
                Err(e) => {
                    self.warn(e.to_string());
                    return;
                }
            }
        }
        let output = match self.page {
            Page::Sim => {
                if self.wall
                    && self.focus.is_none()
                    && self.capture_dir.is_none()
                    && self.media.record.is_none()
                {
                    Output::Streams
                } else {
                    Output::Monitor
                }
            }
            Page::Layout
                if self.precision.is_none()
                    && self.flow.preview_strip
                    && !self.flow.expanded
                    && !p.units.is_empty() =>
            {
                Output::Design
            }
            Page::Layout | Page::Analyze | Page::Setup | Page::Project | Page::Devices => {
                Output::Layout
            }
        };
        self.view.selected = match self.editor {
            EditType::Unit(k) if matches!(self.page, Page::Layout | Page::Sim) => Some(k),
            _ => None,
        };
        self.view.mark = self.page == Page::Layout;
        let reference = self
            .flow
            .frame_pair
            .as_ref()
            .filter(|_| self.page == Page::Sim);
        let needed = reference.map_or(n, |x| n.max(x.plan.units.len()));
        let resize = self.gpu.setup(&self.rs, self.quality, needed);
        let play = (self.page == Page::Sim || output == Output::Design) && self.sim.clock().playing;
        let mut view = self.view.clone();
        if matches!(self.page, Page::Project | Page::Devices) {
            view.editor = Orbit::new(-65., 23., proj.robot.scale().max_element() * 1.56);
        }
        if self.dirty || resize || Some(output) != self.previous_output || play && now >= self.next
        {
            self.source_pin = None;
            if let Some(pair) = reference {
                let ref_project =
                    Project::single(String::new(), proj.robot.clone(), pair.plan.clone());
                let reference_view = View {
                    signal_loss: 0,
                    ..view.clone()
                };
                self.gpu.render(Inputs {
                    project: &ref_project,
                    craft: self.sim.pose,
                    time: self.sim.clock().t,
                    ocean: self.ocean,
                    view: &reference_view,
                    output: Output::Reference,
                });
            }
            let (craft, time) = self.media.frame(self.sim.pose, self.sim.clock().t);
            let input = Inputs {
                project: proj,
                craft,
                time,
                ocean: self.ocean,
                view: &view,
                output,
            };
            if let Err(e) = self.media.render(&mut self.gpu, input) {
                self.finish_media();
                self.warn(format!("视频输入失败 · {e}"));
                return;
            }
            let rec_error = if output == Output::Monitor {
                self.media.write(&self.gpu, input).err()
            } else {
                None
            };
            self.previous_output = Some(output);
            self.dirty = false;
            if output == Output::Monitor
                && let Some(parent) = self.capture_dir.take()
            {
                let frame = input;
                match crate::video::snapshot_timed(
                    &parent,
                    &self.store,
                    &self.gpu,
                    frame,
                    Some(&self.media),
                ) {
                    Ok(handle) => {
                        self.writer = Some(handle);
                        ctx.request_repaint();
                    }
                    Err(e) => self.warn(format!("无法采集 · {e}")),
                }
            }
            if let Some(e) = rec_error {
                let _ = self.media.stop_record();
                self.warn(format!("录制停止 · {e}"));
            }
            let frame = Duration::from_secs_f32(1. / QUALITY[self.quality].3 as f32);
            self.next = if play && now >= self.next && now - self.next < frame {
                self.next + frame
            } else {
                now + frame
            };
            self.count += 1;
            let seconds = now.duration_since(self.sample).as_secs_f32();
            if seconds >= 1. {
                self.fps = self.count as f32 / seconds;
                self.sample = now;
                self.count = 0;
            }
        }
        if play {
            ctx.request_repaint_after(
                self.next
                    .saturating_duration_since(Instant::now())
                    .saturating_sub(Duration::from_millis(7)),
            );
        }
    }
    pub fn show(&mut self, ctx: &Context) {
        let now = Instant::now();
        let dt = if self.offline_animation {
            1. / 24.
        } else {
            (now - self.last).as_secs_f32()
        };
        self.last = now;
        if self.profile.open {
            self.writer_status(ctx);
            self.profile_screen(ctx, now);
            self.sample = now;
            self.count = 0;
            return;
        }
        if self.vault.is_none() && !self.media.open && ctx.input(|i| i.key_pressed(Key::F1)) {
            self.help = !self.help
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.ask.is_some() {
                self.ask = None
            } else if self.help {
                self.help = false
            } else if self.vault.is_some()
                || self.media.open
                || self.seams.is_some()
                || self.lighting.is_some()
                || self.flow.review.is_some()
                || self.analysis.comparison.is_some()
                || self.analysis.diagnostic.is_some()
            {
                // The top egui modal consumes Escape without dismissing the layout underneath.
            } else if self.track_popup {
                self.track_popup = false
            } else if self.params {
                self.params = false
            } else if self.flow.frame_pair.is_some() && !egui::Popup::is_any_open(ctx) {
                self.flow.frame_pair = None;
                self.dirty = true;
            } else if self.precision.is_some()
                && !ctx.wants_keyboard_input()
                && !egui::Popup::is_any_open(ctx)
            {
                self.precision = None;
                self.dirty = true;
            } else if self.snap.is_some() {
                self.snap = None
            } else if self.page == Page::Layout
                && self.flow.trace.is_some()
                && !egui::Popup::is_any_open(ctx)
                && !ctx.wants_keyboard_input()
            {
                self.clear_trace();
            } else if self.page == Page::Layout && self.flow.expanded {
                self.flow.expanded = false;
            } else if self.page == Page::Layout
                && self.flow.editing
                && !ctx.wants_keyboard_input()
                && !egui::Popup::is_any_open(ctx)
            {
                self.flow.editing = false;
                self.flow.request_review = true;
            } else if self.page == Page::Setup
                && !ctx.wants_keyboard_input()
                && !egui::Popup::is_any_open(ctx)
            {
                self.leave_wizard()
            } else if self.focus.is_none() && self.source_pin.is_some() {
                self.source_pin = None;
                self.leftcam = None;
            } else {
                self.focus = None
            }
        }
        let save_requested = self.vault.is_none()
            && self.page != Page::Setup
            && self.ask.is_none()
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
        if self.ask.is_none()
            && self.page != Page::Setup
            && self.flow.rename.is_none()
            && self.vault.is_none()
            && !self.media.open
            && self.seams.is_none()
            && self.lighting.is_none()
            && self.flow.review.is_none()
            && self.analysis.comparison.is_none()
            && self.analysis.diagnostic.is_none()
            && !ctx.wants_keyboard_input()
        {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
                self.history(false)
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Y)) {
                self.history(true)
            }
        }
        let can_command = self.flow.setup.is_none()
            && self.page != Page::Setup
            && self.ask.is_none()
            && self.flow.rename.is_none()
            && self.vault.is_none()
            && !self.media.open
            && self.seams.is_none()
            && self.lighting.is_none()
            && self.flow.review.is_none()
            && self.analysis.comparison.is_none()
            && self.analysis.diagnostic.is_none()
            && !self.help
            && !self.params
            && !self.track_popup
            && !ctx.wants_keyboard_input()
            && !egui::Popup::is_any_open(ctx);
        if can_command {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::N)) {
                self.device_action(crate::library::DeviceAction::NewProject);
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
                self.device_action(crate::library::DeviceAction::Open(None));
            } else if matches!(self.page, Page::Layout | Page::Sim | Page::Analyze) {
                for (key, page) in [
                    (Key::Num1, Page::Layout),
                    (Key::Num2, Page::Sim),
                    (Key::Num3, Page::Analyze),
                ] {
                    if self.page != page
                        && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, key))
                    {
                        self.review_view(page);
                    }
                }
                if self.page == Page::Layout && self.snap.is_none() {
                    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F)) {
                        self.focus_device();
                    }
                    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::B)) {
                        use crate::workflow::Layer;
                        self.change_layer(if self.flow.layer == Layer::Blind {
                            Layer::Model
                        } else {
                            Layer::Blind
                        });
                    }
                }
            }
        }
        self.writer_status(ctx);
        if self.page == Page::Sim
            && !self.help
            && self.ask.is_none()
            && self.flow.frame_pair.is_none()
            && self.vault.is_none()
            && !self.media.open
            && self.seams.is_none()
            && ctx.input(|i| i.key_pressed(Key::F8))
        {
            self.request_snapshot();
        }
        let old = self.state.clone();
        let old_page = self.page;
        let before = self.history.redo.len();
        if save_requested {
            self.save_data(true);
        }
        if self.ask.is_none()
            && self.flow.setup.is_none()
            && self.page != Page::Setup
            && self.flow.rename.is_none()
            && self.vault.is_none()
            && !self.media.open
            && self.seams.is_none()
            && self.lighting.is_none()
            && self.flow.review.is_none()
            && self.analysis.comparison.is_none()
            && let Some(path) =
                ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()))
            && path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("arv") || e.eq_ignore_ascii_case("uwv"))
        {
            self.device_action(crate::library::DeviceAction::Open(Some(path)));
        }
        self.tick(ctx, dt);
        CentralPanel::default()
            .frame(Frame::NONE.fill(BG))
            .show(ctx, |ui| {
                let full = ui.max_rect();
                let w = full.width();
                let h = full.height();
                self.header(ui, rect(0., 0., w, 56.));
                let start = if matches!(self.page, Page::Layout | Page::Analyze | Page::Sim) {
                    self.viewbar(ui, rect(0., 56., w, 50.));
                    106.
                } else {
                    56.
                };
                let m = if w < 1200. { 10. } else { 16. };
                let gap = if h < 760. { 9. } else { 14. };
                let r = rect(m, start + gap, w - 2. * m, h - start - gap * 2.);
                // Consume completed jobs first. Labels and raw feeds must reference
                // the exact plan used to draw this frame, including on acceptance.
                let changed_hull = self.gpu.last_robot != self.state.project().robot;
                self.analysis_tick(ctx);
                self.track_edits();
                let aspect = if let Some(tools) = &self.precision {
                    tools.aspect(r)
                } else if self.page == Page::Layout {
                    crate::editor::canvas(self.panes(r)[1])
                        .aspect_ratio()
                        .clamp(0.2, 8.)
                } else {
                    1.5
                };
                if aspect != self.gpu.cad_aspect {
                    self.gpu.cad_aspect = aspect;
                    self.dirty = true;
                }
                self.media_tick(ctx);
                self.update_render(ctx, now);
                if changed_hull && self.gpu.last_robot == self.state.project().robot {
                    ctx.request_repaint();
                }
                let mut body = child(ui, r, ("stage", self.page as u8));
                let ui = &mut body;
                match self.page {
                    Page::Sim => self.monitor(ui, r),
                    Page::Layout => self.layout(ui, r),
                    Page::Analyze => self.analyze(ui, r),
                    Page::Devices => self.library(ui, r),
                    Page::Project => self.projects(ui, r),
                    Page::Setup => self.setup_ui(ui, r),
                }
            });
        self.risk_dialog(ctx);
        self.lighting_dialog(ctx);
        self.seam_dialog(ctx);
        self.media_dialog(ctx);
        self.history_dialog(ctx);
        self.word_status(ctx);
        self.wall_window(ctx);
        self.analysis_dialogs(ctx);
        self.dialogs(ctx);
        self.rename_dialog(ctx);
        if self.help {
            self.help_dialog(ctx);
        }
        if let Some((t, start, err)) = &self.notice
            && start.elapsed().as_secs_f32() < if *err { 8. } else { 3. }
        {
            Area::new(Id::new("notice"))
                .anchor(Align2::CENTER_BOTTOM, [0., -80.])
                .order(Order::Tooltip)
                .show(ctx, |ui| {
                    Frame::NONE
                        .fill(BAR)
                        .stroke(Stroke::new(1_f32, EDGE))
                        .corner_radius(8)
                        .inner_margin(13)
                        .show(ui, |ui| {
                            tag(ui, t, if *err { RED } else { MINT });
                        });
                });
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        let down = ctx.input(|i| i.pointer.primary_down());
        if old != self.state {
            self.state.project_mut().drop_stale();
            if old.project().robot == self.state.project().robot && old.plan() != self.state.plan()
            {
                self.flow.last_edit = Some(now);
            }
            // Browsing a proposal or receiving a report is not an edit.
            let mut selection_only = old.active == self.state.active
                && old.projects.len() == self.state.projects.len()
                && old.library == self.state.library;
            if selection_only {
                selection_only = old
                    .projects
                    .iter()
                    .zip(&self.state.projects)
                    .all(|(a, b)| a.name == b.name && a.robot == b.robot && a.plans == b.plans);
            }
            if !selection_only && before == self.history.redo.len() {
                if !self.history.dragging {
                    self.history.undo.push(old);
                    if self.history.undo.len() > 48 {
                        self.history.undo.remove(0);
                    }
                }
                self.history.redo.clear();
                self.history.dragging = down;
            }
            self.dirty = true;
        }
        if !down {
            self.history.dragging = false
        }
        if self.state != self.history.saved {
            if self.history.since.get_or_insert(now).elapsed() > Duration::from_secs(2) && !down {
                self.save_data(false)
            } else {
                ctx.request_repaint_after(Duration::from_millis(300))
            }
        } else {
            self.history.since = None
        }
        if old_page != self.page
            || self.dirty
            || self.flow.request_search
            || self.flow.request_review
        {
            ctx.request_repaint()
        }
    }
}
impl eframe::App for Studio {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested())
            && self.page == Page::Devices
            && self.model_pending()
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.help = false;
            self.device_action(crate::library::DeviceAction::Close);
        }
        fit_client(ctx);
        self.show(ctx)
    }
    fn on_exit(&mut self) {
        if let Some(report) = self.word.take() {
            report.cancel();
        }
        self.finish_media();
        if let Some(worker) = self.writer.take() {
            let _ = worker.join();
        }
        if self.state != self.history.saved {
            self.save_data(false)
        }
    }
}
pub fn short(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n).collect::<String>())
    } else {
        s.to_string()
    }
}
pub(crate) fn plan_label(p: &Project, i: usize) -> String {
    let plan = &p.plans[i];
    let count = p
        .viewed_row(i)
        .map_or_else(|| plan.count(), |r| r.plan.count());
    let label = plan
        .name
        .strip_suffix(&format!(" {count} 台"))
        .unwrap_or(&plan.name);
    format!(
        "{}   {}   ·   {} 台环视",
        match (i, plan.name.as_str()) {
            (0, "水平环视") => "A".to_owned(),
            (1, "全方向观测") => "B".to_owned(),
            _ => format!("{:02}", i + 1),
        },
        short(label, 11),
        count
    )
}
