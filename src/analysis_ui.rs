use crate::{analysis::*, app::*, model::*, solver::*, spatial::*, theme::*};
use bevy_math::Vec3;
use egui::*;
use std::{
    sync::{Arc, atomic::Ordering, mpsc},
    time::Duration,
};

#[derive(Clone, PartialEq)]
struct Run {
    robot: Robot,
    plan: Plan,
    settings: Settings,
    search: Option<Constraints>,
}
enum Update {
    Status(String),
    Failed(String),
    Done(Box<Report>, Option<Proposals>),
}
struct Pending {
    rx: mpsc::Receiver<Update>,
    cancel: Flag,
    job: Run,
}
struct Results {
    job: Run,
    report: Box<Report>,
    options: Option<Proposals>,
}
pub struct Analysis {
    pub settings: Settings,
    pub comparison: Option<crate::compare::Comparison>,
    pub show_compare: Option<Option<usize>>,
    pub mode: Surface,
    pub filter: usize,
    pub single: Option<usize>,
    pub cap: usize,
    pub tolerance: f64,
    pub(crate) goal: usize,
    pub model: usize,
    pub fit: Fit,
    pub searching: bool,
    pub progress: String,
    last: Option<Results>,
    recent: Vec<Results>,
    pending: Option<Pending>,
    last_try: Option<Run>,
    image: Option<(Surface, usize, TextureHandle)>,
    pub pixel: Option<(usize, usize)>,
    pub diagnostic: Option<Vec3>,
    pub pinned: Option<Vec3>,
    request_slice: bool,
    cut_draft: Option<f32>,
    through: bool,
}
impl Default for Analysis {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            comparison: None,
            show_compare: None,
            mode: Surface::Wall,
            filter: 0,
            single: None,
            cap: 16,
            tolerance: 5.,
            goal: 0,
            model: 0,
            fit: Fit::Half,
            searching: false,
            progress: String::new(),
            last: None,
            recent: Vec::new(),
            pending: None,
            last_try: None,
            image: None,
            pixel: None,
            diagnostic: None,
            pinned: None,
            request_slice: false,
            cut_draft: None,
            through: false,
        }
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
pub(crate) fn per(v: f64) -> String {
    if v > 0. && v < 0.00005 {
        "<0.01%".into()
    } else if v < 1. && v > 0.99995 {
        ">99.99%".into()
    } else {
        format!("{:.2}%", v * 100.)
    }
}
pub(crate) fn color(n: u8, filter: usize) -> Color32 {
    if n == 6 {
        return rgb(0x253747);
    }
    if n == 4 {
        return rgb(0x495969);
    }
    if n == 5 {
        return rgb(0x1b2634);
    }
    let v = n & 7;
    let lit = n & 8 > 0;
    match filter {
        1 => {
            if lit {
                rgb(0xffce79)
            } else {
                rgb(0x304152)
            }
        }
        2 => match (v > 0, lit) {
            (true, true) => rgb(0x28bead),
            (true, false) => rgb(0xda9f45),
            (false, true) => rgb(0xb3758d),
            _ => rgb(0x563543),
        },
        _ => [rgb(0xde6256), rgb(0xeab658), rgb(0x39b69a), rgb(0x4384c4)][v as usize],
    }
}
pub(crate) fn map_index(surface: Surface) -> usize {
    match surface {
        Surface::Wall => 0,
        Surface::Sphere => 1,
        Surface::Floor => 2,
        Surface::Horizontal => 3,
        Surface::Longitudinal => 4,
        _ => 0,
    }
}
pub(crate) fn coverage_label(s: &Score) -> String {
    match (s.samples, s.counts[0]) {
        (0, _) => "—".into(),
        (_, 0) => "100%".into(),
        _ if s.coverage() >= 0.99995 => ">99.99%".into(),
        _ => per(s.coverage()),
    }
}
pub(crate) fn chart_caption(t: Surface, s: &Settings) -> String {
    match t {
        Surface::Wall => format!(
            "半径 {:.2} m 的柱面沿机尾展开    ·    纵向为相对高度",
            s.radius
        ),
        Surface::Sphere => format!(
            "半径 {:.2} m 的球面沿机尾展开    ·    纵向为仰俯角",
            s.radius
        ),
        Surface::Floor => format!("俯视海底  6 × 3 m    ·    机体中心离底 {:.2} m", s.altitude),
        Surface::Horizontal => format!(
            "俯视机体    ·    Z = {:.0} mm    ·    灰色为机体或设备",
            s.cut_z
        ),
        Surface::Longitudinal => format!(
            "从右舷看机体    ·    Y = {:.0} mm    ·    灰色为机体或设备",
            s.cut_y
        ),
        _ => String::new(),
    }
}
// The horizontal seam appears at both sides of an unwrapped map. Position
// labels come from the sampling function so the ruler follows custom hulls.
fn axes(p: &Painter, dst: Rect, t: Surface, s: &Settings, size: Vec3) {
    let end = t.point(1., 0., s, size);
    let vertical = match t {
        Surface::Sphere => ["上 90°".into(), "水平".into(), "下 90°".into()],
        Surface::Wall | Surface::Longitudinal => [
            format!("+{:.2} m", end.z),
            "0 m".into(),
            format!("−{:.2} m", end.z),
        ],
        _ => [
            format!("左 {:.2} m", end.y),
            "0 m".into(),
            format!("右 {:.2} m", end.y),
        ],
    };
    for (i, tick) in vertical.iter().enumerate() {
        let y = dst.top() + i as f32 * dst.height() * 0.5;
        txt(
            p,
            pos2(dst.left() - 8., y),
            Align2::RIGHT_CENTER,
            tick,
            11.5,
            SUB,
        );
        p.hline(dst.left() - 5. ..=dst.left(), y, Stroke::new(1_f32, DIM));
    }
    let labels = if matches!(t, Surface::Wall | Surface::Sphere) {
        ["后 180°", "左 90°", "前 0°", "右 90°", "后 180°"].map(String::from)
    } else {
        [
            format!("尾 −{:.2} m", end.x),
            String::new(),
            "中心".into(),
            String::new(),
            format!("首 +{:.2} m", end.x),
        ]
    };
    for (i, tick) in labels.iter().enumerate() {
        let align = match i {
            0 => Align2::LEFT_CENTER,
            4 => Align2::RIGHT_CENTER,
            _ => Align2::CENTER_CENTER,
        };
        txt(
            p,
            pos2(dst.left() + dst.width() * i as f32 / 4., dst.bottom() + 15.),
            align,
            tick,
            12.,
            SUB,
        );
    }
}
impl Analysis {
    pub fn load_options(&mut self, st: &Workspace) {
        let cfg = &st.project().base().scenario;
        self.settings = cfg.settings;
        self.cap = cfg.cap;
        self.fit = cfg.fit;
        self.tolerance = cfg.tolerance;
        self.goal = cfg.goal;
        self.model = st
            .library
            .cameras
            .iter()
            .position(|c| c.name == cfg.camera)
            .unwrap_or(0);
        self.mode = match self.settings.task {
            Surface::All => Surface::Sphere,
            Surface::Near => Surface::Near,
            t => t,
        };
        self.comparison = None;
        self.show_compare = None;
        self.diagnostic = None;
        self.cut_draft = None;
        self.pixel = None;
        self.pinned = None;
        self.single = None;
    }
    // Keep two recently inspected grids. Reuse the same hull BVH and compare
    // every sensor, lamp, mounting constraint and sampling parameter before reuse.
    fn shelve(&mut self) {
        if let Some(mut result) = self.last.take()
            && result.report.near.samples <= 200000
        {
            result.options = None;
            result.job.search = None;
            self.recent
                .retain(|r| r.job.robot == result.job.robot && r.job != result.job);
            if self.recent.len() >= 2 {
                self.recent.remove(0);
            }
            self.recent.push(result);
        }
    }
    fn recall(&mut self, job: &Run) -> bool {
        let Some(i) = self.recent.iter().position(|r| &r.job == job) else {
            return false;
        };
        let chosen = self.recent.remove(i);
        self.shelve();
        self.last = Some(chosen);
        self.last_try = Some(job.clone());
        self.image = None;
        self.progress.clear();
        self.single = self.single.filter(|&i| i < job.plan.count());
        true
    }
    pub fn reset_for(&mut self, st: &Workspace) {
        self.pending = None;
        self.shelve();
        self.recent.retain(|r| r.job.robot == st.project().robot);
        self.last_try = None;
        self.image = None;
        self.progress.clear();
        self.searching = false;
        self.load_options(st);
    }
    pub fn set_surface(&mut self, mode: Surface) {
        self.mode = if mode == Surface::All {
            Surface::Sphere
        } else {
            mode
        };
        self.pixel = None;
        self.pinned = None;
        self.cut_draft = None;
    }
    pub fn cancel(&mut self) {
        self.pending = None;
        self.searching = false;
        self.progress = "已取消计算".into();
    }
    pub fn report(&self, st: &Workspace) -> Option<&Report> {
        let job = self.prepare(st, false);
        if self.valid(&job) {
            self.last.as_ref().map(|r| r.report.as_ref())
        } else {
            None
        }
    }
    fn options(&self, st: &Workspace) -> Scenario {
        let mut settings = self.settings;
        settings.zoom = 1.;
        settings.lamp_on = true;
        Scenario {
            illumination: st.project().base().scenario.illumination.clone(),
            rules: st.project().base().scenario.rules.clone(),
            settings,
            mounts: st.project().base().scenario.mounts,
            cap: self.cap,
            fit: self.fit,
            tolerance: self.tolerance,
            goal: self.goal,
            camera: st.project().base().scenario.camera.clone(),
            lens: st.project().base().scenario.lens.clone(),
        }
    }
    fn prepare(&self, st: &Workspace, search: bool) -> Run {
        let p = st.project();
        let mut settings = self.settings;
        let mut plan = p.plan().clone();
        // A candidate copied to an editable layout changes its name only.
        plan.name.clear();
        let mounts = p.base().scenario.mounts;
        plan.scenario = Scenario {
            rules: p.base().scenario.rules.clone(),
            mounts,
            fit: self.fit,
            ..Default::default()
        };
        let model = p
            .base()
            .scenario
            .lens
            .clone()
            .or_else(|| st.library.cameras.get(self.model).cloned())
            .unwrap_or_else(Camera::wide);
        if plan.units.iter().all(|u| !u.camera.zoom || u.main) && !model.zoom {
            settings.zoom = 1.
        }
        Run {
            robot: p.robot.clone(),
            plan,
            settings,
            search: search.then_some(Constraints {
                cap: self.cap,
                model,
                fit: self.fit,
                target: settings.task,
            }),
        }
    }
    pub(crate) fn start(&mut self, st: &Workspace, hull: Arc<crate::mesh::Mesh>, search: bool) {
        let job = self.prepare(st, search);
        let intent = self.options(st);
        let shared = self
            .last
            .iter()
            .chain(self.recent.iter())
            .find(|r| r.job.robot == job.robot)
            .map(|r| r.report.rig.hull.clone());
        self.last_try = Some(self.prepare(st, false));
        let (tx, rx) = mpsc::channel();
        let flag = Flag::default();
        self.pending = Some(Pending {
            rx,
            cancel: flag.clone(),
            job: job.clone(),
        });
        self.searching = search;
        self.progress = "构建机体加速结构".into();
        std::thread::spawn(move || {
            let post = |s| {
                let _ = tx.send(Update::Status(s));
            };
            let compute = || -> anyhow::Result<_> {
                let b = shared.unwrap_or_else(|| Arc::new(Bvh::new(&hull)));
                let report = assess(
                    b.clone(),
                    &job.plan,
                    &job.settings,
                    job.robot.scale(),
                    &flag,
                    &post,
                )?;
                cancelled(&flag)?;
                let options = match &job.search {
                    Some(c) => {
                        let mut seed = job.plan.clone();
                        seed.scenario = intent;
                        match solve(b, &job.robot, &seed, &job.settings, c, &flag, &post) {
                            Ok(proposals) => Some(proposals),
                            Err(e) => {
                                cancelled(&flag)?;
                                Some(Proposals {
                                    rows: vec![],
                                    candidates: 0,
                                    tested: 0,
                                    min: 0,
                                    message: e.to_string(),
                                })
                            }
                        }
                    }
                    None => None,
                };
                Ok(Update::Done(Box::new(report), options))
            };
            let _ = tx.send(compute().unwrap_or_else(|e| Update::Failed(e.to_string())));
        });
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub(crate) fn receive(&mut self, ctx: &Context) {
        if self.pending.is_none() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(65));
        while let Some(state) = self.pending.as_ref() {
            match state.rx.try_recv() {
                Ok(Update::Status(s)) => self.progress = s,
                Ok(Update::Done(report, options)) => {
                    let job = state.job.clone();
                    self.shelve();
                    self.single = self.single.filter(|&k| k < report.rig.eyes.len());
                    self.last = Some(Results {
                        job,
                        report,
                        options,
                    });
                    self.image = None;
                    self.cut_draft = None;
                    self.progress.clear();
                    self.pending = None;
                    break;
                }
                Ok(Update::Failed(s)) => {
                    self.progress = s;
                    self.pending = None;
                    break;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.progress = "计算任务意外中止".into();
                    self.pending = None;
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
    }
    fn valid(&self, job: &Run) -> bool {
        self.last.as_ref().is_some_and(|res| {
            res.job.settings == job.settings
                && res.job.robot == job.robot
                && res.job.plan == job.plan
        })
    }
    fn map_panel(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        gpu: &crate::gpu::Gpu,
        orbit: &mut crate::sim::Orbit,
        dirty: &mut bool,
    ) {
        let mut panel = panel(ui, r, "map");
        let ui = &mut panel;
        let top = ui.max_rect();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            for t in [
                Surface::Wall,
                Surface::Sphere,
                Surface::Floor,
                Surface::Horizontal,
                Surface::Longitudinal,
                Surface::Near,
            ] {
                let tab = chip(
                    ui,
                    if t == Surface::Near {
                        "三维盲区"
                    } else {
                        t.name()
                    },
                    self.mode == t,
                );
                crate::shots::track(("analysis-view", t.name()), tab.interact_rect);
                if tab.clicked() {
                    self.mode = t;
                    self.pixel = None;
                    self.pinned = None;
                    self.cut_draft = None
                }
            }
        });
        let tab_height = ui.cursor().top();
        if self.mode == Surface::Near {
            self.cloud(ui, top, tab_height, gpu, orbit, dirty);
            return;
        }
        let report = &self.last.as_ref().unwrap().report;
        let surface = self.mode;
        let m = &report.maps[map_index(surface)];
        let sc = &m.score;
        let metrics = [
            ("可见", coverage_label(sc), MINT),
            ("双路及以上", per(sc.multi()), TEXT),
            (
                "光束可达",
                per(sc.lit_weight / sc.total_weight.max(1e-12)),
                AMBER,
            ),
            (
                "可见且光达",
                per(sc.both_weight / sc.total_weight.max(1e-12)),
                TEXT,
            ),
        ];
        let p = ui.painter().clone();
        for (i, (label, val, c)) in metrics.into_iter().enumerate() {
            let x = top.left() + top.width() * i as f32 / 4.;
            txt(
                &p,
                pos2(x, tab_height + 12.),
                Align2::LEFT_CENTER,
                label,
                12.,
                SUB,
            );
            mono(
                &p,
                pos2(x, tab_height + 37.),
                Align2::LEFT_CENTER,
                if sc.samples == 0 { "—".into() } else { val },
                20.,
                c,
            );
        }
        let y = tab_height + 57.;
        let mut tabs = child(ui, rect(top.left(), y, top.width(), 36.), "filter");
        let mut recut = false;
        tabs.horizontal(|ui| {
            for (i, t) in ["相机覆盖", "灯光覆盖", "联合"].iter().enumerate() {
                if chip(ui, *t, self.filter == i).clicked() {
                    self.filter = i
                }
            }
            if self.filter == 0 {
                let rig = &report.rig;
                let name = self
                    .single
                    .and_then(|i| rig.eyes.get(i))
                    .map_or("全部环视".to_owned(), |(_, k)| {
                        format!("单看  {}", rig.bodies[*k].0)
                    });
                ComboBox::from_id_salt("eye-mask")
                    .truncate()
                    .width(132.)
                    .selected_text(name)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.single, None, "全部环视");
                        for (i, (_, k)) in rig.eyes.iter().enumerate() {
                            let id = &rig.bodies[*k].0;
                            let label = self
                                .last
                                .as_ref()
                                .and_then(|d| d.job.plan.units.iter().find(|u| u.id == *id))
                                .map_or("", |u| u.label.as_str());
                            ui.selectable_value(
                                &mut self.single,
                                Some(i),
                                format!("{id}    {label}"),
                            );
                        }
                    });
            }
            if surface.cut() {
                let z = self
                    .cut_draft
                    .get_or_insert(if surface == Surface::Horizontal {
                        self.settings.cut_z
                    } else {
                        self.settings.cut_y
                    });
                let label = if surface == Surface::Horizontal {
                    "Z"
                } else {
                    "Y"
                };
                let resp = ui
                    .add(
                        DragValue::new(z)
                            .prefix(format!("{label} "))
                            .suffix(" mm")
                            .range(-50000.0..=50000.)
                            .speed(5.),
                    )
                    .on_hover_text("拖动后松开或输入数值后按回车，仅更新当前剖面");
                recut = resp.drag_stopped()
                    || resp.lost_focus()
                    || resp.changed() && !resp.dragged() && !resp.has_focus();
            }
        });
        let eye = self
            .single
            .filter(|&k| self.filter == 0 && k < m.eyes.len());
        if let Some(k) = eye {
            let a = &m.eyes[k];
            let id = &report.rig.bodies[report.rig.eyes[k].1].0;
            let mark = format!(
                "{id}   可见 {}   独占 {}",
                per(a.visible_weight / sc.total_weight.max(1e-12)),
                per(a.exclusive_weight / sc.total_weight.max(1e-12))
            );
            if top.width() > 852. {
                txt(
                    &p,
                    pos2(top.right() - 4., y + 16.),
                    Align2::RIGHT_CENTER,
                    mark,
                    13.,
                    BLUE,
                );
            }
        }
        let cache = eye.map_or(self.filter, |i| i + 3);
        if self
            .image
            .as_ref()
            .is_none_or(|(t, k, _)| *t != surface || *k != cache)
        {
            let px: Vec<_> = m
                .pixels
                .iter()
                .zip(&m.visibility)
                .map(|(&n, &mask)| {
                    if let Some(k) = eye
                        && mask != 0
                        && mask & (1_u32 << k) == 0
                    {
                        rgb(0x253747)
                    } else {
                        color(n, self.filter)
                    }
                })
                .collect();
            self.image = Some((
                surface,
                cache,
                ui.ctx().load_texture(
                    "coverage",
                    ColorImage::new([m.w, m.h], px),
                    TextureOptions::NEAREST,
                ),
            ))
        }
        let area = rect(
            top.left(),
            y + 42.,
            top.width(),
            (top.bottom() - y - 182.).max(85.),
        );
        let size = self.last.as_ref().unwrap().job.robot.scale();
        let ext = 2. * self.settings.outer;
        let aspect = match surface {
            Surface::Horizontal => (size.x + ext.max(1.8)) / (size.y + ext.max(1.5)),
            Surface::Longitudinal => (size.x + ext.max(1.8)) / (size.z + ext.max(1.8)),
            _ => 2.,
        };
        let inner = Rect::from_min_max(area.min + vec2(59., 34.), area.max - vec2(11., 28.));
        let dst = image_rect(inner, aspect);
        p.rect_filled(area, 6, BG);
        txt(
            &p,
            area.min + vec2(12., 16.),
            Align2::LEFT_CENTER,
            chart_caption(surface, &self.settings),
            12.,
            SUB,
        );
        pic(&p, dst, self.image.as_ref().unwrap().2.id());
        for i in 1..4 {
            p.vline(
                dst.left() + dst.width() * i as f32 / 4.,
                dst.y_range(),
                Stroke::new(1_f32, Color32::from_white_alpha(44)),
            );
        }
        p.hline(
            dst.x_range(),
            dst.center().y,
            Stroke::new(1_f32, Color32::from_white_alpha(55)),
        );
        let resp = ui
            .interact(dst, ui.make_persistent_id("point"), Sense::click())
            .on_hover_cursor(CursorIcon::Crosshair);
        let xy = resp.hover_pos().map(|q| {
            let uv = (q - dst.min) / dst.size();
            ((uv.x * m.w as f32) as usize, (uv.y * m.h as f32) as usize)
        });
        if resp.clicked() {
            self.pixel = xy;
            self.pinned = None;
        }
        if resp.secondary_clicked() {
            self.pixel = None;
            self.pinned = None;
        }
        axes(&p, dst, surface, &self.settings, size);
        if sc.samples == 0 {
            txt(
                &p,
                dst.center(),
                Align2::CENTER_CENTER,
                "当前剖面没有可评价的水体采样点",
                14.,
                AMBER,
            );
        }
        let legends = match self.filter {
            0 if eye.is_some() => vec![
                (0, "全局盲区"),
                (1, "本机独占"),
                (2, "与另一路重叠"),
                (3, "三路以上重叠"),
                (6, "仅其他相机"),
            ],
            0 => vec![(0, "盲区"), (1, "单路"), (2, "双路"), (3, "三路以上")],
            1 => vec![(8, "光束可达"), (0, "未照到")],
            _ => vec![(9, "可见且光达"), (1, "仅可见"), (8, "仅光达"), (0, "均无")],
        };
        let y = area.bottom() + 41.;
        for (i, (id, t)) in legends.iter().enumerate() {
            let at = pos2(
                area.left() + i as f32 * area.width() / legends.len() as f32,
                y,
            );
            p.rect_filled(
                Rect::from_center_size(at + vec2(6., 0.), vec2(11., 11.)),
                2,
                color(*id, self.filter),
            );
            txt(&p, at + vec2(18., 0.), Align2::LEFT_CENTER, t, 12., SUB);
        }
        let subbox = rect(top.left(), y + 19., top.width(), 77.);
        p.rect_filled(subbox, 6, BAR);
        let exact = self
            .pinned
            .filter(|_| surface == Surface::Horizontal && xy.is_none());
        if let Some((i, j)) = xy.or(self.pixel).or(exact.map(|_| (0, 0))) {
            let i = i.min(m.w - 1);
            let j = j.min(m.h - 1);
            let u = i as f32 / (m.w - 1) as f32;
            let v = j as f32 / (m.h - 1) as f32;
            let size = self.last.as_ref().unwrap().job.robot.scale();
            let q = exact.unwrap_or_else(|| surface.point(u, v, &self.settings, size));
            let uv = if exact.is_some() {
                vec2(
                    0.5 + q.x / (size.x + (2. * self.settings.outer).max(1.8)),
                    0.5 - q.y / (size.y + (2. * self.settings.outer).max(1.5)),
                )
            } else {
                vec2(u, v)
            };
            let at = dst.min + dst.size() * uv;
            if resp.double_clicked() {
                self.diagnostic = Some(q);
            }
            p.circle_stroke(at, 6., Stroke::new(2_f32, BG));
            p.circle_stroke(at, 8., Stroke::new(1_f32, TEXT));
            let mut seen = vec![];
            let mut blocked = vec![];
            for (cam, k) in &report.rig.eyes {
                if cam.project(q).is_some() {
                    if let Some(by) = report.rig.blocker(cam.pos, q, *k) {
                        blocked.push(format!("{} 被 {} 遮挡", report.rig.bodies[*k].0, by))
                    } else {
                        seen.push(report.rig.bodies[*k].0.as_str())
                    }
                }
            }
            let msg = match if exact.is_some() {
                0
            } else {
                m.pixels[j * m.w + i]
            } {
                4 => "机体或设备内部".into(),
                5 => "海床以下".into(),
                _ => format!(
                    "{} 路可见    {}    {}",
                    seen.len(),
                    seen.join("  "),
                    blocked.first().map_or(
                        if seen.is_empty() {
                            "不在有效视场内"
                        } else {
                            ""
                        },
                        String::as_str
                    )
                ),
            };
            txt(
                &p,
                subbox.min + vec2(12., 21.),
                Align2::LEFT_CENTER,
                format!(
                    "X {:.0}     Y {:.0}     Z {:.0} mm",
                    q.x * 1000.,
                    q.y * 1000.,
                    q.z * 1000.
                ),
                14.,
                TEXT,
            );
            txt(
                &p,
                subbox.min + vec2(12., 52.),
                Align2::LEFT_CENTER,
                short(&msg, ((top.width() - 128.) / 13.) as usize),
                13.,
                MINT,
            );
            if ui
                .put(
                    rect(subbox.right() - 111., subbox.center().y - 16., 99., 32.),
                    Button::new("逐路诊断"),
                )
                .clicked()
            {
                self.diagnostic = Some(q);
            }
        } else {
            txt(
                &p,
                subbox.min + vec2(12., 21.),
                Align2::LEFT_CENTER,
                if let Some(i) = eye {
                    format!(
                        "本机可见 {} 个点    ·    独占 {} 个点    ·    全局盲点 {}",
                        m.eyes[i].visible, m.eyes[i].exclusive, sc.counts[0]
                    )
                } else {
                    format!("{} 个采样点    ·    {} 个盲点", sc.samples, sc.counts[0])
                },
                14.,
                TEXT,
            );
            txt(
                &p,
                subbox.min + vec2(12., 52.),
                Align2::LEFT_CENTER,
                if eye.is_some() {
                    "独占点仅被这台环视相机看到，上方指标统计整个布局"
                } else {
                    "悬停查看，单击固定，双击诊断"
                },
                13.,
                SUB,
            );
            if ui
                .put(
                    rect(subbox.right() - 111., subbox.center().y - 16., 99., 32.),
                    Button::new("逐路诊断"),
                )
                .clicked()
            {
                self.diagnostic = Some(Vec3::new(-0.8, -0.8, -0.06));
            }
        }
        if recut && let Some(v) = self.cut_draft.take() {
            self.recut(surface, v, None);
        }
    }
}

