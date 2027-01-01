//! User-initiated comparison on the current layout. The project, controller,
//! live timeline and view are never modified by an in-progress benchmark.
use crate::{
    app::{Studio, short},
    gpu::{Inputs, Output, QUALITY},
    sim::{Ocean, Vehicle, View},
    theme::*,
};
use egui::*;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct Archive {
    results: Vec<Measurement>,
}
#[derive(Serialize, Deserialize)]
pub struct Measurement {
    pub board: String,
    version: String,
    #[serde(default)]
    layout: String,
    project: String,
    plan: String,
    channels: usize,
    main: usize,
    fisheye: usize,
    lights: usize,
    display_px: [u32; 2],
    quality: usize,
    resolution: [u32; 2],
    target_fps: u32,
    requested_seconds: u32,
    pub seconds: f64,
    pub fps: f64,
    pub median_ms: f64,
    pub p95_ms: f64,
    pub gaps_ms: Vec<f64>,
}
fn stats(gaps: &[f64]) -> (f64, f64, f64, f64) {
    if gaps.is_empty() {
        return (0., 0., 0., 0.);
    }
    let mut sorted = gaps.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    let seconds = gaps.iter().sum::<f64>() / 1000.;
    let n = sorted.len();
    let median = (sorted[(n - 1) / 2] + sorted[n / 2]) * 0.5;
    let p95 = sorted[(n * 95).div_ceil(100) - 1];
    (seconds, n as f64 / seconds.max(1e-8), median, p95)
}
pub struct Trial {
    start: Instant,
    first: Option<Instant>,
    last: Instant,
    next: Instant,
    intervals: Vec<f64>,
}
impl Trial {
    fn new(now: Instant) -> Self {
        Self {
            start: now,
            first: None,
            last: now,
            next: now,
            intervals: vec![],
        }
    }
    fn seconds(&self, now: Instant) -> f64 {
        self.first
            .map_or(0., |ts| now.saturating_duration_since(ts).as_secs_f64())
    }
    fn stamp(&mut self, at: Instant, rate: u32) {
        let frame = Duration::from_secs_f64(1. / f64::from(rate));
        if at >= self.start + Duration::from_secs(1) {
            if self.first.is_some() {
                self.intervals.push((at - self.last).as_secs_f64() * 1000.);
            } else {
                self.first = Some(at);
            }
        }
        self.last = at;
        self.next = if at.saturating_duration_since(self.next) < frame {
            self.next + frame
        } else {
            at + frame
        };
    }
}

