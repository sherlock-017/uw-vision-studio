//! Lighting is an optional review step. Drafts are isolated until explicitly copied.
use crate::{analysis::Flag, app::*, lighting::*, model::*, theme::*};
use egui::*;
use std::sync::{Arc, atomic::Ordering, mpsc};

enum Event {
    Status(String),
    Done(Box<Result<Pair, String>>),
}
pub struct Lighting {
    design: Design,
    source: Plan,
    plan: Plan,
    result: Option<Pair>,
    queue: Option<mpsc::Receiver<Event>>,
    stop: Flag,
    status: String,
    error: String,
    tab: usize,
    template: usize,
    seed_n: usize,
    maps: [Option<TextureHandle>; 2],
}
impl Drop for Lighting {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
fn color(v: f32) -> Color32 {
    if v < 0. {
        return rgb(0x4b5666);
    }
    if v < 0.25 {
        return rgb(0x803e50);
    }
    if v < 1. {
        return rgb(0xd68e49);
    }
    if v > 10. {
        return rgb(0x90a5f6);
    }
    rgb(0x35bfa6)
}
fn map_image(ctx: &Context, pair: &Pair, i: usize) -> TextureHandle {
    let w = 396;
    let h = 170;
    let mut cells = vec![f32::INFINITY; w * h];
    let mut lo = Vec2::splat(f32::MAX);
    let mut hi = Vec2::splat(f32::MIN);
    for &[x, y, _, _] in &pair.map {
        lo = lo.min(vec2(x, y));
        hi = hi.max(vec2(x, y));
    }
    let dim = vec2(w as f32, h as f32);
    let scale = (dim / (hi - lo).max(Vec2::splat(1e-5))).min_elem() * 0.92;
    let marker = if pair.map.len() > 15000 { 2 } else { 3 };
    for row in &pair.map {
        let v = (vec2(row[0], row[1]) - (lo + hi) * 0.5) * scale + dim * 0.5;
        let value = row[2 + i] / pair.config.lux;
        for x in (v.x as usize).saturating_sub(marker)..(v.x as usize + marker + 1).min(w) {
            for y in (v.y as usize).saturating_sub(marker)..(v.y as usize + marker + 1).min(h) {
                let cell = &mut cells[y * w + x];
                if value >= 0. {
                    if *cell < 0. || value < *cell {
                        *cell = value;
                    }
                } else if !cell.is_finite() {
                    *cell = -1.;
                }
            }
        }
    }
    let mut img = ColorImage::filled([w, h], BAR);
    for (px, v) in img.pixels.iter_mut().zip(cells) {
        if v.is_finite() {
            *px = color(v);
        }
    }
    ctx.load_texture(format!("illumination-{i}"), img, TextureOptions::LINEAR)
}
fn input(ui: &mut Ui, title: &str, value: &mut f32, unit: &str, max: f32, min: f32, rate: f64) {
    ui.horizontal(|ui| {
        ui.label(title);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_sized(
                [108., 28.],
                DragValue::new(value)
                    .range(min..=max)
                    .speed(rate)
                    .suffix(unit),
            );
        });
    });
}
impl Lighting {
    pub fn open(app: &Studio) -> Self {
        let mut p = app.state.plan().clone();
        p.scenario = app.state.project().base().scenario.clone();
        let cfg = p.scenario.illumination.clone().unwrap_or_else(|| Design {
            extinction: (3. / app.ocean.range.max(0.6)).min(5.),
            budget: p.scenario.rules.watt_max.unwrap_or(0.) as f32,
            domain: if p.scenario.rules.zone.is_some() {
                1
            } else {
                0
            },
            ..Default::default()
        });
        Self {
            design: cfg,
            source: p.clone(),
            plan: p,
            result: None,
            queue: None,
            stop: Flag::default(),
            status: String::new(),
            error: String::new(),
            tab: 0,
            template: 0,
            seed_n: 8,
            maps: Default::default(),
        }
    }
    pub(crate) fn launch(&mut self, app: &Studio, search: bool) {
        let (tx, rx) = mpsc::channel();
        let stop = Flag::default();
        self.stop = stop.clone();
        self.queue = Some(rx);
        self.status = "读取灯位".into();
        self.error.clear();
        let p = self.plan.clone();
        let cfg = self.design.clone();
        let mesh = app.hull.clone();
        let size = app.state.project().robot.scale();
        std::thread::spawn(move || {
            let h = Arc::new(crate::spatial::Bvh::new(&mesh));
            let res = calculate(h, &p, size, &cfg, search, &stop, &|m| {
                let _ = tx.send(Event::Status(m));
            });
            let _ = tx.send(Event::Done(Box::new(res.map_err(|e| e.to_string()))));
        });
    }
    pub(crate) fn poll(&mut self) {
        if let Some(rx) = &self.queue {
            loop {
                match rx.try_recv() {
                    Ok(Event::Status(t)) => self.status = t,
                    Ok(Event::Done(output)) => {
                        self.queue = None;
                        self.status.clear();
                        match *output {
                            Ok(pair) => {
                                self.tab = 0;
                                self.result = Some(pair);
                                self.maps = Default::default();
                            }
                            Err(e) => {
                                self.error = e;
                            }
                        }
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        self.queue = None;
                        self.error = "计算线程提前退出".into();
                        break;
                    }
                }
            }
        }
    }
    pub(crate) fn ready(&self) -> bool {
        self.queue.is_none()
    }
    pub(crate) fn validated(&self) -> bool {
        self.result.is_some() && self.error.is_empty() && self.ready()
    }
    fn settings(&mut self, ui: &mut Ui, app: &Studio) {
        let d = &mut self.design;
        title(ui, "作业条件");
        ComboBox::from_id_salt("light-domain")
            .width(ui.available_width())
            .selected_text(AREAS[d.domain])
            .show_ui(ui, |ui| {
                for (v, t) in AREAS.iter().enumerate() {
                    ui.add_enabled_ui(v != 1 || self.plan.scenario.rules.zone.is_some(), |ui| {
                        ui.selectable_value(&mut d.domain, v, *t);
                    });
                }
            });
        input(ui, "达标照度", &mut d.lux, " lx", 1e6, 0.1, 1.);
        input(ui, "消光系数", &mut d.extinction, " /m", 5., 0., 0.01);
        input(ui, "功耗上限", &mut d.budget, " W", 100000., 0., 1.);
        if self.plan.scenario.rules.watt_max.is_some() {
            sub(
                ui,
                format!("含工程约束，上限 {:.1} W", d.effective(&self.plan)),
            );
        } else {
            sub(ui, "功耗上限为 0 时不额外限制。");
        }
        line(ui);
        title(ui, "允许调整");
        input(ui, "灯位移动", &mut d.travel, " mm", 500., 0., 5.);
        input(ui, "调角范围", &mut d.degrees, "°", 90., 0., 1.);
        ui.checkbox(&mut d.dim, "允许独立调光");
        let bar = pad_row(ui, 30.);
        if let Some(i) = segment(
            ui,
            bar,
            "lamp-priority",
            &["覆盖", "省电", "抑制亮雾"],
            d.priority,
        ) {
            d.priority = i;
        }
        ui.collapsing(
            format!("锁定灯位与亮度   ·   {} 盏", d.lock.len()),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    for l in &self.plan.lamps {
                        let mut lock = d.lock.contains(&l.id);
                        if ui.checkbox(&mut lock, &l.id).changed() {
                            if lock {
                                d.lock.push(l.id.clone());
                            } else {
                                d.lock.retain(|id| *id != l.id);
                            }
                        }
                    }
                });
            },
        );
        line(ui);
        egui::CollapsingHeader::new("从设备库补充灯位")
            .default_open(self.plan.lamps.is_empty())
            .show(ui, |ui| {
                let lights = &app.state.library.lights;
                if lights.is_empty() {
                    sub(ui, "设备库中暂无可用补光灯");
                    return;
                }
                self.template = self.template.min(lights.len() - 1);
                ComboBox::from_id_salt("seed-lamp")
                    .width(ui.available_width())
                    .selected_text(short(&lights[self.template].name, 21))
                    .show_ui(ui, |ui| {
                        for (i, l) in lights.iter().enumerate() {
                            ui.selectable_value(&mut self.template, i, &l.name);
                        }
                    });
                ui.add(
                    DragValue::new(&mut self.seed_n)
                        .range(1..=32)
                        .prefix("计划新增 ")
                        .suffix(" 盏"),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button("生成预布置").clicked() {
                        let count = seed(
                            &mut self.plan,
                            Arc::new(crate::spatial::Bvh::new(&app.hull)),
                            app.state.project().robot.scale(),
                            &lights[self.template],
                            self.seed_n,
                        );
                        self.result = None;
                        self.error.clear();
                        self.status = format!("实际新增 {count} 盏，已跳过干涉点");
                    }
                    if ui.button("重置灯组").clicked() {
                        self.plan = self.source.clone();
                        self.result = None;
                        self.status.clear();
                        self.error.clear();
                        d.lock
                            .retain(|id| self.plan.lamps.iter().any(|l| &l.id == id));
                    }
                });
            });
    }
    fn overview(&mut self, ui: &mut Ui) {
        let Some(pair) = self.result.as_ref() else {
            ui.add_space(10.);
            title(ui, "相机与灯组联合复核");
            sub(
                ui,
                "估算当前灯组，或搜索合适的朝向、位置和亮度。两组结果使用相同水体点，以全装配状态检查遮挡。",
            );
            ui.add_space(8.);
            let w = ui.available_width();
            let head = pad_row(ui, 26.);
            for (j, t) in ["灯号", "灯位", "光通量", "开角", "输出", "功耗"]
                .iter()
                .enumerate()
            {
                txt(
                    ui.painter(),
                    head.left_center() + vec2(w * [0., 0.12, 0.39, 0.58, 0.70, 0.83][j], 0.),
                    Align2::LEFT_CENTER,
                    t,
                    12.,
                    SUB,
                );
            }
            for l in &self.plan.lamps {
                let r = pad_row(ui, 27.);
                for (j, t) in [
                    l.id.clone(),
                    short(&l.label, 9),
                    format!("{:.0} lm", l.light.lumen),
                    format!("{}°", l.light.beam),
                    format!("{:.0}%", 100. * l.power),
                    format!("{:.1} W", l.power * l.light.watts),
                ]
                .iter()
                .enumerate()
                {
                    txt(
                        ui.painter(),
                        r.left_center() + vec2(w * [0., 0.12, 0.39, 0.58, 0.70, 0.83][j], 0.),
                        Align2::LEFT_CENTER,
                        t,
                        12.5,
                        TEXT,
                    );
                }
            }
            return;
        };
        let tab = pad_row(ui, 34.);
        if let Some(i) = segment(
            ui,
            tab,
            "light-results",
            &["照度对照", "灯位与调光", "复核与模型"],
            self.tab,
        ) {
            self.tab = i;
        }
        tag(
            ui,
            &pair.note,
            if !pair.after.target || !pair.after.blocked.is_empty() {
                AMBER
            } else {
                MINT
            },
        );
        if self.tab == 0 {
            let h = (ui.available_width() * 0.20).clamp(110., 180.);
            let context = ui.ctx().clone();
            ui.columns(2, |c| {
                for (i, col) in c.iter_mut().enumerate() {
                    let m = if i == 0 { &pair.before } else { &pair.after };
                    let image = self.maps[i].get_or_insert_with(|| map_image(&context, pair, i));
                    let caption = if i == 0 { "调整前" } else { "候选灯组" };
                    col.label(
                        RichText::new(format!(
                            "{caption}   {:.1}%  ·  {:.1} W",
                            m.joint(),
                            m.watts
                        ))
                        .size(15.)
                        .color(if i == 0 { BLUE } else { MINT }),
                    );
                    let b = pad_row(col, h);
                    pic(col.painter(), b, image.id());
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (v, t) in [
                    (-1., "不可见"),
                    (0., "< ¼ 目标"),
                    (0.7, "不足"),
                    (2., "达标"),
                    (12., "> 10 倍"),
                ] {
                    let (r, _) = ui.allocate_exact_size(vec2(10., 10.), Sense::hover());
                    ui.painter().rect_filled(r, 2, color(v));
                    ui.label(t);
                }
            });
            sub(
                ui,
                if matches!(pair.config.domain, 3 | 4) {
                    "横向为方位角，纵向为相对高度。颜色取邻域最低可见照度。"
                } else {
                    "俯视投影，上方左舷，右侧机首。多层重合处取邻域最低可见照度。"
                },
            );
            let m = &pair.before;
            let n = &pair.after;
            for (label, x, y, unit) in [
                ("可见且照度达标", m.joint(), n.joint(), "%"),
                ("照度达标", m.rate(m.covered), n.rate(n.covered), "%"),
                ("相机可见", m.rate(m.visible), n.rate(n.visible), "%"),
                ("照度 P10", m.p10, n.p10, " lx"),
                ("照度中位数", m.median, n.median, " lx"),
                ("照度 P90", m.p90, n.p90, " lx"),
                ("超过目标十倍", m.rate(m.excess), n.rate(n.excess), "%"),
                ("近镜亮雾指数", m.haze, n.haze, ""),
                ("近场几何盲区", m.near as f32, n.near as f32, "%"),
                ("折算总功耗", m.watts, n.watts, " W"),
            ] {
                let b = pad_row(ui, 23.);
                for (v, t) in [
                    label.to_owned(),
                    format!("{x:.2}{unit}"),
                    format!("{y:.2}{unit}"),
                    format!("{:+.2}", y - x),
                ]
                .iter()
                .enumerate()
                {
                    txt(
                        ui.painter(),
                        b.left_center() + vec2(b.width() * [0., 0.34, 0.58, 0.82][v], 0.),
                        Align2::LEFT_CENTER,
                        t,
                        12.5,
                        if v == 2 { MINT } else { TEXT },
                    );
                }
            }
        } else if self.tab == 1 {
            sub(ui, "坐标取出光面中心，位置为 mm，偏航、下俯为度。");
            for (x, l) in pair.base.lamps.iter().zip(&pair.candidate.lamps) {
                let pos = l.pose.xyz;
                let a = l.pose.angles;
                let t = format!(
                    "{}   {}    {:.0}% → {:.0}%    {:.1} W",
                    x.id,
                    short(&x.label, 10),
                    x.power * 100.,
                    l.power * 100.,
                    l.power * l.light.watts
                );
                tag(ui, t, if l == x { SUB } else { MINT });
                sub(
                    ui,
                    format!(
                        "X {:.1}   Y {:.1}   Z {:.1}      偏航 {:.1}   下俯 {:.1}   移动 {:.1} mm",
                        pos[0],
                        pos[1],
                        pos[2],
                        a[0],
                        a[1],
                        l.pose.pos().distance(x.pose.pos()) * 1000.
                    ),
                );
            }
        } else {
            for (i, m) in [&pair.before, &pair.after].into_iter().enumerate() {
                tag(
                    ui,
                    format!(
                        "{}  ·  目标面{}   {} 项提示",
                        ["原灯组", "候选灯组"][i],
                        if m.target { "通过" } else { "存在漏点" },
                        m.blocked.len()
                    ),
                    if m.target && m.blocked.is_empty() {
                        MINT
                    } else {
                        AMBER
                    },
                );
                for t in &m.blocked {
                    ui.label(t);
                }
            }
            sub(
                ui,
                format!(
                    "{} 个共同水体点，取样间隔 {}。对照组和候选组分别抽取 {} / {} 条可见视线计算亮雾指数。",
                    pair.before.n, pair.stride, pair.before.sampled_paths, pair.after.sampled_paths
                ),
            );
            sub(
                ui,
                "按设备标称开角作为光束边界。角分布与归一化余弦差的 0.65 次方成正比，总光通量归一，按调光线性缩放。逐点计算光强除以距离平方与指数消光，计入壳体和其他设备遮挡。",
            );
            sub(
                ui,
                "海底面使用入射角余弦，其余位置取垂直于来光的参考照度。未叠加日光和反射。多灯相加仅为设计估算，需用实测配光、光谱及浊度校正。",
            );
            sub(
                ui,
                "亮雾指数取最近可见相机前 1 m 内三个点的照度饱和比例均值，乘沿程消光损失和 100。仅供同水体下比较，不表示真实后向散射率。",
            );
            sub(
                ui,
                "按灯逐个比较有限方向、切向移位和调光组合。锁定灯不变。确认安装前还需检查支架、出线、防水舱和冷却能力。",
            );
        }
    }

    fn draw(&mut self, ctx: &Context, app: &mut Studio) -> bool {
        self.poll();
        let mut close = false;
        let busy = !self.ready();
        if busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(90));
        }
        let width = (ctx.content_rect().width() - 90.).clamp(800., 1088.);
        let height = (ctx.content_rect().height() - 90.).clamp(416., 740.);
        let modal = Modal::new(Id::new("light-study"))
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(18.)
                    .corner_radius(11.)
                    .stroke(Stroke::new(1_f32, EDGE)),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                let head = pad_row(ui, 39.);
                strong(
                    ui.painter(),
                    head.left_center(),
                    Align2::LEFT_CENTER,
                    "补光设计",
                    18.,
                    TEXT,
                );
                txt(
                    ui.painter(),
                    head.left_center() + vec2(116., 0.),
                    Align2::LEFT_CENTER,
                    format!(
                        "{}  ·  {} 台环视  /  {} 盏灯   ·   直射光估算",
                        short(&app.state.project().robot.name, 20),
                        self.plan.count(),
                        self.plan.lamps.len()
                    ),
                    13.,
                    SUB,
                );
                if command(
                    ui,
                    rect(head.right() - 34., head.top(), 34., 32.),
                    "light-close",
                    Some(Icon::Close),
                    "",
                    Tone::Quiet,
                )
                .clicked()
                {
                    close = true;
                }
                let pane = pad_row(ui, height - 110.);
                let area = rect(pane.left(), pane.top(), 288., pane.height());
                plate(ui.painter(), area, BAR);
                let right = Rect::from_min_max(pos2(area.right() + 18., area.top()), pane.max);
                let mut body = child(ui, area.shrink(12.), "lamp-controls");
                ScrollArea::vertical()
                    .id_salt("lamp-inputs")
                    .show(&mut body, |u| {
                        u.add_enabled_ui(!busy, |u| self.settings(u, app));
                    });
                let mut body = child(ui, right, "light-show");
                ScrollArea::vertical()
                    .id_salt(("lamp-table", self.tab))
                    .auto_shrink([false, false])
                    .show(&mut body, |u| self.overview(u));
                let foot = pad_row(ui, 21.);
                let current = self
                    .result
                    .as_ref()
                    .is_some_and(|pair| pair.config == self.design && pair.base == self.plan);
                let mismatch = self.result.is_some() && !current;
                let hint = if !self.error.is_empty() {
                    &self.error
                } else if !self.status.is_empty() {
                    &self.status
                } else if mismatch {
                    "参数已修改，表中为上次结果，请重新计算。"
                } else {
                    "仅用于布局比较，需实测配光和水体参数。调角可通过调整支架实现。"
                };
                fit_text(
                    ui.painter(),
                    foot,
                    hint,
                    FontId::proportional(12.5),
                    if !self.error.is_empty() || mismatch {
                        AMBER
                    } else {
                        SUB
                    },
                );
                let bar = pad_row(ui, 34.);
                if busy {
                    ui.painter()
                        .rect_filled(rect(bar.left(), bar.top() + 9., 3., 16.), 1, BLUE);
                    if command(
                        ui,
                        rect(bar.right() - 112., bar.top(), 112., 34.),
                        "light-stop",
                        Some(Icon::Stop),
                        "取消计算",
                        Tone::Secondary,
                    )
                    .clicked()
                    {
                        self.stop.store(true, Ordering::Relaxed);
                    }
                } else {
                    if command(
                        ui,
                        rect(bar.left(), bar.top(), 130., 34.),
                        "light-check",
                        None,
                        "估算当前灯组",
                        Tone::Secondary,
                    )
                    .clicked()
                    {
                        self.launch(app, false);
                    }
                    if command(
                        ui,
                        rect(bar.left() + 140., bar.top(), 148., 34.),
                        "light-solve",
                        Some(Icon::Spark),
                        "优化灯组",
                        Tone::Primary,
                    )
                    .clicked()
                    {
                        self.launch(app, true);
                    }
                    if let Some(pair) = self.result.as_ref()
                        && current
                        && self.ready()
                    {
                        let bar_right = rect(bar.right() - 181., bar.top(), 181., 34.);
                        let unsafe_plan = (!pair.after.target && pair.before.target)
                            || pair
                                .after
                                .blocked
                                .iter()
                                .any(|x| !pair.before.blocked.contains(x))
                            || pair.after.watts > self.design.effective(&pair.base) + 0.01;
                        if unsafe_plan {
                            txt(
                                ui.painter(),
                                bar_right.right_center(),
                                Align2::RIGHT_CENTER,
                                "超预算或新增冲突，请先调整",
                                12.5,
                                AMBER,
                            );
                        } else if command(
                            ui,
                            bar_right,
                            "light-use",
                            Some(Icon::Copy),
                            if pair.unchanged {
                                "另存当前估算方案"
                            } else {
                                "另存优化方案"
                            },
                            Tone::Secondary,
                        )
                        .clicked()
                        {
                            let proj = app.state.project_mut();
                            if proj.plans.len() >= 100 {
                                self.error = "工程最多保存 100 个方案".into();
                            } else {
                                let mut plan = pair.candidate.clone();
                                plan.name = proj.unique_name(&format!(
                                    "{}  ·  补光 {} 盏",
                                    crate::workflow::task_name(plan.scenario.settings.task),
                                    plan.lamps.len()
                                ));
                                let k = proj.plans.len();
                                proj.plans.push(plan);
                                proj.activate(k);
                                app.changed_plan();
                                app.switch(Page::Layout);
                                app.editor = EditType::Light(0);
                                app.flow.light_tab = true;
                                app.flow.request_review = true;
                                app.note("已另存灯光方案，保留原布局");
                                close = true;
                            }
                        }
                    }
                }
            });
        close || modal.should_close()
    }
}
impl Studio {
    pub fn open_lighting(&mut self) {
        let mut light = Lighting::open(self);
        if !light.plan.lamps.is_empty() {
            light.launch(self, false);
        }
        self.lighting = Some(light);
    }
    pub fn lighting_dialog(&mut self, ctx: &Context) {
        if let Some(mut lighting) = self.lighting.take()
            && !lighting.draw(ctx, self)
        {
            self.lighting = Some(lighting);
        }
    }
}
