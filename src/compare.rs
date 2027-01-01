//! Quantitative and visual comparison. Read both rigs on a common grid without
//! changing either plan. Open the same pose in simulation or inspect a point.
use crate::{
    analysis::*,
    analysis_ui::{chart_caption, color, per},
    app::{EditType, Page, Studio, short},
    delta::*,
    model::*,
    theme::*,
};
use bevy_math::Vec3;
use egui::*;
use std::{
    sync::{atomic::Ordering, mpsc},
    time::Duration,
};

#[derive(Clone, Copy, Debug)]
enum Target {
    Original,
    Row(usize),
    Saved(usize),
}
struct Choice {
    title: String,
    plan: Plan,
    target: Target,
}
pub(crate) enum Action {
    Close,
    Video,
    View,
    Adopt,
    Diagnose(Vec3),
    Locate {
        side: usize,
        device: EditType,
        raw: bool,
        q: Vec3,
    },
}
pub struct Comparison {
    choices: Vec<Choice>,
    index: usize,
    rx: Option<mpsc::Receiver<Result<Report, String>>>,
    cancel: Flag,
    error: String,
    other: Option<Report>,
    chart: Chart,
}
#[derive(Default)]
struct Chart {
    surface_id: usize,
    measure_id: usize,
    side_by_side: bool,
    depth: usize,
    samples: Option<Distribution>,
    images: Option<[TextureHandle; 3]>,
    pin: Option<usize>,
    device: [usize; 2],
}
impl Drop for Comparison {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed)
    }
}
impl Comparison {
    pub(crate) fn side_by_side(&mut self) {
        self.chart.side_by_side = true;
    }
    pub(crate) fn new(
        project: &Project,
        which: Option<usize>,
        surface: Surface,
        filter: usize,
    ) -> Self {
        let mut choices = vec![];
        if let Some(s) = project.study() {
            for (k, row) in s.output.rows.iter().enumerate() {
                if project.selection() != Some(k) {
                    choices.push(Choice {
                        title: format!("候选   ·   {} 台环视", row.plan.count()),
                        plan: row.plan.clone(),
                        target: Target::Row(k),
                    });
                }
            }
            // Match the default comparison in the simulation view.
            let n = project.plan().count();
            choices.sort_by_key(|item| (item.plan.count() > n, n.abs_diff(item.plan.count())));
        }
        if project.selection().is_some() {
            choices.push(Choice {
                title: format!("原方案   ·   {} 台环视", project.base().count()),
                plan: project.base().clone(),
                target: Target::Original,
            });
        }
        for (k, p) in project.plans.iter().enumerate() {
            if k != project.current {
                choices.push(Choice {
                    title: format!("{}   ·   {} 台", short(&p.name, 14), p.count()),
                    plan: p.clone(),
                    target: Target::Saved(k),
                });
            }
        }
        let index = choices
            .iter()
            .position(|c| matches!(c.target, Target::Row(k) if which==Some(k)))
            .unwrap_or(0);
        Self {
            choices,
            index,
            rx: None,
            cancel: Flag::default(),
            error: String::new(),
            other: None,
            chart: Chart {
                surface_id: SURFACES.iter().position(|s| surface == *s).unwrap_or(0),
                measure_id: match filter {
                    1 => 2,
                    2 => 3,
                    _ => 0,
                },
                ..Default::default()
            },
        }
    }
    fn compute(&mut self, reference: &Report, size: Vec3, settings: Settings) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Flag::default();
        self.other = None;
        self.error.clear();
        self.chart.clear();
        let Some(item) = self.choices.get(self.index) else {
            return;
        };
        let plan = item.plan.clone();
        let flag = self.cancel.clone();
        let h = reference.rig.hull.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx
                .send(assess(h, &plan, &settings, size, &flag, &|_| {}).map_err(|e| e.to_string()));
        });
    }
    fn poll(&mut self, ctx: &Context) {
        let Some(rx) = &self.rx else { return };
        match rx.try_recv() {
            Ok(Ok(r)) => self.other = Some(r),
            Ok(Err(e)) => self.error = e,
            Err(mpsc::TryRecvError::Disconnected) => self.error = "对比任务已停止".into(),
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            }
        }
        self.rx = None;
    }
    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        proj: &Project,
        settings: Settings,
        current: &Report,
    ) -> Option<Action> {
        let mut result = None;
        let modal = Modal::new(Id::new("layout comparison"))
            .frame(
                Frame::NONE
                    .fill(BAR)
                    .stroke(Stroke::new(1_f32, EDGE))
                    .inner_margin(16)
                    .corner_radius(12),
            )
            .show(ctx, |ui| {
                let win = ctx.content_rect().size();
                let w = (win.x - 92.).clamp(900., 1280.);
                let h = (win.y - 92.).clamp(544., 758.);
                let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                let p = ui.painter().clone();
                let (x, y) = (r.left(), r.top());
                icon(&p, pos2(x + 13., y + 16.), Icon::Split, 19., BLUE);
                strong(
                    &p,
                    pos2(x + 33., y + 16.),
                    Align2::LEFT_CENTER,
                    "方案对比",
                    18.,
                    TEXT,
                );
                if command(
                    ui,
                    rect(r.right() - 33., y, 33., 33.),
                    "cmp-close",
                    Some(Icon::Close),
                    "",
                    Tone::Quiet,
                )
                .on_hover_text("关闭对比   Esc")
                .clicked()
                {
                    result = Some(Action::Close)
                }
                if self.choices.is_empty() {
                    txt(
                        &p,
                        r.center(),
                        Align2::CENTER_CENTER,
                        "当前只有一套布局。请先做智能分析或添加新方案。",
                        15.,
                        SUB,
                    );
                    return;
                }
                let changed = {
                    let before = self.index;
                    let mut choose = child(ui, rect(x + 206., y, 229., 37.), "compare-ref");
                    ComboBox::from_id_salt("target")
                        .width(222.)
                        .truncate()
                        .selected_text(&self.choices[self.index].title)
                        .show_ui(&mut choose, |ui| {
                            for (k, c) in self.choices.iter().enumerate() {
                                let resp = ui.selectable_value(&mut self.index, k, &c.title);
                                crate::shots::track(("cmp-option", k), resp.interact_rect);
                            }
                        });
                    before != self.index
                };
                badge(&p, pos2(x + 153., y + 16.), "对照", AMBER);
                icon(&p, pos2(x + 447., y + 16.), Icon::ArrowRight, 16., DIM);
                badge(&p, pos2(x + 470., y + 16.), "当前", BLUE);
                let current_label = if proj.selection().is_some() {
                    format!("候选   ·   {} 台环视", proj.plan().count())
                } else {
                    format!("{}   ·   {} 台", proj.plan().name, proj.plan().count())
                };
                fit_text(
                    &p,
                    rect(x + 524., y, w - 712., 32.),
                    current_label,
                    heavy(14.),
                    TEXT,
                );
                if command(
                    ui,
                    rect(r.right() - 175., y, 127., 33.),
                    "cmp-video",
                    Some(Icon::Drive),
                    "同帧仿真",
                    Tone::Primary,
                )
                .on_hover_text("按当前水下场景、姿态和时刻查看这两套布局")
                .clicked()
                {
                    result = Some(Action::Video)
                }
                divider(&p, rect(x, y + 45., w, 1.));
                if changed || (self.other.is_none() && self.rx.is_none() && self.error.is_empty()) {
                    self.compute(current, proj.robot.scale(), settings);
                }
                self.poll(ctx);
                let chart = &mut self.chart;
                let list_w = (w * 0.51).min(560.);
                if let Some(k) = segment(
                    ui,
                    rect(x, y + 57., list_w, 35.),
                    "cmp-surface",
                    &[
                        "近场水体",
                        "水平剖面",
                        "纵向剖面",
                        "水平柱面",
                        "球面",
                        "海底面",
                    ],
                    chart.surface_id,
                ) {
                    chart.surface_id = k;
                    chart.clear()
                }
                let fw = (w - list_w - 25.).min(380.);
                if let Some(k) = segment(
                    ui,
                    rect(r.right() - fw, y + 57., fw, 35.),
                    "cmp-measure",
                    &["相机可见", "双路以上", "光束可达", "可见且光达"],
                    chart.measure_id,
                ) {
                    chart.measure_id = k;
                    chart.clear()
                }
                let Some(other) = self.other.as_ref() else {
                    if self.error.is_empty() {
                        ui.put(
                            Rect::from_center_size(r.center() - vec2(0., 32.), vec2(26., 26.)),
                            Spinner::new(),
                        );
                        txt(
                            &p,
                            r.center(),
                            Align2::CENTER_CENTER,
                            "按当前任务和采样间距复核对照布局…",
                            14.,
                            SUB,
                        )
                    } else {
                        fit_text(
                            &p,
                            rect(x + 26., r.center().y, w - 52., 40.),
                            &self.error,
                            heavy(14.),
                            RED,
                        )
                    }
                    return;
                };
                let choice = &self.choices[self.index];
                let plans = [&choice.plan, proj.plan()];
                let reps = [other, current];
                let f = Field::new(
                    reps,
                    SURFACES[chart.surface_id],
                    Measure::ALL[chart.measure_id],
                    proj.robot.scale(),
                    settings,
                );
                let content = rect(x, y + 105., w, h - 176.);
                let side_w = (w * 0.277).clamp(268., 330.);
                let plot = rect(x, content.top(), w - side_w - 12., content.height());
                let side = rect(r.right() - side_w, content.top(), side_w, content.height());
                let gain = chart.draw(ui, plot, side, &f, plans);
                if gain.is_some() {
                    result = gain
                }
                let by = r.bottom() - 50.;
                divider(&p, rect(x, by - 9., w, 1.));
                let delta = (current.near.blind() - other.near.blind()) * 100.;
                txt(
                    &p,
                    pos2(x + 3., by + 13.),
                    Align2::LEFT_CENTER,
                    format!(
                        "近场盲区   {}  →  {}",
                        per(other.near.blind()),
                        per(current.near.blind())
                    ),
                    14.,
                    TEXT,
                );
                let diff = format!("{:+.2} 个百分点", delta);
                txt(
                    &p,
                    pos2(x + 204., by + 13.),
                    Align2::LEFT_CENTER,
                    diff,
                    13.,
                    if delta < 0. {
                        MINT
                    } else if delta > 0. {
                        AMBER
                    } else {
                        SUB
                    },
                );
                txt(
                    &p,
                    pos2(x + 342., by + 13.),
                    Align2::LEFT_CENTER,
                    format!(
                        "近场双路以上   {}  →  {}",
                        per(other.near.multi()),
                        per(current.near.multi())
                    ),
                    13.5,
                    SUB,
                );
                let spec = |i: usize| {
                    let kg = crate::risk::mass(plans[i]);
                    let watts = crate::risk::watts(plans[i]);
                    format!(
                        "{}   相机 {:.1} kg  ·  灯折算 {:.1} W  ·  装配提示 {} 项",
                        ["对照", "当前"][i],
                        kg,
                        watts,
                        reps[i].issues.len()
                    )
                };
                fit_text(
                    &p,
                    rect(x + 3., by + 26., w - 325., 23.),
                    format!("{}          {}", spec(0), spec(1)),
                    FontId::proportional(12.5),
                    DIM,
                );
                if command(
                    ui,
                    rect(r.right() - 139., by + 7., 139., 35.),
                    "cmp-view",
                    Some(Icon::Layout),
                    "查看对照布局",
                    Tone::Secondary,
                )
                .on_hover_text("在安装布局查看对照机位，保留两个方案")
                .clicked()
                {
                    result = Some(Action::View)
                }
                if matches!(choice.target, Target::Row(_))
                    && command(
                        ui,
                        rect(r.right() - 293., by + 7., 144., 35.),
                        "cmp-adopt",
                        Some(Icon::Copy),
                        "采用对照为副本",
                        Tone::Secondary,
                    )
                    .clicked()
                {
                    result = Some(Action::Adopt)
                }
            });
        result.or_else(|| modal.should_close().then_some(Action::Close))
    }
}
impl Studio {
    pub(crate) fn follow_comparison(&mut self, cmp: Comparison, action: Action) {
        if matches!(action, Action::Close) {
            return;
        }
        let Some(other) = cmp.choices.get(cmp.index) else {
            return;
        };
        let select = |studio: &mut Studio| match other.target {
            Target::Original => studio.preview_candidate(None),
            Target::Row(k) => studio.preview_candidate(Some(k)),
            Target::Saved(k) => {
                studio.choose_plan(k);
                if studio.state.project().selection().is_some() {
                    studio.preview_candidate(None);
                }
            }
        };
        match action {
            Action::Video => {
                self.review_view(Page::Sim);
                self.start_pair_with(other.title.clone(), other.plan.clone());
            }
            Action::View => {
                select(self);
                self.review_view(Page::Layout);
            }
            Action::Adopt => {
                if let Target::Row(k) = other.target {
                    self.preview_candidate(Some(k));
                    self.accept_preview(false);
                    self.review_view(Page::Layout);
                }
            }
            Action::Diagnose(q) => {
                self.analysis.diagnostic = Some(q);
            }
            Action::Locate {
                side,
                device,
                raw,
                q,
            } => {
                if side == 0 {
                    select(self)
                }
                if let EditType::Unit(k) = device
                    && raw
                {
                    self.expand_stream(Some(k));
                    self.sim.control().playing = false;
                    self.flow.probe = Some((k, q));
                } else {
                    self.trace_device(device, q);
                }
            }
            Action::Close => {}
        }
    }
}
const NEW: Color32 = rgb(0x37d9b0);
const LOST: Color32 = rgb(0xff885d);
const KEPT: Color32 = rgb(0x365775);
const MISSED: Color32 = rgb(0x603e51);
fn swatch(p: &Painter, at: Pos2, c: Color32, t: &str) {
    p.rect_filled(Rect::from_center_size(at, vec2(10., 10.)), 2, c);
    txt(p, at + vec2(11., 0.), Align2::LEFT_CENTER, t, 12.5, SUB);
}
fn change_color(f: &Field<'_>, i: usize) -> Color32 {
    match f.change(i) {
        Change::Gain => NEW,
        Change::Loss => LOST,
        Change::Kept => KEPT,
        Change::Miss => MISSED,
        Change::Excluded => {
            if f.pair(i).contains(&4) {
                rgb(0x747d88)
            } else {
                rgb(0x202c3a)
            }
        }
    }
}
fn change_name(c: Change) -> (&'static str, Color32) {
    match c {
        Change::Gain => ("新增", MINT),
        Change::Loss => ("失去", LOST),
        Change::Kept => ("均满足", BLUE),
        Change::Miss => ("均未满足", RED),
        Change::Excluded => ("不计入", DIM),
    }
}
impl Chart {
    fn clear(&mut self) {
        self.samples = None;
        self.images = None;
        self.pin = None;
        self.device = [0; 2];
    }
    fn select(&mut self, f: &Field<'_>, i: usize) {
        self.pin = Some(i);
        let z = i / f.area();
        if z != self.depth {
            self.images = None;
            self.depth = z;
        }
        self.device = [0; 2];
    }
    fn jump(&mut self, f: &Field<'_>, which: Change) {
        if let Some(cell) = self
            .samples
            .as_ref()
            .and_then(|s| s.representative(f, which, self.depth))
        {
            self.select(f, cell)
        }
    }
    fn prepare(&mut self, f: &Field<'_>) {
        if self.samples.is_none() {
            self.samples = Some(Distribution::compute(f));
            self.depth = f.nearest_z(f.settings.cut_z / 1000.);
            let t = self.samples.as_ref().unwrap().total;
            if t.gains > 0 {
                self.jump(f, Change::Gain)
            } else if t.losses > 0 {
                self.jump(f, Change::Loss)
            } else if t.missed > 0 {
                self.jump(f, Change::Miss)
            } else if t.kept > 0 {
                self.jump(f, Change::Kept)
            }
        }
    }
    fn textures(&mut self, ctx: &Context, f: &Field<'_>) -> [TextureId; 3] {
        let images = self.images.get_or_insert_with(|| {
            std::array::from_fn(|k| {
                let px = f
                    .layer(self.depth)
                    .map(|i| {
                        if k == 2 {
                            return change_color(f, i);
                        }
                        let n = f.data[k][i];
                        match f.measure {
                            Measure::Overlap if n & 7 <= 3 => {
                                if n & 3 >= 2 {
                                    KEPT
                                } else {
                                    MISSED
                                }
                            }
                            Measure::Lit => color(n, 1),
                            Measure::Both => color(n, 2),
                            _ => color(n, 0),
                        }
                    })
                    .collect();
                ctx.load_texture(
                    format!("compare-{k}"),
                    ColorImage::new(f.shape(), px),
                    TextureOptions::NEAREST,
                )
            })
        });
        images.each_ref().map(|t| t.id())
    }
    fn height_bar(&mut self, ui: &mut Ui, r: Rect, f: &Field<'_>) {
        let p = ui.painter().clone();
        let n = f.dims[2];
        let g = f.reps[0].volume.grid;
        let z = |i: usize| (g.start.z + g.step.z * i as f32) * 1000.;
        let center = r.center().y;
        let x = r.left();
        mono(
            &p,
            pos2(x, center),
            Align2::LEFT_CENTER,
            format!("Z {:+.1} mm", z(self.depth)),
            13.,
            TEXT,
        );
        let rr = rect(x + 140., r.top(), r.width() - 278., r.height());
        let mut k = self.depth;
        if command(
            ui,
            rect(x + 107., center - 14., 27., 28.),
            "cmp-down",
            Some(Icon::Back),
            "",
            Tone::Quiet,
        )
        .on_hover_text("下一层")
        .clicked()
        {
            k = k.saturating_sub(1)
        }
        if command(
            ui,
            rect(rr.right() + 5., center - 14., 27., 28.),
            "cmp-up",
            Some(Icon::ArrowRight),
            "",
            Tone::Quiet,
        )
        .on_hover_text("上一层")
        .clicked()
        {
            k = (k + 1).min(n - 1)
        }
        let track = ui
            .interact(
                rr,
                ui.make_persistent_id("volume z"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        if (track.clicked() || track.dragged() || track.is_pointer_button_down_on())
            && let Some(at) = track.interact_pointer_pos()
        {
            k = (((at.x - rr.left()) / rr.width()) * n as f32)
                .floor()
                .clamp(0., n as f32 - 1.) as usize;
        }
        let hist = &self.samples.as_ref().unwrap().layers;
        let peak = hist
            .iter()
            .map(|t| t.gains.max(t.losses))
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        p.rect_filled(rr, 5, BG);
        let dx = rr.width() / n as f32;
        let hh = rr.height() * 0.42;
        for (i, t) in hist.iter().enumerate() {
            let x = rr.left() + dx * i as f32;
            let w = (dx - 1.).max(0.9);
            if t.gains > 0 {
                let h = (hh * t.gains as f32 / peak).max(1.);
                p.rect_filled(rect(x, center - h - 0.5, w, h), 1, NEW);
            }
            if t.losses > 0 {
                let h = (hh * t.losses as f32 / peak).max(1.);
                p.rect_filled(rect(x, center + 0.5, w, h), 1, LOST);
            }
        }
        p.hline(rr.x_range(), center, Stroke::new(1_f32, EDGE));
        let xx = rr.left() + (k as f32 + 0.5) * dx;
        p.vline(xx, rr.y_range(), Stroke::new(2_f32, TEXT));
        p.circle_filled(pos2(xx, center), 4., TEXT);
        if let Some(at) = track.hover_pos() {
            let i = (((at.x - rr.left()) / rr.width()) * n as f32)
                .floor()
                .clamp(0., n as f32 - 1.) as usize;
            track.on_hover_text(format!(
                "Z {:+.1} mm   ·   新增 {}   失去 {}\n拖动查看不同高度，左侧为底部",
                z(i),
                hist[i].gains,
                hist[i].losses
            ));
        }
        txt(
            &p,
            r.right_center(),
            Align2::RIGHT_CENTER,
            format!("第 {} / {} 层", k + 1, n),
            12.5,
            SUB,
        );
        if k != self.depth {
            self.depth = k;
            self.images = None;
            self.device = [0; 2];
            self.pin = self.pin.map(|i| k * f.area() + i % f.area());
        }
    }

    fn plot(&mut self, ui: &mut Ui, r: Rect, f: &Field<'_>, plans: [&Plan; 2]) -> Option<Action> {
        let p = ui.painter().clone();
        plate(&p, r, PANEL);
        let b = r.shrink(13.);
        let (x, y, w) = (b.left(), b.top(), b.width());
        if let Some(k) = segment(
            ui,
            rect(x, y, 173., 33.),
            "cmp-layout",
            &["覆盖变化", "并排查看"],
            usize::from(self.side_by_side),
        ) {
            self.side_by_side = k == 1;
        }
        let near = f.surface == Surface::Near;
        let caption = if near {
            format!(
                "距壳 0–{:.0} cm   ·   俯视   ·   机首向右，左舷向上",
                f.settings.outer * 100.
            )
        } else {
            chart_caption(f.surface, &f.settings)
        };
        fit_text(
            &p,
            rect(x + 191., y, w - 192., 33.),
            caption,
            FontId::proportional(13.),
            SUB,
        );
        if near {
            self.height_bar(ui, rect(x, b.bottom() - 36., w, 36.), f)
        }
        let box_h = b.height() - if near { 146. } else { 106. };
        let content = rect(x, y + 43., w, box_h);
        p.rect_filled(content, 7, BG);
        let side = self.side_by_side;
        let slices = if side {
            let size = (w - 9.) * 0.5;
            vec![
                rect(x, content.top(), size, box_h),
                rect(x + size + 9., content.top(), size, box_h),
            ]
        } else {
            vec![content]
        };
        let textures = self.textures(ui.ctx(), f);
        let mut hint = None;
        let mut dsts = vec![];
        let mut action = None;
        let [nx, ny] = f.shape();
        for (k, bounds) in slices.iter().enumerate() {
            let mut canvas = bounds.shrink(8.);
            let tex = if side { textures[k] } else { textures[2] };
            if side {
                let loc = canvas.min + vec2(3., 12.);
                badge(
                    &p,
                    loc,
                    if k == 0 { "对照" } else { "当前" },
                    if k == 0 { AMBER } else { BLUE },
                );
                txt(
                    &p,
                    loc + vec2(51., 0.),
                    Align2::LEFT_CENTER,
                    format!(
                        "环视 {} 台   ·   灯具 {} 盏",
                        plans[k].count(),
                        plans[k].lamps.len()
                    ),
                    12.5,
                    SUB,
                );
                canvas.min.y += 31.;
            }
            let dst = image_rect(canvas, f.aspect());
            dsts.push(dst);
            p.image(
                tex,
                dst,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
            if near || f.surface.cut() || f.surface == Surface::Floor {
                let c = dst.center();
                let line = Stroke::new(1_f32, Color32::from_white_alpha(45));
                p.vline(c.x, dst.y_range(), line);
                p.hline(dst.x_range(), c.y, line);
                for d in [-1., 1.] {
                    p.vline(
                        c.x + d * dst.width() * 0.25,
                        dst.y_range(),
                        Stroke::new(1_f32, Color32::from_white_alpha(19)),
                    );
                    p.hline(
                        dst.x_range(),
                        c.y + d * dst.height() * 0.25,
                        Stroke::new(1_f32, Color32::from_white_alpha(19)),
                    );
                }
            }
            let hit = hit(ui, dst, ("cmp-image", k)).on_hover_cursor(CursorIcon::Crosshair);
            if let Some(at) = hit.hover_pos() {
                let st = (at - dst.min) / dst.size();
                let i = (st.x * nx as f32) as usize;
                let j = (st.y * ny as f32) as usize;
                let cell = self.depth * f.area() + j.min(ny - 1) * nx + i.min(nx - 1);
                hint = Some(cell);
                if hit.clicked() || hit.double_clicked() {
                    self.select(f, cell);
                    if hit.double_clicked() && f.change(cell) != Change::Excluded {
                        action = Some(Action::Diagnose(f.point(cell)))
                    }
                }
            }
        }
        for dst in dsts {
            let xy = |i: usize| {
                dst.min
                    + vec2((i % nx) as f32 + 0.5, ((i / nx) % ny) as f32 + 0.5) * dst.size()
                        / vec2(nx as f32, ny as f32)
            };
            if let Some(h) = hint
                && Some(h) != self.pin
            {
                p.circle_stroke(xy(h), 4., Stroke::new(1.5_f32, TEXT));
            }
            if let Some(i) = self.pin {
                let c = xy(i);
                p.circle_stroke(c, 8., Stroke::new(4_f32, BG));
                p.circle_stroke(c, 8., Stroke::new(1.5_f32, TEXT));
                p.circle_filled(c, 2.5, BG);
                p.circle_filled(c, 1.3, TEXT);
            }
        }
        let legend: &[(Color32, &str)] = if !side {
            &[
                (NEW, "新增"),
                (LOST, "失去"),
                (KEPT, "均满足"),
                (MISSED, "均未满足"),
                (rgb(0x747d88), "不计入"),
            ]
        } else {
            match f.measure {
                Measure::Seen => &[
                    (rgb(0xde6256), "盲区"),
                    (rgb(0xeab658), "单路"),
                    (rgb(0x39b69a), "双路"),
                    (rgb(0x4384c4), "三路以上"),
                ],
                Measure::Overlap => &[(KEPT, "双路以上"), (MISSED, "不足双路")],
                Measure::Lit => &[(rgb(0xffce79), "光束可达"), (rgb(0x304152), "未照到")],
                Measure::Both => &[
                    (rgb(0x28bead), "可见且光达"),
                    (rgb(0xda9f45), "仅可见"),
                    (rgb(0xb3758d), "仅光达"),
                    (rgb(0x563543), "均未满足"),
                ],
            }
        };
        for (k, (c, name)) in legend.iter().enumerate() {
            swatch(
                &p,
                pos2(x + 5. + k as f32 * 92., content.bottom() + 19.),
                *c,
                name,
            )
        }
        let layer = self.samples.as_ref().unwrap().layers[self.depth];
        if near {
            txt(
                &p,
                pos2(b.right(), content.bottom() + 19.),
                Align2::RIGHT_CENTER,
                format!("本层  +{}    −{}", layer.gains, layer.losses),
                12.5,
                SUB,
            );
        }
        let tip = if let Some(i) = hint {
            let q = f.point(i) * 1000.;
            format!(
                "X {:+.0}   Y {:+.0}   Z {:+.0} mm   ·   {}     单击选取，双击查看当前方案逐路诊断",
                q.x,
                q.y,
                q.z,
                change_name(f.change(i)).0
            )
        } else if near {
            "单击选取位置，双击诊断。拖动下方高度轴切层，上方条形代表新增，下方代表失去。".into()
        } else {
            "单击选取同一坐标，双击检查当前方案各路相机。对照与当前使用相同目标面。".into()
        };
        fit_text(
            &p,
            rect(x, content.bottom() + 32., w, 24.),
            tip,
            FontId::proportional(12.5),
            DIM,
        );
        action
    }
    fn summary(&mut self, ui: &mut Ui, b: Rect, f: &Field<'_>) {
        let p = ui.painter().clone();
        let t = self.samples.as_ref().unwrap().total;
        let (x, y, w) = (b.left(), b.top(), b.width());
        let near = f.surface == Surface::Near;
        strong(
            &p,
            pos2(x, y + 9.),
            Align2::LEFT_CENTER,
            if near { "整个近场" } else { "本图变化" },
            14.5,
            TEXT,
        );
        let top = format!("共同采样  {} 点", t.total());
        txt(
            &p,
            pos2(b.right(), y + 9.),
            Align2::RIGHT_CENTER,
            top,
            12.5,
            SUB,
        );
        let half = (w - 9.) * 0.5;
        for (i, (change, name, n, c)) in [
            (Change::Gain, "新增", t.gains, MINT),
            (Change::Loss, "失去", t.losses, LOST),
        ]
        .into_iter()
        .enumerate()
        {
            let r = rect(x + (half + 9.) * i as f32, y + 28., half, 56.);
            let hot = if n > 0 {
                let res = hit(ui, r, ("cmp-jump", i))
                    .on_hover_text(format!("跳转到{}点最多的区域", name));
                if res.clicked() {
                    self.jump(f, change)
                }
                res.hovered()
            } else {
                false
            };
            p.rect_filled(r, 6, if hot { HOVER } else { RAISED });
            let pos = r.min + vec2(10., 13.);
            txt(&p, pos, Align2::LEFT_CENTER, name, 12., c);
            if n > 0 {
                icon(&p, pos2(r.right() - 15., pos.y), Icon::Target, 14., c)
            }
            strong(&p, pos + vec2(0., 24.), Align2::LEFT_CENTER, n, 19., c);
        }
        txt(
            &p,
            pos2(x, y + 101.),
            Align2::LEFT_CENTER,
            format!("均满足 {}", t.kept),
            12.5,
            SUB,
        );
        txt(
            &p,
            pos2(x + half + 9., y + 101.),
            Align2::LEFT_CENTER,
            format!("均未满足 {}", t.missed),
            12.5,
            SUB,
        );
        let desc = if t.distinct != 0 {
            format!("另有 {} 个位置仅在一侧是水体，已排除", t.distinct)
        } else if f.surface == Surface::Sphere {
            "按点数对比，球面覆盖率另按面积加权".into()
        } else if near {
            "只比较两边都能采样的水体位置".into()
        } else {
            "仅统计两边共同的有效采样位置".into()
        };
        fit_text(
            &p,
            rect(x, y + 112., w, 23.),
            desc,
            FontId::proportional(12.),
            DIM,
        );
        divider(&p, rect(x, y + 141., w, 1.));
    }
    fn devices(
        &mut self,
        ui: &mut Ui,
        b: Rect,
        f: &Field<'_>,
        plans: [&Plan; 2],
    ) -> Option<Action> {
        let mut action = None;
        let p = ui.painter().clone();
        let Some(i) = self.pin else {
            txt(
                &p,
                b.center(),
                Align2::CENTER_CENTER,
                "无可比水体，请检查采样范围",
                13.,
                SUB,
            );
            return None;
        };
        let compact = b.height() < 274.;
        let q = f.point(i);
        let mm = q * 1000.;
        let (name, c) = change_name(f.change(i));
        let (x, y, w) = (b.left(), b.top(), b.width());
        badge(&p, pos2(x, y + 13.), name, c);
        let btn = rect(b.right() - 111., y, 111., 27.);
        if f.change(i) != Change::Excluded
            && command(
                ui,
                btn,
                "cmp-diagnose",
                Some(Icon::List),
                "逐路诊断",
                Tone::Secondary,
            )
            .on_hover_text("检查当前布局中每台相机对这个位置的判断")
            .clicked()
        {
            action = Some(Action::Diagnose(q))
        }
        fit_text(
            &p,
            rect(x, y + 29., w, 21.),
            format!("X {:+.0}   Y {:+.0}   Z {:+.0} mm", mm.x, mm.y, mm.z),
            FontId::monospace(12.5),
            TEXT,
        );
        let avail = b.height() - 53.;
        let row_h = (avail * 0.5).min(117.);
        for (k, plan) in plans.into_iter().enumerate() {
            let r = rect(x, y + 53. + k as f32 * row_h, w, row_h);
            let code = f.data[k][i];
            if k == 1 {
                divider(&p, r)
            }
            let col = if k == 0 { AMBER } else { BLUE };
            let title = if k == 0 { "对照" } else { "当前" };
            let at = pos2(x, r.top() + if compact { 15. } else { 20. });
            txt(&p, at, Align2::LEFT_CENTER, title, 13., col);
            if code & 7 > 3 {
                txt(
                    &p,
                    at + vec2(47., 0.),
                    Align2::LEFT_CENTER,
                    if code == 4 {
                        "机体或设备内部"
                    } else if code == 5 {
                        "海床以下"
                    } else {
                        "范围之外"
                    },
                    12.5,
                    DIM,
                );
                continue;
            }
            let rig = &f.reps[k].rig;
            let visible = rig.visible_eyes(q);
            let lights = if f.settings.lamp_on {
                rig.light_mask(q)
            } else {
                0
            };
            let eyes = visible.count_ones();
            let desc = format!("{eyes} 路可见   ·   {} 盏灯照到", lights.count_ones());
            txt(
                &p,
                at + vec2(47., 0.),
                Align2::LEFT_CENTER,
                desc,
                12.5,
                if f.measure.pass(code) { MINT } else { SUB },
            );
            let mut devices = vec![];
            let mut cameras = vec![];
            for (eye, (slot, u)) in plan
                .units
                .iter()
                .enumerate()
                .filter(|(_, u)| u.enabled && !u.main)
                .enumerate()
            {
                if visible & (1 << eye) != 0 {
                    cameras.push((EditType::Unit(slot), u.id.as_str(), u.label.as_str()));
                }
            }
            if f.measure != Measure::Lit {
                devices.append(&mut cameras)
            }
            for (slot, l) in plan.lamps.iter().enumerate() {
                if lights & (1 << slot) != 0 {
                    devices.push((EditType::Light(slot), l.id.as_str(), l.label.as_str()))
                }
            }
            devices.append(&mut cameras);
            let top = at.y + if compact { 11. } else { 14. };
            if devices.is_empty() {
                txt(
                    &p,
                    pos2(x, top + 14.),
                    Align2::LEFT_CENTER,
                    "没有直射光或可用环视画面",
                    12.5,
                    DIM,
                );
                continue;
            }
            let sel = &mut self.device[k];
            *sel = (*sel).min(devices.len() - 1);
            let mut combo = child(ui, rect(x, top, w - 124., 35.), ("cmp-unit", k));
            ComboBox::from_id_salt(("unit", k))
                .width(w - 128.)
                .truncate()
                .selected_text(format!("{}  {}", devices[*sel].1, devices[*sel].2))
                .show_ui(&mut combo, |ui| {
                    for (n, (_, id, tag)) in devices.iter().enumerate() {
                        ui.selectable_value(sel, n, format!("{id}   {tag}"));
                    }
                });
            let dev = &devices[*sel];
            let cam = matches!(dev.0, EditType::Unit(_));
            let device = dev.0.clone();
            let loc = rect(r.right() - 119., top, if cam { 57. } else { 119. }, 31.);
            if command(
                ui,
                loc,
                ("cmp-locate", k),
                None,
                if cam { "机位" } else { "查看灯位" },
                Tone::Secondary,
            )
            .on_hover_text(format!("打开{title}布局，定位 {}", dev.1))
            .clicked()
            {
                action = Some(Action::Locate {
                    side: k,
                    device: device.clone(),
                    raw: false,
                    q,
                });
            }
            if cam
                && command(
                    ui,
                    rect(r.right() - 56., top, 56., 31.),
                    ("cmp-raw", k),
                    None,
                    "原图",
                    Tone::Selected,
                )
                .on_hover_text(format!("切换到{title}布局，检查 {} 上的理论投影", dev.1))
                .clicked()
            {
                action = Some(Action::Locate {
                    side: k,
                    device: device.clone(),
                    raw: true,
                    q,
                })
            }
            if row_h > 96. {
                let pos = match device {
                    EditType::Unit(k) => plan.units[k].pose.pos() * 1000.,
                    EditType::Light(k) => plan.lamps[k].pose.pos() * 1000.,
                    _ => Vec3::ZERO,
                };
                fit_text(
                    &p,
                    rect(x, top + 34., w, 21.),
                    format!(
                        "{}  {:+.0}   {:+.0}   {:+.0} mm",
                        if cam { "后端面" } else { "出光面" },
                        pos.x,
                        pos.y,
                        pos.z
                    ),
                    FontId::proportional(12.),
                    DIM,
                );
            }
        }
        if avail > row_h * 2. + 38. {
            fit_text(
                &p,
                rect(x, b.bottom() - 27., w, 23.),
                "机位和原图按所在行打开对应布局",
                FontId::proportional(12.),
                DIM,
            );
        }
        action
    }
    fn draw(
        &mut self,
        ui: &mut Ui,
        plot: Rect,
        side: Rect,
        f: &Field<'_>,
        plans: [&Plan; 2],
    ) -> Option<Action> {
        self.prepare(f);
        plate(ui.painter(), side, PANEL);
        let b = side.shrink(13.);
        self.summary(ui, b, f);
        let plot_action = self.plot(ui, plot, f, plans);
        let devices = self.devices(
            ui,
            rect(b.left(), b.top() + 151., b.width(), b.height() - 151.),
            f,
            plans,
        );
        devices.or(plot_action)
    }
}