pub struct Profile {
    pub open: bool,
    quality: usize,
    seconds: u32,
    pub active: Option<Trial>,
    pub results: Vec<Measurement>,
    selected: Option<usize>,
    preview: bool,
    message: String,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            open: false,
            quality: 1,
            seconds: 10,
            active: None,
            results: vec![],
            selected: None,
            preview: false,
            message: String::new(),
        }
    }
}
impl Profile {
    pub fn enter(&mut self, quality: usize) {
        self.open = true;
        self.preview = true;
        self.message.clear();
        self.quality = quality;
    }
    pub fn begin(&mut self, seconds: u32) {
        self.seconds = seconds;
        self.active = Some(Trial::new(Instant::now()));
        self.message.clear();
    }
    pub fn import(&mut self, path: &std::path::Path) -> anyhow::Result<usize> {
        let mut data: Archive = serde_json::from_slice(&crate::store::read_limited(path)?)?;
        anyhow::ensure!(
            (1..=24).contains(&data.results.len()),
            "请选择包含 1 至 24 条实测记录的文件"
        );
        for row in &mut data.results {
            let Some(&(_, w, h, rate)) = QUALITY.get(row.quality) else {
                anyhow::bail!("不支持的画质档位")
            };
            anyhow::ensure!(
                row.resolution == [w, h]
                    && row.target_fps == rate
                    && row.channels <= crate::model::MAX_CAM
                    && row.main <= row.channels
                    && row.fisheye <= row.channels
                    && row.lights <= crate::model::MAX_LAMP
                    && (1..=600).contains(&row.requested_seconds)
                    && (1..=36000).contains(&row.gaps_ms.len())
                    && row
                        .gaps_ms
                        .iter()
                        .all(|v| v.is_finite() && *v > 0. && *v <= 600_000.),
                "性能记录与采样规格不符"
            );
            // Rebuild every derived number from the recorded intervals.
            (row.seconds, row.fps, row.median_ms, row.p95_ms) = stats(&row.gaps_ms);
            anyhow::ensure!(
                row.seconds + 0.001 >= row.requested_seconds as f64,
                "性能采样未完成"
            );
        }
        let before = self.results.len();
        for row in data.results {
            if !self
                .results
                .iter()
                .any(|r| r.board == row.board && r.layout == row.layout && r.gaps_ms == row.gaps_ms)
            {
                self.results.push(row);
            }
        }
        let added = self.results.len() - before;
        self.results.drain(0..self.results.len().saturating_sub(24));
        self.selected = None;
        Ok(added)
    }
    fn export(&self, path: &std::path::Path) -> anyhow::Result<()> {
        std::fs::write(
            path,
            serde_json::to_vec_pretty(&serde_json::json!({
                "simulation":"48 s pipeline route, default water, RGB-D and external view",
                "method":"GPU submission intervals after one second warm-up. Not measured decode or display latency.",
                "results":self.results,
            }))?,
        )?;
        Ok(())
    }
    pub fn verify_export(&self, dir: &std::path::Path) -> anyhow::Result<()> {
        let data = self
            .results
            .last()
            .ok_or_else(|| anyhow::anyhow!("测试未完成"))?;
        anyhow::ensure!(
            data.seconds >= self.seconds as f64
                && data.fps > 0.
                && data.median_ms > 0.
                && data.p95_ms >= data.median_ms,
            "测试结果异常"
        );
        let path = dir.join("profile.json");
        self.export(&path)?;
        let mut check = Self::default();
        anyhow::ensure!(
            check.import(&path)? == self.results.len() && check.import(&path)? == 0,
            "性能记录复核未通过"
        );
        Ok(())
    }
}
impl Studio {
    pub fn open_profile(&mut self) {
        if self.media.record.is_some() || self.media.external() {
            self.warn("请先结束录制或外部输入");
            return;
        }
        self.media.close_wall();
        self.profile.enter(self.quality);
        self.source_pin = None;
        self.params = false;
        self.track_popup = false;
    }
    pub fn profile_screen(&mut self, ctx: &Context, now: Instant) {
        let screen = ctx.content_rect();
        let quality = self.profile.quality;
        let (_, w, h, rate) = QUALITY[quality];
        let plan = self.state.plan();
        let active = plan.units.iter().filter(|c| c.enabled).count();
        let n_main = plan.units.iter().filter(|c| c.main && c.enabled).count();
        let n_fish = plan
            .units
            .iter()
            .filter(|c| c.enabled && (c.camera.calibration.is_some() || c.camera.equidistant))
            .count();
        let perf = &mut self.profile;
        // Warm up for one second before starting the requested segment. Use
        // wall-clock time so slower GPUs travel the same path and skip poses.
        let resized = self.gpu.setup(&self.rs, quality, plan.units.len());
        if resized || perf.preview || perf.active.as_ref().is_some_and(|t| now >= t.next) {
            let secs = perf.active.as_ref().map_or(0., |t| t.seconds(now)) as f32;
            self.gpu.render(Inputs {
                project: self.state.project(),
                craft: Vehicle::route(secs),
                time: secs,
                ocean: Ocean::default(),
                view: &View::default(),
                output: Output::Monitor,
            });
            perf.preview = false;
            if let Some(run) = &mut perf.active {
                let at = Instant::now();
                run.stamp(at, rate);
                if run.seconds(at) >= perf.seconds as f64 && !run.intervals.is_empty() {
                    let (seconds, fps, median_ms, p95_ms) = stats(&run.intervals);
                    let px = screen.size() * ctx.pixels_per_point();
                    // Only an opaque layout tag is exported. It helps identify a
                    // changed lens, light or body without including the GLB.
                    let layout = {
                        use std::hash::{DefaultHasher, Hasher};
                        let mut tag = DefaultHasher::new();
                        let robot = &self.state.project().robot;
                        if let Ok(b) = robot.bytes(&self.store.assets) {
                            tag.write(b);
                        }
                        if let Ok(b) = serde_json::to_vec(&(robot.mm, &plan.units, &plan.lamps)) {
                            tag.write(&b);
                        }
                        format!("{:016x}", tag.finish())
                    };
                    let data = Measurement {
                        board: self.board.clone(),
                        version: env!("CARGO_PKG_VERSION").into(),
                        layout,
                        project: self.state.project().name.clone(),
                        plan: plan.name.clone(),
                        channels: active,
                        main: n_main,
                        fisheye: n_fish,
                        lights: plan.lamps.len(),
                        display_px: [px.x.round() as u32, px.y.round() as u32],
                        quality,
                        resolution: [w, h],
                        target_fps: rate,
                        requested_seconds: perf.seconds,
                        seconds,
                        fps,
                        median_ms,
                        p95_ms,
                        gaps_ms: std::mem::take(&mut run.intervals),
                    };
                    perf.results.push(data);
                    perf.selected = None;
                    if perf.results.len() > 24 {
                        perf.results.remove(0);
                    }
                    perf.active = None;
                }
            }
        }
        if let Some(trial) = &perf.active {
            ctx.request_repaint_after(
                trial
                    .next
                    .saturating_duration_since(Instant::now())
                    .saturating_sub(Duration::from_millis(7)),
            );
        }
        let running = perf.active.is_some();
        let mut exit = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut use_quality = false;
        CentralPanel::default()
            .frame(Frame::NONE.fill(BG))
            .show(ctx, |ui| {
                let r = ui.max_rect().shrink(20.);
                let p = ui.painter().clone();
                if action(
                    ui,
                    rect(r.left(), r.top(), 105., 35.),
                    "exit-meter",
                    Icon::Back,
                    "返回仿真",
                    false,
                )
                .clicked()
                {
                    exit = true;
                }
                txt(
                    &p,
                    r.min + vec2(129., 17.),
                    Align2::LEFT_CENTER,
                    "本机性能测试",
                    19.,
                    TEXT,
                );
                txt(
                    &p,
                    r.min + vec2(283., 17.),
                    Align2::LEFT_CENTER,
                    &self.board,
                    13.,
                    SUB,
                );
                let export = rect(r.right() - 120., r.top(), 120., 35.);
                if !running
                    && action(
                        ui,
                        export.translate(vec2(-128., 0.)),
                        "meter-import",
                        Icon::Folder,
                        "导入记录",
                        false,
                    )
                    .clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("JSON", &["json"])
                        .pick_file()
                {
                    perf.message = match perf.import(&path) {
                        Ok(n) => format!("已导入 {n} 条，保留最近 24 条记录。"),
                        Err(e) => format!("导入失败 · {e}"),
                    };
                }
                if !running
                    && !perf.results.is_empty()
                    && action(ui, export, "meter-export", Icon::Save, "导出记录", false).clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .set_file_name("UW-Vision-performance.json")
                        .add_filter("JSON", &["json"])
                        .save_file()
                {
                    perf.message = match perf.export(&path) {
                        Ok(()) => "已导出本次会话记录".into(),
                        Err(e) => format!("导出失败 · {e}"),
                    };
                }
                let config = rect(
                    r.left(),
                    r.top() + 55.,
                    (r.width() * 0.232).clamp(298., 354.),
                    r.height() - 55.,
                );
                let compact = config.height() < 675.;
                plate(&p, config, PANEL);
                let inset = config.shrink(if compact { 13. } else { 18. });
                let header = rect(inset.left(), inset.top(), inset.width(), 28.);
                strong(
                    &p,
                    header.left_center(),
                    Align2::LEFT_CENTER,
                    "测试条件",
                    16.,
                    TEXT,
                );
                badge(
                    &p,
                    header.right_center() - vec2(86., 0.),
                    &format!("{active} 路输入"),
                    BLUE,
                );
                let mut y = header.bottom() + if compact { 6. } else { 13. };
                let x = inset.left();
                let w = inset.width();
                fit_text(&p, rect(x, y, w, 24.), &plan.name, heavy(14.), TEXT);
                y += if compact { 30. } else { 40. };
                for (i, (num, name)) in [
                    (active - n_main, "环视"),
                    (n_main, "主视"),
                    (n_fish, "鱼眼"),
                    (plan.lamps.len(), "灯具"),
                ]
                .into_iter()
                .enumerate()
                {
                    let q = pos2(x + w * i as f32 * 0.25, y);
                    txt(&p, q, Align2::LEFT_TOP, name, 12.5, SUB);
                    mono(&p, q + vec2(0., 20.), Align2::LEFT_TOP, num, 16., TEXT);
                }
                y += if compact { 49. } else { 61. };
                divider(&p, rect(x, y, w, 1.));
                y += if compact { 21. } else { 29. };
                strong(
                    &p,
                    pos2(x, y),
                    Align2::LEFT_CENTER,
                    "单路仿真画质",
                    14.,
                    TEXT,
                );
                y += if compact { 19. } else { 24. };
                let th = if compact { 36. } else { 44. };
                for (idx, (tier, pw, ph, hz)) in QUALITY.iter().enumerate() {
                    let b = rect(x, y, w, th);
                    let on = perf.quality == idx;
                    let res = if running {
                        None
                    } else {
                        Some(hit(ui, b, ("quality-setting", idx)))
                    };
                    if on || res.as_ref().is_some_and(|v| v.hovered()) {
                        p.rect_filled(b, 5, if on { BLUE_BG } else { RAISED });
                    }
                    let front = if on { BLUE } else { TEXT };
                    let c = b.left_center() + vec2(14., 0.);
                    p.circle_stroke(c, 6., Stroke::new(1.4_f32, if on { FOCUS } else { DIM }));
                    if on {
                        p.circle_filled(c, 3.4, BLUE);
                    }
                    txt(&p, c + vec2(15., 0.), Align2::LEFT_CENTER, tier, 13., front);
                    mono(
                        &p,
                        pos2(x + w * 0.53, b.center().y),
                        Align2::CENTER_CENTER,
                        format!("{pw} × {ph}"),
                        12.5,
                        if on { TEXT } else { SUB },
                    );
                    txt(
                        &p,
                        b.right_center() - vec2(10., 0.),
                        Align2::RIGHT_CENTER,
                        format!("{hz} fps"),
                        13.,
                        front,
                    );
                    if res.is_some_and(|v| v.clicked()) {
                        perf.quality = idx;
                        perf.preview = true;
                    }
                    y += th + if compact { 3. } else { 5. };
                }
                y += if compact { 14. } else { 22. };
                strong(&p, pos2(x, y), Align2::LEFT_CENTER, "巡检时长", 14., TEXT);
                let bar = rect(x, y + 19., w, 36.);
                if !running {
                    if let Some(i) = segment(
                        ui,
                        bar,
                        "trial-length",
                        &["快速  10 秒", "全程  48 秒"],
                        usize::from(perf.seconds == 48),
                    ) {
                        perf.seconds = [10, 48][i];
                    }
                } else {
                    let time = perf.active.as_ref().map_or(0., |t| t.seconds(now)).max(0.);
                    mono(
                        &p,
                        bar.left_top(),
                        Align2::LEFT_TOP,
                        format!("{time:.1} s   /   {} s", perf.seconds),
                        13.,
                        BLUE,
                    );
                    fill_bar(
                        &p,
                        rect(x, bar.bottom() - 9., w, 5.),
                        time as f32 / perf.seconds as f32,
                        FOCUS,
                    );
                }
                let foot = inset.bottom() - 83.;
                let notes = rect(x, bar.bottom() + 8., w, foot - bar.bottom() - 16.);
                let mut note = child(ui, notes, "profile-clues");
                note.spacing_mut().item_spacing.y = 6.;
                ScrollArea::vertical()
                    .id_salt("context")
                    .show(&mut note, |ui| {
                        if !perf.message.is_empty() {
                            tag(ui, &perf.message, AMBER);
                        }
                        if active == 0 {
                            tag(ui, "先在布局中启用相机", AMBER);
                        }
                        sub(
                            ui,
                            "固定水下场景与航线，预热 1 秒后统计渲染提交间隔。请保持窗口可见。",
                        );
                        if !compact {
                            sub(
                                ui,
                                "使用当前布局和仿真深度融合。结果不含实机视频解码或显示延迟。",
                            );
                        }
                    });
                let btn = rect(x, foot, w, 38.);
                if running {
                    if command(
                        ui,
                        btn,
                        "stop-trial",
                        Some(Icon::Stop),
                        "停止测试",
                        Tone::Secondary,
                    )
                    .clicked()
                    {
                        perf.active = None;
                        perf.preview = true;
                    }
                } else {
                    if active > 0
                        && command(
                            ui,
                            btn,
                            "start-trial",
                            Some(Icon::Bolt),
                            "开始测试",
                            Tone::Primary,
                        )
                        .clicked()
                    {
                        perf.begin(perf.seconds);
                    }
                    if command(
                        ui,
                        btn.translate(vec2(0., 45.)),
                        "adopt-quality",
                        Some(Icon::Check),
                        "采用画质并返回",
                        Tone::Secondary,
                    )
                    .clicked()
                    {
                        use_quality = true;
                        exit = true;
                    }
                }
                let right = Rect::from_min_max(pos2(config.right() + 14., config.top()), r.max);
                let top_h = (right.height() * 0.48).clamp(206., 510.);
                let ww = (right.width() - 12.) * 0.5;
                for (idx, id, text) in [(0, 0, "外部场景"), (1, 2, "仿真深度融合")] {
                    let view = rect(
                        right.left() + idx as f32 * (ww + 12.),
                        right.top(),
                        ww,
                        top_h,
                    );
                    plate(&p, view, PANEL);
                    txt(
                        &p,
                        view.min + vec2(13., 18.),
                        Align2::LEFT_CENTER,
                        text,
                        14.,
                        TEXT,
                    );
                    let dest =
                        Rect::from_min_max(view.min + vec2(6., 35.), view.max - vec2(6., 6.));
                    pic(
                        &p,
                        image_rect(dest, self.gpu.views.aspect()),
                        self.gpu.views.ids[id],
                    );
                }
                let info = Rect::from_min_max(right.min + vec2(0., top_h + 12.), right.max);
                let mut summary = panel(ui, info, "meter-output");
                show_stats(&mut summary, perf, now);
            });
        if exit {
            perf.open = false;
            perf.active = None;
            self.previous_output = None;
            self.dirty = true;
            self.fps = 0.;
        }
        if !running && perf.active.is_some() || exit || perf.preview {
            ctx.request_repaint();
        }
        if use_quality {
            let target = perf.quality;
            self.apply_quality(target);
        }
    }
}