impl Analysis {
    pub(crate) fn recut(&mut self, surface: Surface, value: f32, point: Option<Vec3>) {
        let Some(ctx) = &mut self.last else { return };
        let mut next = ctx.job.settings;
        if surface == Surface::Horizontal {
            next.cut_z = value;
        } else {
            next.cut_y = value;
        }
        if let Ok(m) = map(
            &ctx.report.rig,
            &next,
            ctx.job.robot.scale(),
            surface,
            &Flag::default(),
        ) {
            self.mode = surface;
            ctx.report.maps[map_index(surface)] = m;
            self.settings = next;
            ctx.job.settings = next;
            self.image = None;
            self.pixel = None;
            self.cut_draft = None;
            self.pinned = point;
        }
    }
    fn cloud(
        &mut self,
        ui: &mut Ui,
        top: Rect,
        y: f32,
        gpu: &crate::gpu::Gpu,
        orbit: &mut crate::sim::Orbit,
        dirty: &mut bool,
    ) {
        let ctx = self.last.as_ref().unwrap();
        let report = &ctx.report;
        let pts = &report.blind_points;
        let mut controls = child(ui, rect(top.left(), y, top.width(), 36.), "near angles");
        controls.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for (name, az, el) in [
                ("斜视", -56., 27.),
                ("俯视", -90., 89.9),
                ("侧视", -90., 0.),
                ("底视", -90., -89.9),
            ] {
                if chip(ui, name, false).clicked() {
                    let extent = ctx.job.robot.scale().max_element() + self.settings.outer * 2.;
                    *orbit = crate::sim::Orbit::new(az, el, extent * 1.45);
                    *dirty = true;
                }
            }
            ui.checkbox(&mut self.through, "穿透机身");
        });
        let frame = rect(top.left(), y + 47., top.width(), top.bottom() - y - 172.);
        let dst = image_rect(frame, gpu.cad.aspect());
        let p = ui.painter().clone();
        p.rect_filled(frame, 6, BG);
        pic(&p, dst, gpu.cad.ids[0]);
        let (resp, moved) = crate::monitor::orbit(ui, frame, orbit, "near orbit");
        *dirty |= moved;
        let pointer = resp.hover_pos();
        let eye = gpu.last_editor;
        let step = pts.len().div_ceil(6500).max(1);
        let mut closest = None;
        let mut distance = 110.;
        let clip = p.with_clip_rect(dst);
        let radius = (dst.width() * 0.0025).clamp(1.2, 3.);
        let mut mesh = egui::Mesh::default();
        for &q in pts.iter().step_by(step) {
            let Some(at) = crate::editor::projected(eye, dst, q) else {
                continue;
            };
            if !self.through && report.rig.blocker(eye.pos, q, usize::MAX).is_some() {
                continue;
            }
            let col = Color32::from_rgba_unmultiplied(255, 93, 74, 165);
            mesh.add_colored_rect(
                Rect::from_center_size(at, vec2(radius * 2., radius * 2.)),
                col,
            );
            if let Some(mouse) = pointer {
                let d = mouse.distance_sq(at);
                if d < distance {
                    distance = d;
                    closest = Some(q);
                }
            }
        }
        if !mesh.vertices.is_empty() {
            clip.add(Shape::mesh(mesh));
        }
        if resp.clicked() {
            self.pinned = closest;
        }
        if resp.secondary_clicked() {
            self.pinned = None;
        }
        let sel = closest.or(self.pinned);
        if let Some(q) = sel
            && let Some(at) = crate::editor::projected(eye, dst, q)
        {
            clip.circle_stroke(at, 6., Stroke::new(3_f32, BG));
            clip.circle_stroke(at, 7.5, Stroke::new(2_f32, TEXT));
        }
        let caption = format!(
            "距壳 0–{:.0} cm     {} 个盲点     {}",
            self.settings.outer * 100.,
            pts.len(),
            if step > 1 {
                "抽样显示"
            } else {
                "全部采样"
            }
        );
        txt(
            &p,
            frame.min + vec2(11., 16.),
            Align2::LEFT_CENTER,
            caption,
            13.,
            TEXT,
        );
        let footer = rect(top.left(), frame.bottom() + 12., top.width(), 104.);
        let mut info = child(ui, footer, "near details");
        let mut open = None;
        info.horizontal_wrapped(|ui| {
            tag(ui, "红点", RED);
            sub(ui, "环视不可见的体素中心。拖动旋转，单击选点。");
        });
        if let Some(q) = sel {
            info.horizontal_wrapped(|ui| {
                tag(
                    ui,
                    format!(
                        "X {:.0}   Y {:.0}   Z {:.0} mm",
                        q.x * 1000.,
                        q.y * 1000.,
                        q.z * 1000.
                    ),
                    TEXT,
                );
                if ui.button("查看该点剖面").clicked() {
                    open = Some(q);
                }
                if ui.button("逐路诊断").clicked() {
                    self.diagnostic = Some(q);
                }
            });
            let blockers = report
                .rig
                .eyes
                .iter()
                .filter_map(|(cam, k)| {
                    cam.project(q)?;
                    let by = report.rig.blocker(cam.pos, q, *k)?;
                    Some(format!("{} 被 {} 遮挡", report.rig.bodies[*k].0, by))
                })
                .collect::<Vec<_>>();
            sub(
                &mut info,
                if blockers.is_empty() {
                    "位于所有已启用环视镜头的视场外".into()
                } else {
                    blockers.join("，")
                },
            );
        } else if pts.is_empty() {
            tag(&mut info, "当前近场的有效采样点全部可见", MINT);
        } else {
            sub(&mut info, "未勾选穿透时，隐藏被机身和设备挡住的背侧盲点。");
        }
        if let Some(q) = open {
            self.recut(Surface::Horizontal, q.z * 1000., Some(q));
        }
    }
}

