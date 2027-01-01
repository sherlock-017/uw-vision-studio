//! Keep qualification and diagnosis in reach of the same candidate table.
use crate::{analysis::*, app::*, model::*, risk::*, theme::*};
use bevy_math::Vec3;
use egui::*;
use std::sync::{atomic::Ordering, mpsc};

fn limit(ui: &mut Ui, title: &str, value: &mut Option<f64>, start: f64, unit: &str) {
    let mut on = value.is_some();
    ui.horizontal(|ui| {
        let r = ui.checkbox(&mut on, title);
        crate::shots::track(("gate", title), r.interact_rect);
        if r.changed() {
            *value = on.then_some(start);
        }
        if let Some(v) = value {
            let max = if unit == "%" { 100. } else { 100000. };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_sized(
                    [90., 28.],
                    DragValue::new(v)
                        .fixed_decimals(1)
                        .speed(0.1)
                        .range(0.0..=max)
                        .suffix(unit),
                );
            });
        }
    });
}
pub(crate) fn xyz(ui: &mut Ui, t: &str, a: &mut [f32; 3], positive: bool) {
    sub(ui, t);
    ui.columns(3, |c| {
        for (i, (u, v)) in c.iter_mut().zip(a.iter_mut()).enumerate() {
            let labels = if positive {
                ["长 ", "宽 ", "高 "]
            } else {
                ["X ", "Y ", "Z "]
            };
            u.add_sized(
                [u.available_width(), 29.],
                DragValue::new(v)
                    .speed(2.)
                    .prefix(labels[i])
                    .range(if positive {
                        1.0..=100000.
                    } else {
                        -200000.0..=200000.
                    }),
            );
        }
    });
}
pub fn rules(ui: &mut Ui, cfg: &mut Scenario, size: Vec3) {
    let r = &mut cfg.rules;
    let mut set = r.zone.is_some();
    ui.add_space(4.);
    let a = ui.checkbox(&mut set, "指定重点作业区");
    crate::shots::track("zone-enable", a.interact_rect);
    if a.changed() {
        r.zone = set.then(|| Region {
            center: [size.x * 500. + 300., 0., -60.],
            ..Default::default()
        });
        r.zone_max = set.then_some(5.);
    }
    if let Some(z) = &mut r.zone {
        ui.horizontal_wrapped(|ui| {
            for (i, l) in ["机首", "机尾", "左舷", "右舷", "机腹"]
                .into_iter()
                .enumerate()
            {
                if ui.button(l).clicked() {
                    let d = if i % 2 == 0 { 1. } else { -1. };
                    let (center, extent) = match i {
                        0 | 1 => ([(size.x * 500. + 300.) * d, 0., -60.], [400., 1100., 600.]),
                        2 | 3 => (
                            [0., (size.y * 500. + 280.) * d, -60.],
                            [size.x * 1000., 400., 500.],
                        ),
                        _ => (
                            [0., 0., -size.z * 500. - 320.],
                            [size.x * 1000., size.y * 1200., 350.],
                        ),
                    };
                    *z = Region {
                        center,
                        size: extent,
                    };
                }
            }
        });
        xyz(
            ui,
            "中心 / mm   ·   X 前   Y 左   Z 上",
            &mut z.center,
            false,
        );
        xyz(ui, "尺寸 / mm", &mut z.size, true);
        limit(ui, "区内盲区上限", &mut r.zone_max, 5., "%");
        sub(
            ui,
            "按近场步长独立取样，可超出距壳范围。上限设为 0% 时纳入必达搜索。",
        );
    }
    egui::CollapsingHeader::new(format!("安装避让    ·    禁装区 {} 个", r.forbidden.len()))
        .id_salt("exclusions")
        .show(ui, |ui| {
            exclusions(ui, r);
        });
    let n = [
        r.dual_min,
        r.inner_max,
        r.worst_max,
        r.light_min,
        r.kg_max,
        r.watt_max,
    ]
    .into_iter()
    .flatten()
    .count();
    egui::CollapsingHeader::new(format!("候选筛选条件    ·    已启用 {n} 项")).id_salt("gates").show(ui,|ui|{
        limit(ui,"贴壳 10 cm 盲区上限",&mut r.inner_max,25.,"%");
        limit(ui,"双路及以上覆盖下限",&mut r.dual_min,60.,"%");
        limit(ui,"最不利单路中断后盲区上限",&mut r.worst_max,10.,"%");
        limit(ui,"可见且直射补光可达下限",&mut r.light_min,60.,"%");
        limit(ui,"相机总质量上限（含主视）",&mut r.kg_max,35.," kg");
        limit(ui,"补光灯功耗上限（按调光折算）",&mut r.watt_max,200.," W");
        sub(ui,"仅在复核通过的候选中推荐。盲区达标优先取台数少的方案，均衡同时计入重量与功耗，冗余优先降低最坏断流损失。");
    });
}
pub fn exclusions(ui: &mut Ui, r: &mut Rules) {
    let mut on = r.reserve.is_some();
    if ui.checkbox(&mut on, "预留后端接头与直线出线空间").changed() {
        r.reserve = on.then_some([60., 16.]);
    }
    if let Some(x) = r.reserve.as_mut() {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                DragValue::new(&mut x[0])
                    .prefix("长度 ")
                    .suffix(" mm")
                    .range(1.0..=2000.),
            );
            ui.add(
                DragValue::new(&mut x[1])
                    .prefix("直径 ")
                    .suffix(" mm")
                    .range(1.0..=500.),
            );
        });
        sub(
            ui,
            "所有设备后端沿轴线反向预留。仅检查设备、出线段和禁装区间的干涉，弯折及机内走线需另验。",
        );
    }
    let mut drop = None;
    for (i, z) in r.forbidden.iter_mut().enumerate() {
        ui.push_id(("exclusion", i), |ui| {
            ui.horizontal(|ui| {
                tag(ui, format!("禁装区 {}", i + 1), RED);
                if ui.button("移除").clicked() {
                    drop = Some(i);
                }
            });
            xyz(
                ui,
                "中心 / mm   ·   X 前   Y 左   Z 上",
                &mut z.center,
                false,
            );
            xyz(ui, "尺寸 / mm", &mut z.size, true);
        });
    }
    if let Some(i) = drop {
        r.forbidden.remove(i);
    }
    if ui
        .add_enabled(r.forbidden.len() < 32, Button::new("＋  添加禁装区"))
        .clicked()
    {
        r.forbidden.push(Region {
            center: [0., 0., 0.],
            size: [300., 800., 500.],
        });
    }
    sub(
        ui,
        "用长方体标出螺旋桨、开口或维护空间。红框参与整机复核，自动搜索也会避让。",
    );
}
pub fn box_lines(p: &Painter, dst: Rect, eye: Optical, z: Region, c: Color32) {
    let center = Vec3::from(z.center) * 0.001;
    let sz = Vec3::from(z.size) * 0.0005;
    let pts: [Option<Pos2>; 8] = std::array::from_fn(|i| {
        let xyz = Vec3::from_array(std::array::from_fn(|a| {
            if i & (1 << a) != 0 { 1. } else { -1. }
        }));
        crate::editor::projected(eye, dst, center + sz * xyz)
    });
    for i in 0..8 {
        for mask in [1, 2, 4] {
            if i & mask == 0
                && let (Some(a), Some(b)) = (pts[i], pts[i | mask])
            {
                p.line_segment([a, b], Stroke::new(1.8_f32, c));
            }
        }
    }
    if let Some(m) = crate::editor::projected(eye, dst, center) {
        p.circle_filled(m, 3.5, c);
        txt(
            p,
            m - vec2(0., 8.),
            Align2::CENTER_BOTTOM,
            if c == RED { "禁装区" } else { "作业区" },
            12.5,
            c,
        );
    }
}