fn show_stats(ui: &mut Ui, state: &mut Profile, now: Instant) {
    let selected = state
        .selected
        .unwrap_or(state.results.len().saturating_sub(1));
    let latest = state.results.get(selected);
    let rate = QUALITY[state.quality].3 as f64;
    let mut elapsed = 0.;
    let mut reference = rate;
    let gaps: &[f64] = if let Some(run) = &state.active {
        elapsed = run.seconds(now);
        &run.intervals
    } else if let Some(data) = latest {
        elapsed = data.seconds;
        reference = data.target_fps as f64;
        &data.gaps_ms
    } else {
        &[]
    };
    let (_, fps, median, p95) = stats(gaps);
    let worst = gaps.iter().copied().fold(0., f64::max);
    let msg = if let Some(t) = &state.active {
        if t.first.is_none() {
            "预热中".to_owned()
        } else {
            format!("巡检中    {:.1} / {} 秒", elapsed, state.seconds)
        }
    } else if let Some(run) = latest {
        format!(
            "测试记录    {}  ·  {}  ·  {} 路  ·  {:.1} 秒",
            short(&run.plan, 14),
            QUALITY[run.quality].0,
            run.channels,
            elapsed
        )
    } else {
        "准备就绪    ·    开始后记录渲染帧间隔".into()
    };
    ui.horizontal(|ui| {
        title(ui, &msg);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if state.active.is_none() && latest.is_some() {
                let good = fps >= 0.94 * reference && p95 <= 1650. / reference;
                tag(
                    ui,
                    if good && worst > 3000. / reference {
                        "检测到较长帧间隔"
                    } else if good {
                        "接近目标帧率"
                    } else if latest.is_some_and(|d| d.quality == 0) {
                        "建议减少输入路数复测"
                    } else {
                        "建议降低一档复测"
                    },
                    if good && worst <= 3000. / reference {
                        MINT
                    } else {
                        AMBER
                    },
                );
            } else {
                tag(ui, format!("目标  {reference:.0} fps"), MINT);
            }
        });
    });
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.), Sense::hover());
    let p = ui.painter();
    let metrics = [
        ("平均帧率", format!("{fps:.1} fps")),
        ("帧间隔中位数", format!("{median:.1} ms")),
        ("P95 帧间隔", format!("{p95:.1} ms")),
        ("最长帧间隔", format!("{worst:.1} ms")),
        ("累计提交", format!("{}", gaps.len())),
    ];
    for (i, (label, value)) in metrics.into_iter().enumerate() {
        let at = row.min + vec2(row.width() * i as f32 / 5., 8.);
        txt(p, at, Align2::LEFT_CENTER, label, 12., SUB);
        mono(
            p,
            at + vec2(0., 25.),
            Align2::LEFT_CENTER,
            if gaps.is_empty() { "—".into() } else { value },
            19.,
            if i == 0 {
                MINT
            } else if i == 3 && worst > 1500. / reference {
                AMBER
            } else {
                TEXT
            },
        );
    }
    let h = (ui.available_height() * 0.31).clamp(42., 105.);
    let (chart, hover) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(chart, 5, BG);
    let range = chart.shrink2(vec2(10., 9.));
    let max = (2250. / reference).max(worst * 1.02);
    let y = |v: f64| range.bottom() - range.height() * (v / max).clamp(0., 1.) as f32;
    let graph = Rect::from_min_max(range.min + vec2(98., 0.), range.max);
    p.hline(
        graph.x_range(),
        y(1000. / reference),
        Stroke::new(1_f32, EDGE),
    );
    txt(
        p,
        pos2(range.left(), y(1000. / reference)),
        Align2::LEFT_CENTER,
        format!("目标 {:.1} ms", 1000. / reference),
        12.,
        SUB,
    );
    if !gaps.is_empty() {
        // Fit the complete run and retain isolated hitches when several
        // submissions map to the same display column.
        let slots = ((graph.width() / 2.).floor().max(1.) as usize).min(gaps.len());
        for j in 0..slots {
            let first = j * gaps.len() / slots;
            let end = (j + 1) * gaps.len() / slots;
            let v = gaps[first..end].iter().copied().fold(0., f64::max);
            let x = graph.left() + (j as f32 + 0.5) * graph.width() / slots as f32;
            p.vline(
                x,
                y(v)..=graph.bottom(),
                Stroke::new(1.15_f32, if v > 1500. / reference { AMBER } else { MINT }),
            );
        }
        if let Some(at) = hover.hover_pos().filter(|a| graph.contains(*a)) {
            let j =
                (((at.x - graph.left()) / graph.width() * slots as f32) as usize).min(slots - 1);
            let first = j * gaps.len() / slots;
            let end = (j + 1) * gaps.len() / slots;
            let peak = gaps[first..end].iter().copied().fold(0., f64::max);
            let ts = gaps[..first].iter().sum::<f64>() / 1000.;
            hover.on_hover_text(format!(
                "从 {ts:.2} 秒开始的 {} 次提交\n最长间隔 {peak:.2} ms",
                end - first
            ));
        }
    } else {
        txt(
            p,
            graph.center(),
            Align2::CENTER_CENTER,
            "帧间隔曲线",
            13.,
            DIM,
        );
    }
    ui.add_space(2.);
    ScrollArea::vertical()
        .id_salt("results")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if state.results.is_empty() {
                sub(
                    ui,
                    "使用同一布局、同一档位对比不同电脑。P95 表示 95% 的帧间隔不超过该数值。",
                );
            } else {
                Grid::new("results_list")
                    .num_columns(7)
                    .spacing([12., 5.])
                    .show(ui, |ui| {
                        for label in [
                            "显卡 / 接口",
                            "方案",
                            "路数",
                            "画质",
                            "时长",
                            "平均帧率",
                            "P95 间隔",
                        ] {
                            sub(ui, label);
                        }
                        ui.end_row();
                        for (i, data) in state.results.iter().enumerate().rev() {
                            let same = latest.is_some_and(|r| {
                                !r.layout.is_empty()
                                    && r.layout == data.layout
                                    && r.quality == data.quality
                                    && r.requested_seconds == data.requested_seconds
                                    && r.version == data.version
                            });
                            let board = data
                                .board
                                .replace("Intel(R) ", "")
                                .replace("(TM)", "")
                                .replace("NVIDIA GeForce ", "")
                                .replace(" GPU", "")
                                .replace("AMD Radeon ", "");
                            let detail = format!(
                                "{}\n{} / {}\n窗口 {} × {}   ·   {} 台鱼眼   ·   {} 盏灯\n{}",
                                data.board,
                                data.project,
                                data.plan,
                                data.display_px[0],
                                data.display_px[1],
                                data.fisheye,
                                data.lights,
                                if same {
                                    "与选中记录的版本、布局、画质和时长一致"
                                } else {
                                    "与选中记录的条件不同或缺少布局标记"
                                }
                            );
                            if ui
                                .selectable_label(selected == i, short(&board, 23))
                                .on_hover_text(detail)
                                .clicked()
                                && state.active.is_none()
                            {
                                state.selected = Some(i);
                            }
                            ui.label(short(&data.plan, 9));
                            ui.label(data.channels.to_string());
                            ui.label(QUALITY[data.quality].0);
                            ui.label(format!("{:.0} s", data.seconds));
                            tag(ui, format!("{:.2} fps", data.fps), MINT);
                            ui.label(format!("{:.2} ms", data.p95_ms));
                            ui.end_row();
                        }
                    });
            }
        });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn measured_intervals_exclude_warmup() {
        let now = Instant::now();
        let mut trial = Trial::new(now);
        for i in 0..=50 {
            trial.stamp(now + Duration::from_millis(i * 40), 25);
        }
        assert_eq!(trial.intervals.len(), 25);
        assert_eq!(stats(&trial.intervals), (1., 25., 40., 40.));
        assert_eq!(stats(&[10., 20., 30., 180.]).2, 25.);
        assert_eq!(stats(&[10., 20., 30., 180.]).3, 180.);
    }
}