impl Analysis {
    fn diagnose(&mut self, ctx: &Context) -> Option<(usize, Vec3, bool)> {
        let data = self.last.as_ref()?;
        let mut navigate = None;
        let rig = &data.report.rig;
        let mut q = self.diagnostic.unwrap();
        let mut close = false;
        let mut show_slice = false;
        let modal = Modal::new(Id::new("point inspector")).show(ctx, |ui| {
            ui.set_width(802.);
            ui.spacing_mut().item_spacing.y=7.;
            ui.horizontal(|ui| {
                title(ui, "空间点逐路诊断");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button("关闭").clicked();
                });
            });
            sub(ui, "以机体中心为原点。X 向前，Y 向左，Z 向上。位置单位 mm。");
            ui.horizontal(|ui| {
                let mut mm = q * 1000.;
                for (k, name) in ["X ", "Y ", "Z "].into_iter().enumerate() {
                    ui.add_sized(
                        [104., 30.],
                        DragValue::new(&mut mm[k]).prefix(name).range(-150000.0..=150000.).speed(2.).max_decimals(1),
                    );
                }
                q = mm * 0.001;
                if ui.button("右后样点").clicked() {
                    q = Vec3::new(-0.8, -0.8, -0.06);
                }
                if ui.button("左前样点").clicked() {
                    q = Vec3::new(0.8, 0.8, -0.06);
                }
                if ui.button("投到海床").clicked() {
                    q.z = -data.job.settings.altitude;
                }
            });
            line(ui);
            let inside = rig.hull.inside(q) || rig.occupied(q);
            ui.horizontal_wrapped(|ui| {
                if inside {
                    tag(ui, "点在机体或设备内部", RED);
                }
                let n = rig.count(q, MAX_CAM);
                tag(ui, format!("{n} 路环视可见"), if n > 0 { MINT } else { RED });
                tag(
                    ui,
                    if data.job.settings.lamp_on && rig.lit(q) {
                        "在补光束内"
                    } else {
                        "无直射补光"
                    },
                    AMBER,
                );
                if q.z < -data.job.settings.altitude {
                    sub(ui, "低于设定海床，仅检查理论光线。");
                }
                let size = data.job.robot.scale();
                let bound = 2. * data.job.settings.outer;
                let fits = q.x.abs() <= (size.x + bound.max(1.8)) * 0.5 && q.y.abs() <= (size.y + bound.max(1.5)) * 0.5 && q.z.abs() <= 50.;
                let to_slice=ui.add_enabled(fits, Button::new("在水平剖面中查看"));
                crate::shots::track("view-section",to_slice.interact_rect);
                if to_slice.clicked() {
                    show_slice = true;
                }
            });
            line(ui);
            ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 298.).clamp(172., 602.).min(35.*data.job.plan.units.len() as f32+33.))
                .auto_shrink([false,false])
                .show(ui, |ui| {
                    let cols=[0.,0.09,0.23,0.355,0.535,0.78];
                    let header=pad_row(ui,27.);
                    for (i,label) in ["编号","安装位置","距光心","通视判断","原图坐标  px","核对"].into_iter().enumerate(){
                        txt(ui.painter(),pos2(header.left()+8.+header.width()*cols[i],header.center().y),Align2::LEFT_CENTER,label,12.5,DIM);
                    }
                    ui.spacing_mut().item_spacing.y=1.;
                    for (k,cam) in data.job.plan.units.iter().enumerate(){
                                let id = rig.bodies.iter().position(|(id, _)| *id == cam.id).unwrap_or(usize::MAX);
                                let o = cam.optic(self.settings.zoom);
                                let rel = q - o.pos;
                                let uv = o.project(q);
                                let (status, col) = if cam.main {
                                    ("主视独立观测".into(), AMBER)
                                } else if !cam.enabled {
                                    ("输入关闭".into(), DIM)
                                } else if rel.dot(o.forward) <= 0. {
                                    ("镜头后方".into(), SUB)
                                } else if uv.is_none() {
                                    ("超出视场".into(), SUB)
                                } else if let Some(obstacle) = rig.blocker(o.pos, q, id) {
                                    (format!("被 {obstacle} 遮挡"), RED)
                                } else {
                                    ("可见".into(), MINT)
                                };
                        let row=pad_row(ui,34.);
                        let p=ui.painter();
                        if k%2==0{p.rect_filled(row,4,PANEL);}
                        let pos=|i:usize|pos2(row.left()+8.+row.width()*cols[i],row.center().y);
                        mono(p,pos(0),Align2::LEFT_CENTER,short(&cam.id,6),13.,col);
                        fit_text(p,rect(pos(1).x,row.top(),row.width()*0.13,35.),&cam.label,FontId::proportional(13.),TEXT);
                        mono(p,pos(2),Align2::LEFT_CENTER,format!("{:.3} m",rel.length()),13.,SUB);
                        fit_text(p,rect(pos(3).x,row.top(),row.width()*0.17,35.),&status,FontId::proportional(13.),col);
                        let coords=if let Some([s,t])=uv.filter(|_|status=="可见"){
                            format!("{:.1}, {:.1}",s*cam.camera.width as f32,t*cam.camera.height as f32)
                        }else{"—".to_owned()};
                        mono(p,pos(4),Align2::LEFT_CENTER,coords,13.,TEXT);
                        for (j,(ico,name)) in [(Icon::Target,"机位"),(Icon::Drive,"原图")].into_iter().enumerate(){
                            if j==1&&!cam.enabled{continue;}
                            let b=rect(pos(5).x-7.+j as f32*78.,row.top()+3.,73.,29.);
                            if command(ui,b,("point-open",k,j),Some(ico),name,Tone::Quiet).clicked(){
                                navigate=Some((k,q,j==1));close=true;
                            }
                        }
                    }
                });
            line(ui);
            sub(ui,"只统计启用的环视镜头。像素值按各镜头的标称分辨率计算，打开原图可核对机体坐标系中的理论投影。");
        });
        if show_slice {
            self.request_slice = true;
            self.recut(Surface::Horizontal, q.z * 1000., Some(q));
        }
        self.diagnostic = if close || show_slice || modal.should_close() {
            None
        } else {
            Some(q)
        };
        navigate
    }
}