#[derive(Default)]
pub struct Review {
    tab: usize,
    test: Option<mpsc::Receiver<Result<Vec<Trial>, String>>>,
    cancel: Flag,
    results: Vec<Trial>,
    error: String,
    fov: f32,
    inset: f32,
}
impl Drop for Review {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
struct Trial {
    name: String,
    step: f32,
    blind: f64,
    inner: Option<f64>,
    dual: f64,
    misses: usize,
    issues: usize,
}
enum Action {
    Close,
    Point(Vec3),
    Device(usize),
    Fail(usize),
    Pick(usize),
    Setup,
}
fn rate(x: Option<f64>) -> String {
    x.map_or("—".to_owned(), |v| format!("{v:.2}%"))
}
fn pct(x: f64) -> String {
    rate(Some(x))
}
fn textcol(ui: &Ui, r: Rect, x: f32, v: impl ToString, c: Color32) {
    txt(
        ui.painter(),
        pos2(r.left() + x * r.width(), r.center().y),
        Align2::LEFT_CENTER,
        v,
        13.,
        c,
    );
}
fn header(ui: &mut Ui, cols: &[(f32, &str)]) {
    let b = pad_row(ui, 30.);
    ui.painter().rect_filled(b, 4, BAR);
    for (x, t) in cols {
        textcol(ui, b, *x, t, DIM);
    }
}
fn metrics(ui: &mut Ui, s: &Score, r: &Risk) {
    let row = pad_row(ui, 74.);
    let cols = [
        ("近场盲区", pct(s.blind() * 100.), TEXT),
        ("贴壳盲区", rate(r.layers[0].pct()), AMBER),
        ("最坏断流后", pct(r.outage_pct(s)), RED),
        ("双路及以上", pct(s.multi() * 100.), BLUE),
        (
            "可见且光达",
            pct(s.both_weight * 100. / s.total_weight.max(1.)),
            MINT,
        ),
    ];
    let w = row.width() / 5.;
    for (i, (t, x, c)) in cols.into_iter().enumerate() {
        let pt = row.min + vec2(i as f32 * w + 10., 9.);
        txt(ui.painter(), pt, Align2::LEFT_TOP, t, 12.5, SUB);
        strong(
            ui.painter(),
            pt + vec2(0., 21.),
            Align2::LEFT_TOP,
            x,
            22.,
            c,
        );
        if i > 0 {
            separator(ui.painter(), pt.x - 10., pt.y + 4., 43.);
        }
    }
}
fn bands(ui: &mut Ui, r: &Risk, s: &Settings) -> Option<Action> {
    let mut act = None;
    header(
        ui,
        &[
            (0.012, "距机壳"),
            (0.17, "盲点 / 水体点"),
            (0.39, "盲区"),
            (0.56, "双路以上"),
            (0.7, "可见且光达"),
            (0.875, "定位"),
        ],
    );
    let end = s.outer * 100.;
    for (i, b) in r.layers.iter().chain(r.zone.iter()).enumerate() {
        let lo = [0., 10., 30., 50., 0.][i];
        let hi = [10., 30., 50., end, end][i].min(end);
        if i < 4 && end <= lo {
            continue;
        }
        let row = pad_row(ui, 45.);
        let title = if i < 4 {
            format!("{lo:.0}–{hi:.0} cm")
        } else {
            "作业区".into()
        };
        textcol(ui, row, 0.012, title, if i == 4 { MINT } else { TEXT });
        textcol(ui, row, 0.17, format!("{} / {}", b.blind, b.n), SUB);
        textcol(
            ui,
            row,
            0.39,
            rate(b.pct()),
            if b.blind > 0 { AMBER } else { MINT },
        );
        if let Some(v) = b.pct() {
            fill_bar(
                ui.painter(),
                rect(
                    row.left() + row.width() * 0.39,
                    row.bottom() - 7.,
                    row.width() * 0.14,
                    3.,
                ),
                (v / 100.) as f32,
                AMBER,
            );
        }
        textcol(ui, row, 0.56, rate(b.rate(b.dual)), BLUE);
        textcol(ui, row, 0.70, rate(b.rate(b.joint)), MINT);
        if let Some(point) = b.first {
            if command(
                ui,
                rect(row.right() - 93., row.center().y - 14., 90., 28.),
                ("risk-pt", i),
                Some(Icon::Target),
                "查盲点",
                Tone::Secondary,
            )
            .clicked()
            {
                act = Some(Action::Point(point.into()));
            }
        } else {
            textcol(
                ui,
                row,
                0.875,
                if b.n == 0 { "无样点" } else { "无盲点" },
                SUB,
            );
        }
        divider(
            ui.painter(),
            rect(row.left(), row.bottom(), row.width(), 1.),
        );
    }
    ui.add_space(7.);
    sub(
        ui,
        format!(
            "各距离段互不重叠，按到机壳网格的最短距离划分。近场步长上限 {:.0} mm。作业区另行统计。",
            s.pitch * 1000.
        ),
    );
    sub(
        ui,
        "光达表示光束未被遮挡。双路覆盖仍需用原图确认拼接带的连续性。",
    );
    act
}
fn failures(ui: &mut Ui, r: &Risk, s: &Score, p: &Plan) -> Option<Action> {
    let mut act = None;
    sub(
        ui,
        "按单路信号中断的影响排序。保留实体遮挡，点击“模拟”可在同一机位验证。",
    );
    header(
        ui,
        &[
            (0.012, "相机"),
            (0.235, "可见点"),
            (0.38, "新增盲点"),
            (0.57, "中断后盲区"),
            (0.78, "操作"),
        ],
    );
    let mut loss: Vec<_> = r.outage.iter().collect();
    loss.sort_by_key(|l| std::cmp::Reverse(l.lost));
    for (i, l) in loss.iter().enumerate() {
        let Some(idx) = p
            .units
            .iter()
            .position(|u| u.id == l.id && u.enabled && !u.main)
        else {
            continue;
        };
        let row = pad_row(ui, 38.);
        let label = format!("{}   {}", l.id, short(&p.units[idx].label, 6));
        textcol(ui, row, 0.012, label, TEXT);
        textcol(ui, row, 0.235, l.seen, SUB);
        textcol(
            ui,
            row,
            0.38,
            format!("+{}", l.lost),
            if i == 0 { RED } else { AMBER },
        );
        let pct_loss = (s.counts[0] + l.lost) as f64 * 100. / s.samples as f64;
        textcol(ui, row, 0.57, pct(pct_loss), TEXT);
        fill_bar(
            ui.painter(),
            rect(
                row.left() + row.width() * 0.38,
                row.bottom() - 7.,
                row.width() * 0.15,
                3.,
            ),
            l.lost as f32 / loss[0].lost.max(1) as f32,
            if i == 0 { RED } else { AMBER },
        );
        for j in 0..2 {
            if command(
                ui,
                rect(
                    row.right() - 158. + j as f32 * 79.,
                    row.center().y - 14.,
                    72.,
                    28.,
                ),
                ("risk-loss", i, j),
                None,
                ["机位", "模拟"][j],
                Tone::Secondary,
            )
            .clicked()
            {
                act = Some(if j == 0 {
                    Action::Device(idx)
                } else {
                    Action::Fail(idx)
                });
            }
        }
    }
    act
}
fn matrix(ui: &mut Ui, r: &Risk) {
    let n = r.outage.len();
    if n == 0 {
        sub(ui, "当前未启用环视相机。");
        return;
    }
    sub(
        ui,
        "色深表示两台相机共同可见的样点占该行相机可见点的比例。对角线显示自己。",
    );
    let w = ((ui.available_width() - 60.) / n as f32).clamp(46., 80.);
    ScrollArea::horizontal().id_salt("overlap").show(ui, |ui| {
        let (b, _) = ui.allocate_exact_size(
            vec2(56. + w * n as f32, (n + 1) as f32 * 31.),
            Sense::hover(),
        );
        for (i, unit) in r.outage.iter().enumerate() {
            let a = pos2(b.left() + 56. + (i as f32 + 0.5) * w, b.top() + 15.);
            txt(ui.painter(), a, Align2::CENTER_CENTER, &unit.id, 12., SUB);
            let y = b.top() + 46. + i as f32 * 31.;
            txt(
                ui.painter(),
                pos2(b.left() + 5., y),
                Align2::LEFT_CENTER,
                &unit.id,
                12.,
                SUB,
            );
            for (k, m) in r.outage.iter().enumerate() {
                let cell = Rect::from_center_size(
                    pos2(b.left() + 56. + (k as f32 + 0.5) * w, y),
                    vec2(w - 3., 28.),
                );
                let count = r.pairs.get(i * n + k).copied().unwrap_or(0);
                let frac = count as f32 / unit.seen.max(1) as f32;
                let c = if i == k {
                    RAISED
                } else {
                    Color32::from_rgb(26, (37. + frac * 100.) as u8, (50. + frac * 135.) as u8)
                };
                ui.painter().rect_filled(cell, 3, c);
                let label = if i == k || unit.seen == 0 {
                    "—".into()
                } else if count > 0 && frac < 0.005 {
                    "<1%".into()
                } else {
                    format!("{:.0}%", frac * 100.)
                };
                mono(
                    ui.painter(),
                    cell.center(),
                    Align2::CENTER_CENTER,
                    label,
                    12.,
                    if count > 0 { TEXT } else { DIM },
                );
                if i != k {
                    ui.interact(cell, ui.id().with((i, k)), Sense::hover())
                        .on_hover_text(format!(
                            "{} 与 {} 共有 {count} 点，{} 可见 {} 点",
                            unit.id, m.id, unit.id, unit.seen
                        ));
                }
            }
        }
    });
}

fn alternatives(ui: &mut Ui, pr: &Project) -> Option<Action> {
    let study = pr.study()?;
    let cfg = &pr.base().scenario;
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        for g in [0, 3, 4] {
            let mut c = cfg.clone();
            c.goal = g;
            let which = study.best(&c);
            let choice = if study.keep_source(&c) {
                "保留原方案".into()
            } else {
                which.map_or("未达标".into(), |i| {
                    format!("{} 台", study.output.rows[i].plan.count())
                })
            };
            tag(
                ui,
                format!("{}   {choice}", GOALS[g]),
                if cfg.goal == g { BLUE } else { SUB },
            );
        }
    });
    header(
        ui,
        &[
            (0.01, "环视"),
            (0.1, "近场盲区"),
            (0.23, "贴壳"),
            (0.34, "最坏断流"),
            (0.48, "双路"),
            (0.59, "可见且光达"),
            (0.75, "重量"),
            (0.87, "要求"),
        ],
    );
    for (i, row) in study.output.rows.iter().enumerate() {
        let b = pad_row(ui, 36.);
        let hit = hit(ui, b, ("risk-alt", i));
        if hit.hovered() || pr.selection() == Some(i) {
            ui.painter().rect_filled(
                b,
                4,
                if pr.selection() == Some(i) {
                    BLUE_BG
                } else {
                    HOVER
                },
            );
        }
        let s = &row.near;
        let r = s.risk.as_deref();
        textcol(ui, b, 0.01, format!("{} 台", row.plan.count()), TEXT);
        textcol(ui, b, 0.10, pct(s.blind() * 100.), TEXT);
        textcol(ui, b, 0.23, rate(r.and_then(|a| a.layers[0].pct())), SUB);
        textcol(ui, b, 0.34, rate(r.map(|a| a.outage_pct(s))), AMBER);
        textcol(ui, b, 0.48, pct(s.multi() * 100.), BLUE);
        textcol(
            ui,
            b,
            0.59,
            pct(s.both_weight * 100. / s.total_weight.max(1.)),
            MINT,
        );
        textcol(ui, b, 0.75, format!("{:.1} kg", mass(&row.plan)), SUB);
        let reject = cfg.rejection(&row.plan, s);
        textcol(
            ui,
            b,
            0.87,
            if reject.is_some() {
                "未通过"
            } else {
                "通过"
            },
            if reject.is_some() { AMBER } else { MINT },
        );
        if hit
            .on_hover_text(reject.unwrap_or("查看此布局".into()))
            .clicked()
        {
            act = Some(Action::Pick(i));
        }
    }
    sub(
        ui,
        "点击一行查看机位。“贴壳”取前 10 cm。候选中缺少分层数据时，请重新分析。",
    );
    ui.collapsing("推荐规则与权重",|ui|{
        sub(ui,"先按目标面及选中的约束筛选。台数最少、盲区最小忽略全局盲区阈值。其余三类使用该阈值。各率以百分点计，分值越低越优。");
        sub(ui,"共同项 = 盲区 + 0.22 × 贴壳盲区 + 0.6 × 作业区盲区 + 0.12 × 未同时可见和光达。未指定作业区时该项取 0。");
        sub(ui,"均衡 = 共同项 + 0.55 × 最坏断流盲区 + 0.12 × 未达双路 + 1.9 × 台数 + 0.08 × 相机 kg + 0.004 × 灯功耗 W。");
        sub(ui,"冗余 = 共同项 + 1.9 × 最坏断流盲区 + 0.28 × 未达双路 + 0.36 × 台数。权重为工程试算值，仅在已复核的候选中排序。");
    });
    act
}
impl Review {
    pub fn open(tab: usize) -> Self {
        Self {
            tab,
            fov: 2.,
            inset: 10.,
            test: None,
            cancel: Flag::default(),
            results: vec![],
            error: String::new(),
        }
    }
    fn trials(&mut self, ui: &mut Ui, pr: &Project, rep: &Report, s: Settings) {
        sub(
            ui,
            "固定所有机位，复核投影假设和采样精度。假设值用于比较，不会写入工程。",
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("收窄两轴总视场");
            ui.add(
                DragValue::new(&mut self.fov)
                    .range(0.0..=30.)
                    .suffix("°")
                    .speed(0.2),
            );
            ui.label("光心后移");
            ui.add(
                DragValue::new(&mut self.inset)
                    .range(0.0..=100.)
                    .suffix(" mm"),
            );
            if self.test.is_none() && primary(ui, "运行复核").clicked() {
                let (tx, rx) = mpsc::channel();
                self.test = Some(rx);
                self.results.clear();
                self.error.clear();
                let flag = self.cancel.clone();
                let hull = rep.rig.hull.clone();
                let size = pr.robot.scale();
                let p = pr.plan().clone();
                let shrink = self.fov;
                let back = self.inset;
                std::thread::spawn(move || {
                    let run = || -> anyhow::Result<Vec<Trial>> {
                        let mut tests = vec![];
                        for (i, name) in [
                            "原始条件",
                            "矩形近似",
                            "等距近似",
                            "光心后移",
                            "加密网格",
                            "加密 + 收窄 + 后移",
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            cancelled(&flag)?;
                            let mut plan = p.clone();
                            let mut cfg = s;
                            if i >= 4 {
                                cfg.pitch = 0.02;
                                if Lattice::new(size, &cfg).is_err()
                                    || plan.scenario.rules.check(&cfg).is_err()
                                {
                                    anyhow::bail!("20 mm 网格超出采样上限，请缩小范围后重试");
                                }
                            }
                            for u in plan.units.iter_mut().filter(|u| u.enabled && !u.main) {
                                if matches!(i, 1 | 2 | 5) {
                                    u.camera.fov = u.camera.water_fov();
                                    u.camera.port = None;
                                    u.camera.residuals = None;
                                    u.camera.calibration = None;
                                    u.camera.equidistant = i == 2;
                                }
                                if i == 5 {
                                    u.camera.fov = u.camera.fov.map(|a| (a - shrink).max(1.));
                                }
                                if matches!(i, 3 | 5) {
                                    u.camera.optical_mm =
                                        Some((u.camera.optical_offset() - back).max(0.));
                                }
                            }
                            let report = assess(hull.clone(), &plan, &cfg, size, &flag, &|_| {})?;
                            let a = &report.near;
                            let misses = if cfg.task == Surface::Near {
                                a.counts[0]
                            } else {
                                report
                                    .maps
                                    .iter()
                                    .filter(|m| cfg.task.list().contains(&m.surface))
                                    .map(|m| m.score.counts[0])
                                    .sum()
                            };
                            let label = match i {
                                3 => format!("后移 {back:.1} mm"),
                                5 => format!("收窄 {shrink:.1}° + 后移 {back:.1}"),
                                _ => name.into(),
                            };
                            tests.push(Trial {
                                name: label,
                                step: cfg.pitch * 1000.,
                                blind: a.blind() * 100.,
                                inner: a.risk.as_ref().and_then(|r| r.layers[0].pct()),
                                dual: a.multi() * 100.,
                                misses,
                                issues: report.issues.len(),
                            });
                        }
                        Ok(tests)
                    };
                    let _ = tx.send(run().map_err(|e| e.to_string()));
                });
            }
            if self.test.is_some() {
                ui.spinner();
                ui.label("计算中，关闭窗口可取消");
            }
        });
        if let Some(rx) = &self.test {
            match rx.try_recv() {
                Ok(x) => {
                    self.test = None;
                    match x {
                        Ok(v) => self.results = v,
                        Err(e) => self.error = e,
                    }
                }
                Err(mpsc::TryRecvError::Empty) => ui
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(60)),
                _ => {
                    self.test = None;
                    self.error = "复核线程已退出".into();
                }
            }
        }
        header(
            ui,
            &[
                (0.01, "复核条件"),
                (0.27, "步长"),
                (0.38, "盲区"),
                (0.51, "贴壳"),
                (0.63, "双路"),
                (0.76, "目标漏点"),
                (0.90, "装配"),
            ],
        );
        let gate = pr.base().scenario.tolerance;
        for t in &self.results {
            let row = pad_row(ui, 35.);
            textcol(ui, row, 0.01, &t.name, TEXT);
            textcol(ui, row, 0.27, format!("{:.0} mm", t.step), SUB);
            textcol(
                ui,
                row,
                0.38,
                format!("{:.3}%", t.blind),
                if t.blind <= gate { MINT } else { AMBER },
            );
            textcol(ui, row, 0.51, rate(t.inner), TEXT);
            textcol(ui, row, 0.63, pct(t.dual), BLUE);
            textcol(
                ui,
                row,
                0.76,
                t.misses,
                if t.misses > 0 { RED } else { TEXT },
            );
            textcol(
                ui,
                row,
                0.9,
                t.issues,
                if t.issues > 0 { RED } else { TEXT },
            );
        }
        if !self.error.is_empty() {
            tag(ui, &self.error, AMBER);
        }
        sub(
            ui,
            format!(
                "颜色按近场盲区 {:.2}% 阈值提示。最后一行使用收窄后的标称矩形视场、光心后移和 20 mm 步长。已标定镜头仅在投影对照和最后一行改用近似。",
                gate
            ),
        );
    }
    fn show(&mut self, ctx: &Context, pr: &Project, rep: &Report, s: Settings) -> Option<Action> {
        let Some(r) = rep.near.risk.as_deref() else {
            return Some(Action::Close);
        };
        let mut action = None;
        let w = (ctx.content_rect().width() - 86.).clamp(700., 995.);
        let h = (ctx.content_rect().height() - 95.).clamp(364., 656.);
        let m = Modal::new(Id::new("qualification"))
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(20.)
                    .corner_radius(10.)
                    .stroke(Stroke::new(1_f32, EDGE)),
            )
            .show(ctx, |ui| {
                ui.set_width(w);
                ui.set_min_height(h);
                let head = pad_row(ui, 33.);
                strong(
                    ui.painter(),
                    head.left_center(),
                    Align2::LEFT_CENTER,
                    "覆盖复核",
                    18.,
                    TEXT,
                );
                txt(
                    ui.painter(),
                    head.left_center() + vec2(102., 1.),
                    Align2::LEFT_CENTER,
                    format!(
                        "{}  ·  {} 台环视  /  距壳 {:.0} cm 内",
                        pr.robot.name,
                        pr.plan().count(),
                        s.outer * 100.
                    ),
                    13.,
                    SUB,
                );
                if command(
                    ui,
                    rect(head.right() - 172., head.top(), 126., 31.),
                    "risk-settings",
                    Some(Icon::Adjust),
                    "分析设置",
                    Tone::Secondary,
                )
                .clicked()
                {
                    action = Some(Action::Setup);
                }
                if command(
                    ui,
                    rect(head.right() - 33., head.top(), 33., 31.),
                    "risk-close",
                    Some(Icon::Close),
                    "",
                    Tone::Quiet,
                )
                .clicked()
                {
                    action = Some(Action::Close);
                }
                metrics(ui, &rep.near, r);
                let tab = pad_row(ui, 36.);
                if let Some(k) = segment(
                    ui,
                    tab,
                    "risk-tab",
                    &["距壳分层", "单路断流", "重叠矩阵", "台数比较", "参数敏感性"],
                    self.tab,
                ) {
                    self.tab = k;
                }
                ui.add_space(5.);
                let remaining = (h - (ui.cursor().top() - head.top()) - 34.).max(128.);
                ScrollArea::vertical()
                    .id_salt(("score-body", self.tab))
                    .max_height(remaining)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let a = match self.tab {
                            0 => bands(ui, r, &s),
                            1 => failures(ui, r, &rep.near, pr.plan()),
                            2 => {
                                matrix(ui, r);
                                None
                            }
                            3 if pr.study().is_some() => alternatives(ui, pr),
                            3 => {
                                sub(ui, "当前布局没有搜索记录。可通过分析设置搜索其他台数。");
                                None
                            }
                            _ => {
                                self.trials(ui, pr, rep, s);
                                None
                            }
                        };
                        if a.is_some() {
                            action = a;
                        }
                    });
                let line = pad_row(ui, 26.);
                let hint = pr.base().scenario.rejection(pr.plan(), &rep.near);
                let bad = hint.is_some() || !rep.issues.is_empty() || !rep.passes(s.task);
                let summary = hint.unwrap_or_else(|| {
                    if bad {
                        "存在目标漏点或装配提示，需复核".into()
                    } else {
                        "当前几何条件通过，实际安装与成像仍需验证".into()
                    }
                });
                txt(
                    ui.painter(),
                    line.left_center(),
                    Align2::LEFT_CENTER,
                    summary,
                    12.5,
                    if bad { AMBER } else { MINT },
                );
                txt(
                    ui.painter(),
                    line.right_center(),
                    Align2::RIGHT_CENTER,
                    format!(
                        "相机 {:.1} kg    灯折算 {:.1} W   ·   {:.0} mm 网格",
                        mass(pr.plan()),
                        watts(pr.plan()),
                        s.pitch * 1000.
                    ),
                    12.5,
                    SUB,
                );
            });
        if m.should_close() {
            Some(Action::Close)
        } else {
            action
        }
    }
}
impl Studio {
    pub(crate) fn risk_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.flow.review.take() else {
            return;
        };
        let Some(rep) = self.analysis.report(&self.state) else {
            return;
        };
        match dialog.show(ctx, self.state.project(), rep, self.analysis.settings) {
            Some(Action::Close) => {}
            Some(Action::Setup) => self.wizard(crate::workflow::Purpose::Settings),
            Some(Action::Pick(i)) => {
                self.preview_candidate(Some(i));
                self.review_view(Page::Layout);
            }
            Some(Action::Point(pt)) => {
                self.analysis.diagnostic = Some(pt);
            }
            Some(Action::Device(i)) => {
                self.review_view(Page::Layout);
                self.show_unit(i);
                self.focus_device();
                self.change_layer(crate::workflow::Layer::Solo);
            }
            Some(Action::Fail(i)) => {
                self.review_view(Page::Sim);
                self.view.signal_loss = 1u32 << i;
                self.sim.control().playing = false;
                self.wall = false;
                self.focus = None;
                self.leftcam = None;
                self.dirty = true;
            }
            None => self.flow.review = Some(dialog),
        }
    }
}