impl Studio {
    /// One worker for the whole project workspace. Results are matched to
    /// the exact geometry and conditions before any candidate can be shown.
    pub fn analysis_tick(&mut self, ctx: &Context) {
        if !matches!(self.page, Page::Layout | Page::Analyze | Page::Sim) {
            return;
        }
        if self.gpu.last_robot != self.state.project().robot {
            return;
        }
        self.analysis.settings.zoom = self.ocean.zoom;
        self.analysis.settings.lamp_on = self.ocean.lights > 0.;
        if self.flow.request_search || self.flow.request_review {
            let search = self.flow.request_search;
            self.flow.request_search = false;
            self.flow.request_review = false;
            self.analysis.start(&self.state, self.hull.clone(), search);
        }
        let a = &mut self.analysis;
        let now = a.prepare(&self.state, false);
        if let Some(pending) = &a.pending
            && (pending.job.robot != now.robot
                || pending.job.plan != now.plan
                || pending.job.settings != now.settings)
        {
            a.pending = None;
            a.last_try = None;
            a.progress.clear();
            a.searching = false;
        }
        a.receive(ctx);
        if let Some(output) = a.last.as_mut().and_then(|d| d.options.take())
            && let Some(done) = &a.last
            && done.job.plan == now.plan
            && done.job.robot == now.robot
            && done.job.settings == now.settings
            && self.state.project().selection().is_none()
        {
            let Some(source) = done.job.search.clone() else {
                return;
            };
            let mut cfg = a.options(&self.state);
            cfg.lens = Some(source.model.clone());
            cfg.camera = source.model.name.clone();
            let proj = self.state.project_mut();
            cfg.settings.cut_z = proj.base().scenario.settings.cut_z;
            cfg.settings.cut_y = proj.base().scenario.settings.cut_y;
            proj.plan_mut().scenario = cfg.clone();
            let study = Study::from_result(&proj.robot, proj.base(), &done.report, output);
            let which = study.recommended(&cfg);
            proj.studies.insert(proj.current, Arc::new(study));
            a.searching = false;
            if which.is_some() {
                self.preview_candidate(which);
                self.flow.last_edit = None;
                ctx.request_repaint();
                return;
            }
            self.dirty = true;
        }
        let a = &mut self.analysis;
        if !a.busy() && !a.valid(&now) && a.recall(&now) {
            ctx.request_repaint();
            return;
        }
        if !a.busy()
            && a.last_try.as_ref() != Some(&now)
            && !a.valid(&now)
            && (self.page != Page::Sim
                || self.view.signal_loss != 0
                || self.flow.frame_pair.is_some())
        {
            if ctx.input(|i| i.pointer.primary_down())
                || self
                    .flow
                    .last_edit
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(150))
            {
                ctx.request_repaint_after(Duration::from_millis(65));
            } else {
                a.start(&self.state, self.hull.clone(), false);
                ctx.request_repaint();
            }
        }
        if a.busy() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
    }

    pub fn analysis_dialogs(&mut self, ctx: &Context) {
        if !matches!(self.page, Page::Layout | Page::Analyze | Page::Sim) {
            return;
        }
        let a = &mut self.analysis;
        let proj = self.state.project();
        if !a.valid(&a.prepare(&self.state, false)) {
            a.comparison = None;
            a.diagnostic = None;
            return;
        }
        if let Some(request) = a.show_compare.take() {
            let surface = if self.page == Page::Layout || self.flow.table {
                Surface::Near
            } else {
                a.mode
            };
            a.comparison = Some(crate::compare::Comparison::new(
                proj, request, surface, a.filter,
            ));
        }
        if let Some(cmp) = &mut a.comparison
            && let Some(res) = &a.last
            && let Some(action) = cmp.show(ctx, proj, a.settings, &res.report)
        {
            let cmp = a.comparison.take().unwrap();
            self.follow_comparison(cmp, action);
            ctx.request_repaint();
            return;
        }
        if a.diagnostic.is_some()
            && let Some((i, q, feed)) = a.diagnose(ctx)
        {
            if feed {
                self.expand_stream(Some(i));
                self.sim.control().playing = false;
                self.flow.probe = Some((i, q));
            } else {
                self.trace_device(EditType::Unit(i), q);
            }
            return;
        }
        if std::mem::take(&mut self.analysis.request_slice) {
            self.flow.table = false;
            self.review_view(Page::Analyze);
        }
    }

    pub fn export_sheets(&mut self) {
        let Some(rep) = self.analysis.report(&self.state) else {
            return;
        };
        let project = self.state.project();
        let name = format!(
            "UW-{}-{}台环视.html",
            crate::workflow::task_name(self.analysis.settings.task),
            project.plan().count()
        );
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("HTML", &["html"])
            .set_file_name(name)
            .save_file()
        {
            let result =
                crate::report::write(&path, &mut self.gpu, project, rep, self.analysis.settings);
            self.dirty = true;
            match result {
                Ok(()) => self.note("已导出独立图文报告，可在浏览器中打开和打印"),
                Err(e) => self.warn(format!("导出失败 · {e:#}")),
            }
        }
    }
    pub fn export_assessment(&mut self) {
        let Some(rep) = self.analysis.report(&self.state) else {
            return;
        };
        let project = self.state.project();
        let value = serde_json::json!({
           "robot":project.robot,"plan":project.plan(),"settings":self.analysis.settings,
           "near":rep.near,"constraints":project.base().scenario,"checks":rep.issues,
           "surfaces":rep.maps.iter().map(|m|(&m.surface,&m.score)).collect::<Vec<_>>(),
           "study":project.study(),"preview":project.selection(),
           "lamp_contributions":project.plan().lamps.iter().zip(&rep.near_lamps).map(|(l,info)|serde_json::json!({"id":l.id,"near":info})).collect::<Vec<_>>(),
           "camera_contributions":rep.rig.eyes.iter().enumerate().map(|(i,(_,b))|serde_json::json!({
               "id":rep.rig.bodies[*b].0,"near":rep.near_eyes[i],
               "surfaces":rep.maps.iter().map(|m|(&m.surface,&m.eyes[i])).collect::<Vec<_>>()
           })).collect::<Vec<_>>()
        });
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .set_file_name("UW-Assessment.json")
            .save_file()
        {
            match std::fs::write(path, serde_json::to_vec_pretty(&value).unwrap()) {
                Ok(()) => self.note("已导出当前布局的评估记录"),
                Err(e) => self.warn(e.to_string()),
            }
        }
    }

    pub fn analyze(&mut self, ui: &mut Ui, r: Rect) {
        let rw = (r.width() * 0.25).clamp(270., 360.);
        let main = rect(r.left(), r.top(), r.width() - rw - 12., r.height());
        let sidebar = rect(r.right() - rw, r.top(), rw, r.height());
        if self.flow.table {
            self.installation_table(ui, main);
        } else if self
            .analysis
            .valid(&self.analysis.prepare(&self.state, false))
        {
            let previous = self.analysis.single;
            self.analysis
                .map_panel(ui, main, &self.gpu, &mut self.view.editor, &mut self.dirty);
            if previous != self.analysis.single
                && let Some(k) = self.analysis.single
                && let Some(report) = self.analysis.report(&self.state)
                && let Some((_, body)) = report.rig.eyes.get(k)
                && let Some(pos) = self
                    .state
                    .plan()
                    .units
                    .iter()
                    .position(|u| u.id == report.rig.bodies[*body].0)
            {
                self.show_unit(pos);
            }
        } else {
            plate(ui.painter(), main, PANEL);
            let msg = if self.analysis.progress.is_empty() {
                "正在计算当前机位的覆盖情况"
            } else {
                &self.analysis.progress
            };
            txt(
                ui.painter(),
                main.center() - vec2(0., 21.),
                Align2::CENTER_CENTER,
                msg,
                15.,
                SUB,
            );
            let b = Rect::from_center_size(main.center() + vec2(0., 30.), vec2(120., 34.));
            if self.analysis.busy() {
                if command(
                    ui,
                    b,
                    "stop-map",
                    Some(Icon::Stop),
                    "停止计算",
                    Tone::Secondary,
                )
                .clicked()
                {
                    self.analysis.cancel();
                }
            } else if command(
                ui,
                b,
                "retry-map",
                Some(Icon::Reset),
                "重新评估",
                Tone::Secondary,
            )
            .clicked()
            {
                self.flow.request_review = true;
            }
        }
        self.summary_panel(ui, sidebar, true);
    }
}
