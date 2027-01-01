//! Create a project without installing any arbitrary ring-camera layout.
use crate::{
    analysis::{Settings, Surface},
    app::*,
    editor::projected,
    model::*,
    monitor::orbit,
    sim::Orbit,
    solver::Fit,
    theme::*,
    workflow::*,
};
use bevy_math::Vec3;
use egui::*;

fn task_caption(t: Surface) -> &'static str {
    match t {
        Surface::All => "水平柱面、球面和海底面均需通过",
        Surface::Wall => "围绕机体检查一圈水平柱面",
        Surface::Floor => "检查机体下方 6 × 3 m 海底",
        Surface::Sphere => "检查指定半径的完整球面",
        _ => "检查壳体外指定距离内的每个水体采样点",
    }
}
pub fn rank_controls(ui: &mut Ui, cfg: &mut Scenario) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        ComboBox::from_id_salt("objective")
            .width(117.)
            .selected_text(crate::risk::GOALS[cfg.goal])
            .show_ui(ui, |ui| {
                for (i, label) in crate::risk::GOALS.into_iter().enumerate() {
                    ui.selectable_value(&mut cfg.goal, i, label);
                }
            });
        if cfg.threshold() {
            ui.add_sized(
                [81., 30.],
                DragValue::new(&mut cfg.tolerance)
                    .prefix("≤ ")
                    .suffix("%")
                    .fixed_decimals(1)
                    .speed(0.1)
                    .range(0.0..=100.),
            )
            .on_hover_text("按近场盲区比例筛选，优先选择台数最少的达标候选");
        }
    });
}
fn field_title(ui: &mut Ui, caption: &str) {
    ui.label(RichText::new(caption).font(heavy(14.)).color(TEXT));
}
fn device_summary(ui: &mut Ui, camera: &Camera) {
    let info = pad_row(ui, 62.);
    let p = ui.painter();
    p.rect_filled(info, 6, BAR);
    let items = [
        (
            "水下视场",
            format!(
                "{:.1}° × {:.1}°",
                camera.water_fov()[0],
                camera.water_fov()[1]
            ),
        ),
        (
            "标称分辨率",
            format!("{} × {}", camera.width, camera.height),
        ),
        (
            "壳体尺寸",
            format!("Ø{} × {} mm", camera.diameter, camera.length),
        ),
    ];
    for (i, (key, value)) in items.iter().enumerate() {
        let w = info.width() / 3.;
        let x = info.left() + w * i as f32;
        if i > 0 {
            separator(p, x, info.center().y, 29.)
        }
        txt(
            p,
            pos2(x + 12., info.top() + 16.),
            Align2::LEFT_CENTER,
            key,
            12.,
            DIM,
        );
        fit_text(
            p,
            rect(x + 12., info.top() + 27., w - 16., 25.),
            value,
            heavy(14.),
            TEXT,
        );
    }
}
fn camera_select(ui: &mut Ui, wizard: &mut Setup, lib: &Library) {
    ComboBox::from_id_salt("solver-device")
        .width(ui.available_width() - 2.)
        .truncate()
        .selected_text(&wizard.lens.name)
        .show_ui(ui, |ui| {
            for c in &lib.cameras {
                ui.selectable_value(&mut wizard.lens, c.clone(), &c.name)
                    .on_hover_text(format!(
                        "{}° × {}°   /   {} × {}   /   {} fps",
                        c.water_fov()[0],
                        c.water_fov()[1],
                        c.width,
                        c.height,
                        c.fps
                    ));
            }
        });
}
fn equipment(ui: &mut Ui, setup: &mut Setup, lib: &Library) {
    if setup.purpose == Purpose::Plan {
        field_title(ui, "方案名称");
        ui.add_sized(
            [ui.available_width(), 34.],
            TextEdit::singleline(&mut setup.title).char_limit(36),
        );
        ui.add_space(4.);
    }
    field_title(ui, "环视相机");
    camera_select(ui, setup, lib);
    device_summary(ui, &setup.lens);
    if setup.lens.water_fov()[0] < 75. {
        tag(ui, "当前镜头水平视场较小，可能需要更多机位。", AMBER);
    }
    ui.add_space(6.);
    field_title(ui, "前向主相机");
    ComboBox::from_id_salt("primary")
        .width(ui.available_width() - 2.)
        .truncate()
        .selected_text(setup.primary.as_ref().map_or("不安装", |c| &c.name))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut setup.primary, None, "不安装");
            for c in &lib.cameras {
                ui.selectable_value(&mut setup.primary, Some(c.clone()), &c.name);
            }
        });
    if let Some(cam) = &setup.primary {
        sub(
            ui,
            format!(
                "{} × {}    {} fps    ·    {} m 目标深度    ·    主视单独显示",
                cam.width, cam.height, cam.fps, cam.depth
            ),
        );
        if cam.zoom {
            tag(ui, "变焦主视预留机首位置，不计入环视覆盖。", DIM);
        }
    }
    ui.add_space(6.);
    field_title(ui, "补光灯");
    ComboBox::from_id_salt("lamp")
        .width(ui.available_width() - 2.)
        .truncate()
        .selected_text(setup.lamp.as_ref().map_or("不安装", |l| &l.name))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut setup.lamp, None, "不安装");
            for lamp in &lib.lights {
                ui.selectable_value(&mut setup.lamp, Some(lamp.clone()), &lamp.name);
            }
        });
    if let Some(l) = &setup.lamp {
        sub(
            ui,
            format!(
                "单灯 {} W   ·   {} lm   ·   光束角 {}°",
                l.watts, l.lumen, l.beam
            ),
        );
        sub(
            ui,
            "水平环视预置 8 盏，其余任务预置 14 盏。可在布局中调节。",
        );
    }
}
fn form_label(ui: &mut Ui, label: &str, width: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(width.max(54.), 30.), Sense::hover());
    txt(
        ui.painter(),
        r.left_center(),
        Align2::LEFT_CENTER,
        label,
        13.5,
        SUB,
    );
}
fn double_field(ui: &mut Ui, t: &str, field: &mut f32, range: std::ops::RangeInclusive<f32>) {
    ui.horizontal(|ui| {
        form_label(ui, t, ui.available_width() - 104.);
        ui.add_sized(
            [95., 30.],
            DragValue::new(field)
                .speed(0.05)
                .suffix(" m")
                .range(range)
                .fixed_decimals(2),
        );
    });
}
fn constraints(ui: &mut Ui, setup: &mut Setup, st: &Workspace) {
    if setup.purpose == Purpose::Settings {
        ui.horizontal(|ui| {
            field_title(ui, "搜索用相机");
            camera_select(ui, setup, &st.library);
        });
        let n = st
            .project()
            .base()
            .units
            .iter()
            .filter(|u| u.locked && !u.main)
            .count();
        sub(
            ui,
            format!("保留主视、灯位和 {n} 个锁定机位，重新布置其余环视相机。"),
        );
    }
    let cfg = &mut setup.scenario;
    let s = &mut cfg.settings;
    let idx = match s.task {
        Surface::Wall => 0,
        Surface::All => 1,
        _ => 2,
    };
    let row = pad_row(ui, 39.);
    if let Some(i) = segment(
        ui,
        row,
        "mission",
        &["水平环视", "全方向覆盖", "其他任务"],
        idx,
    ) {
        s.task = match i {
            0 => Surface::Wall,
            1 => Surface::All,
            _ => Surface::Floor,
        };
    }
    if !matches!(s.task, Surface::Wall | Surface::All) {
        ComboBox::from_id_salt("other")
            .selected_text(task_name(s.task))
            .width(ui.available_width() - 2.)
            .show_ui(ui, |ui| {
                for t in [Surface::Floor, Surface::Sphere, Surface::Near] {
                    ui.selectable_value(&mut s.task, t, task_name(t));
                }
            });
    }
    sub(ui, task_caption(s.task));
    ui.add_space(2.);
    let label_w = if ui.available_width() > 462. {
        112.
    } else {
        95.
    };
    ui.horizontal(|ui| {
        form_label(ui, "安装方式", label_w);
        let row = pad_row(ui, 35.);
        let items = [Fit::Half, Fit::Exposed, Fit::Flush];
        if let Some(i) = segment(
            ui,
            row,
            "fit",
            &["半嵌入", "外置", "内嵌"],
            items.iter().position(|k| *k == cfg.fit).unwrap_or(0),
        ) {
            cfg.fit = items[i];
        }
    });
    ui.horizontal(|ui| {
        form_label(ui, "允许安装面", label_w);
        let strip = pad_row(ui, 31.);
        let gap = 4.;
        let w = (strip.width() - gap * 5.) / 6.;
        for (i, name) in Mounts::NAMES.iter().enumerate() {
            let b = rect(strip.left() + i as f32 * (w + gap), strip.top(), w, 31.);
            let value = &mut cfg.mounts.faces[i];
            if command(
                ui,
                b,
                ("face-selection", i),
                None,
                name,
                if *value {
                    Tone::Selected
                } else {
                    Tone::Secondary
                },
            )
            .on_hover_text(if *value {
                "允许安装，单击禁用"
            } else {
                "该安装面已禁用，单击恢复"
            })
            .clicked()
            {
                *value = !*value;
            }
        }
    });
    ui.horizontal(|ui| {
        form_label(ui, "设备预留净距", label_w);
        ui.add_sized(
            [92., 30.],
            DragValue::new(&mut cfg.mounts.clearance_mm)
                .suffix(" mm")
                .range(0.0..=500.)
                .speed(0.5),
        );
        sub(ui, "按相机和灯具外形包络检查");
    });
    ui.horizontal(|ui| {
        form_label(ui, "环视台数上限", label_w);
        let n = if setup.purpose == Purpose::Settings {
            st.project()
                .base()
                .units
                .iter()
                .filter(|u| u.main || u.locked && !u.enabled)
                .count()
        } else {
            usize::from(setup.primary.is_some())
        };
        ui.add_sized(
            [92., 30.],
            DragValue::new(&mut cfg.cap)
                .range(1..=MAX_CAM.saturating_sub(n).max(1))
                .suffix(" 台")
                .speed(0.2),
        );
        sub(ui, "不含主视相机");
    });
    ui.horizontal(|ui| {
        form_label(ui, "推荐依据", label_w);
        rank_controls(ui, cfg)
    });
    let s = &mut cfg.settings;
    if cfg.mounts.active() < 6 {
        let blocked: Vec<_> = Mounts::NAMES
            .into_iter()
            .enumerate()
            .filter_map(|(i, t)| (!cfg.mounts.faces[i]).then_some(t))
            .collect();
        tag(
            ui,
            format!("新增环视机位禁用{}，锁定设备保持原位。", blocked.join("、")),
            AMBER,
        );
    }
    line(ui);
    if s.task != Surface::Near && s.task != Surface::Floor {
        ui.columns(2, |cols| {
            double_field(&mut cols[0], "目标半径", &mut s.radius, 0.2..=25.);
            if matches!(s.task, Surface::Wall | Surface::All) {
                double_field(&mut cols[1], "柱面高度", &mut s.band, 0.1..=15.);
            }
        });
    }
    ui.columns(2, |cols| {
        double_field(&mut cols[0], "中心离底", &mut s.altitude, 0.1..=20.);
        double_field(&mut cols[1], "距壳范围", &mut s.outer, 0.05..=5.);
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut s.full, "计入主相机和灯体遮挡");
        if chip(ui, "采样设置", setup.advanced).clicked() {
            setup.advanced = !setup.advanced;
        }
    });
    if setup.purpose == Purpose::Settings
        && st
            .project()
            .base()
            .units
            .iter()
            .any(|c| !c.main && !c.locked && c.enabled)
    {
        let mut use_current = !cfg.mounts.fresh;
        if ui.checkbox(&mut use_current,"参考原有机位").on_hover_text("允许保留符合条件的原方案。半嵌入时，将贴合机壳的同型号现有机位加入候选。取消后从机身重新搜索，锁定设备保持原位。").changed(){
            cfg.mounts.fresh= !use_current;
        }
        if !use_current {
            sub(ui, "仅从机身重新找位，原方案作为对照保留。");
        }
    }
    if setup.advanced {
        ui.horizontal_wrapped(|ui| {
            ui.label("近场步长");
            for mm in [20, 50, 100, 200] {
                let pitch = mm as f32 / 1000.;
                if chip(ui, format!("{mm} mm"), (s.pitch - pitch).abs() < 0.00001).clicked() {
                    s.pitch = pitch
                }
            }
        });
        if s.task.list().contains(&Surface::Sphere) && s.radius > s.altitude {
            sub(
                ui,
                "球面检查全部方向，含低于设定海床的理论点。实景以海床为界。",
            );
        }
        sub(
            ui,
            "每个目标面检查 641 × 321 个采样点。近场按壳面距离筛选水体，步长越小，计算量越大。",
        );
    }
    if !s.full {
        tag(
            ui,
            "简化对照忽略主视和灯具的通视遮挡，仍校验安装间距。",
            AMBER,
        );
    }
    if s.task == Surface::Near {
        tag(
            ui,
            "近场全覆盖禁止新增设备占据待检水体，可能找不到可行解。",
            AMBER,
        );
    }
    crate::risk_ui::rules(ui, cfg, setup.robot.scale());
}
fn robot_form(ui: &mut Ui, w: &mut Setup, lib: &Library) -> bool {
    field_title(ui, "工程名称");
    let resp = ui.add_sized(
        [ui.available_width(), 37.],
        TextEdit::singleline(&mut w.title)
            .desired_width(f32::INFINITY)
            .char_limit(48)
            .hint_text("填写工程名称"),
    );
    if w.focus_name {
        resp.request_focus();
        let cursor = egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(w.title.chars().count()),
        );
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
            state.cursor.set_char_range(Some(cursor));
            state.store(ui.ctx(), resp.id);
        }
        w.focus_name = false;
    }
    ui.add_space(12.);
    let top = pad_row(ui, 32.);
    strong(
        ui.painter(),
        top.left_center(),
        Align2::LEFT_CENTER,
        "水下机器人",
        14.,
        TEXT,
    );
    let import = command(
        ui,
        rect(top.right() - 125., top.top(), 125., 31.),
        "glb",
        Some(Icon::Import),
        "导入 GLB",
        Tone::Quiet,
    )
    .clicked();
    let mut robots = lib.robots.clone();
    if !robots
        .iter()
        .any(|v| v.asset == w.robot.asset && v.name == w.robot.name)
    {
        robots.insert(0, w.robot.clone());
    }
    for (i, robot) in robots.iter().enumerate() {
        let row = pad_row(ui, 71.);
        let resp = hit(ui, row, ("robot", i));
        let selected = w.robot.asset == robot.asset && w.robot.name == robot.name;
        let p = ui.painter();
        p.rect_filled(
            row,
            7,
            if selected {
                BLUE_BG
            } else if resp.hovered() {
                HOVER
            } else {
                BAR
            },
        );
        p.rect_stroke(
            row,
            7,
            Stroke::new(1_f32, if selected { FOCUS } else { EDGE }),
            StrokeKind::Inside,
        );
        icon(
            p,
            row.left_center() + vec2(27., 0.),
            Icon::Layout,
            23.,
            if selected { BLUE } else { DIM },
        );
        fit_text(
            p,
            rect(row.left() + 53., row.top() + 10., row.width() - 99., 24.),
            &robot.name,
            heavy(15.),
            TEXT,
        );
        subtitle(
            p,
            rect(row.left() + 53., row.top() + 35., row.width() - 99., 24.),
            format!(
                "{:.0} × {:.0} × {:.0} mm",
                robot.mm[0], robot.mm[1], robot.mm[2]
            ),
        );
        let point = row.right_center() - vec2(25., 0.);
        p.circle_stroke(
            point,
            7.,
            Stroke::new(1.5_f32, if selected { BLUE } else { DIM }),
        );
        if selected {
            p.circle_filled(point, 4., BLUE);
        }
        if resp.clicked() {
            w.robot = robot.clone();
        }
    }
    ui.add_space(5.);
    let top = pad_row(ui, 29.);
    strong(
        ui.painter(),
        top.left_center(),
        Align2::LEFT_CENTER,
        "本工程尺寸",
        14.,
        TEXT,
    );
    let reset = robots
        .iter()
        .find(|v| v.asset == w.robot.asset && v.name == w.robot.name);
    if let Some(template) = reset.filter(|t| t.mm != w.robot.mm)
        && command(
            ui,
            rect(top.right() - 126., top.top(), 126., 29.),
            "reset-scale",
            Some(Icon::Reset),
            "恢复型号尺寸",
            Tone::Quiet,
        )
        .clicked()
    {
        w.robot.mm = template.mm;
    }
    ui.columns(3, |cols| {
        for (i, name) in ["机身长", "机身宽", "总高"].into_iter().enumerate() {
            let ui = &mut cols[i];
            tag(ui, name, DIM);
            ui.add_sized(
                [ui.available_width(), 32.],
                DragValue::new(&mut w.robot.mm[i])
                    .suffix(" mm")
                    .range(10.0..=100000.)
                    .speed(1.)
                    .max_decimals(2),
            );
        }
    });
    sub(
        ui,
        "尺寸修改只影响当前工程。自有模型可通过“导入 GLB”加入设备库。",
    );
    import
}

/// Projection uses the same body-space eye and target geometry as analysis.
pub fn draw_envelope(p: &Painter, dst: Rect, eye: Optical, s: Settings, size: Vec3) {
    let point = |q| projected(eye, dst, q);
    let segment = |a, b, c: Color32| {
        if let (Some(a), Some(b)) = (point(a), point(b)) {
            p.line_segment([a, b], Stroke::new(1.15_f32, c));
        }
    };
    let ring = |a: Vec3, b: Vec3, center: Vec3, c| {
        for k in 0..100 {
            let q = |j: usize| {
                let angle = j as f32 * std::f32::consts::TAU / 100.;
                center + angle.cos() * a + angle.sin() * b
            };
            segment(q(k), q(k + 1), c);
        }
    };
    let (x, y, z) = (Vec3::X * s.radius, Vec3::Y * s.radius, Vec3::Z * s.radius);
    if s.task.list().contains(&Surface::Sphere) {
        for (a, b) in [
            (x, y),
            (y, z),
            (x, z),
            ((x + y) * std::f32::consts::FRAC_1_SQRT_2, z),
            ((x - y) * std::f32::consts::FRAC_1_SQRT_2, z),
        ] {
            ring(a, b, Vec3::ZERO, BLUE.gamma_multiply(0.68));
        }
        let ax = eye.right * s.radius;
        let ay = eye.up * s.radius;
        ring(ax, ay, Vec3::ZERO, BLUE);
    }
    if s.task.list().contains(&Surface::Wall) {
        let extent = Vec3::Z * s.band * 0.5;
        for h in [-1., 1.] {
            ring(x, y, extent * h, MINT.gamma_multiply(0.85));
        }
        for i in 0..12 {
            let angle = i as f32 * std::f32::consts::TAU / 12.;
            let q = x * angle.cos() + y * angle.sin();
            segment(q - extent, q + extent, MINT.gamma_multiply(0.58));
        }
    }
    if s.task.list().contains(&Surface::Floor) {
        for n in 0..=6 {
            let mid = Vec3::new(n as f32 - 3., 0., -s.altitude);
            segment(
                mid - Vec3::Y * 1.5,
                mid + Vec3::Y * 1.5,
                AMBER.gamma_multiply(if n % 6 == 0 { 0.84 } else { 0.35 }),
            );
        }
        for n in 0..=3 {
            let mid = Vec3::new(0., n as f32 - 1.5, -s.altitude);
            segment(
                mid - Vec3::X * 3.,
                mid + Vec3::X * 3.,
                AMBER.gamma_multiply(if n % 3 == 0 { 0.84 } else { 0.35 }),
            );
        }
    }
    if s.task == Surface::Near {
        let half = size * 0.5 + Vec3::splat(s.outer);
        let vertices: Vec<_> = (0..8)
            .map(|i| {
                Vec3::new(
                    if i & 1 == 1 { 1. } else { -1. },
                    if i & 2 == 2 { 1. } else { -1. },
                    if i & 4 == 4 { 1. } else { -1. },
                ) * half
            })
            .collect();
        for i in 0..8 {
            for k in [1, 2, 4] {
                if i & k == 0 {
                    segment(vertices[i], vertices[i + k], AMBER.gamma_multiply(0.8))
                }
            }
        }
    }
}
pub(crate) fn setup_orbit(w: &Setup) -> Orbit {
    let scale = w.robot.scale().max_element();
    let dist = if w.step < 2 || w.faces {
        scale * 1.55
    } else {
        target_distance(w.scenario.settings, scale)
    };
    Orbit::new(-63., if w.step == 2 { 18. } else { 23. }, dist)
}
pub(crate) fn target_distance(s: Settings, scale: f32) -> f32 {
    (match s.task {
        Surface::All => (s.radius * 3.64)
            .max(8.85)
            .max(s.band * 1.99)
            .max(s.altitude * 3.75 + 2.),
        Surface::Floor => 8.85_f32.max(3.5 * s.altitude + 3.),
        Surface::Near => (scale + 2. * s.outer) * 1.65,
        Surface::Wall => (s.radius * 2.72).max(s.band * 1.85 + s.radius),
        _ => s.radius * 3.65,
    })
    .max(scale * 1.55)
}
impl Studio {
    pub fn setup_ui(&mut self, ui: &mut Ui, outer: Rect) {
        let Some(mut w) = self.flow.setup.take() else {
            self.switch(Page::Project);
            return;
        };
        let p = ui.painter().clone();
        let step = w.step;
        let single = w.purpose == Purpose::Plan;
        let editing = w.purpose == Purpose::Settings;
        let compact = outer.height() < 710.;
        let area = Rect::from_center_size(
            outer.center(),
            vec2(
                (outer.width() - if outer.width() > 1240. { 48. } else { 8. }).min(1372.),
                outer.height().min(940.),
            ),
        );
        let mut advance = false;
        let mut go_back = None;
        let mut solve = None;
        let mut cancel = false;
        let toolbar = if editing {
            if compact { 43. } else { 57. }
        } else if compact {
            55.
        } else {
            75.
        };
        if editing {
            let title = rect(
                area.left() + 6.,
                area.top(),
                area.width() - 18.,
                toolbar - 4.,
            );
            fit_text(
                &p,
                title,
                format!(
                    "{}   /   {}",
                    self.state.project().name,
                    self.state.project().base().name
                ),
                heavy(17.),
                TEXT,
            );
        } else {
            let first = usize::from(single);
            let dx = (area.width() / 3.).min(328.);
            let left = area.center().x - dx * (3 - first) as f32 * 0.5;
            for (i, label) in ["工程与机体", "视觉设备", "任务与约束"]
                .into_iter()
                .enumerate()
                .skip(first)
            {
                let k = i - first;
                let point = pos2(
                    left + dx * (k as f32 + 0.5) - 53.,
                    area.top() + toolbar * 0.45,
                );
                let done = i < step;
                let now = i == step;
                p.circle_filled(
                    point,
                    13.,
                    if done {
                        TEAL
                    } else if now {
                        ACCENT
                    } else {
                        RAISED
                    },
                );
                if done {
                    icon(&p, point, Icon::Check, 16., MINT)
                } else {
                    strong(
                        &p,
                        point,
                        Align2::CENTER_CENTER,
                        k + 1,
                        14.,
                        if now { Color32::WHITE } else { SUB },
                    );
                }
                strong(
                    &p,
                    point + vec2(25., 0.),
                    Align2::LEFT_CENTER,
                    label,
                    15.,
                    if now {
                        TEXT
                    } else if done {
                        MINT
                    } else {
                        SUB
                    },
                );
                if i != 2 {
                    p.hline(
                        point.x + 128.0..=point.x + dx - 34.0,
                        point.y,
                        Stroke::new(1_f32, if done { MINT } else { EDGE }),
                    );
                }
                if done
                    && hit(
                        ui,
                        rect(point.x - 15., point.y - 17., 144., 34.),
                        ("return-step", i),
                    )
                    .clicked()
                {
                    go_back = Some(i)
                }
            }
        }
        let box_r = rect(
            area.left(),
            area.top() + toolbar,
            area.width(),
            area.height() - toolbar - if compact { 65. } else { 81. },
        );
        let form = rect(
            box_r.left(),
            box_r.top(),
            (box_r.width() * 0.46).clamp(477., 605.),
            box_r.height(),
        );
        let view = Rect::from_min_max(pos2(form.right() + 14., box_r.top()), box_r.max);
        plate(&p, form, PANEL);
        let pad = if compact { 16. } else { 24. };
        let at = form.min + vec2(pad, pad);
        strong(
            &p,
            at,
            Align2::LEFT_TOP,
            match step {
                0 => "建立视觉工程",
                1 => "选择视觉设备",
                _ => "设置覆盖任务",
            },
            20.,
            TEXT,
        );
        let y = at.y + if compact { 37. } else { 49. };
        let mut body = child(
            ui,
            Rect::from_min_max(pos2(at.x, y), form.max - vec2(pad, 14.)),
            ("wizard-form", step),
        );
        let mut import = false;
        let prev_robot = w.robot.clone();
        let old = w.scenario.settings;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("steps", step))
            .show(&mut body, |ui| {
                ui.spacing_mut().item_spacing.y = if compact { 6. } else { 10. };
                match step {
                    0 => import = robot_form(ui, &mut w, &self.state.library),
                    1 => equipment(ui, &mut w, &self.state.library),
                    _ => constraints(ui, &mut w, &self.state),
                }
            });
        if import
            && let Some(file) = rfd::FileDialog::new()
                .add_filter("GLB", &["glb"])
                .pick_file()
        {
            let stem = file
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let mut name = stem.clone();
            let mut index = 2;
            while self.state.library.robots.iter().any(|r| r.name == name) {
                name = format!("{stem} ({index})");
                index += 1;
            }
            match crate::store::read_limited(&file).and_then(|raw| self.store.add_model(raw, name))
            {
                Ok(model) => {
                    w.robot = model;
                    self.state.library.robots.push(w.robot.clone());
                    self.note("机体已收录到设备库");
                }
                Err(e) => self.warn(e.to_string()),
            }
        }
        self.preview_wizard(ui, view, &mut w);
        let foot = rect(
            area.left(),
            box_r.bottom(),
            area.width(),
            area.bottom() - box_r.bottom(),
        );
        let y = foot.center().y - 16.;
        let fail = w.can_advance(&self.state).err();
        let btn = rect(area.right() - 158., y, 158., 38.);
        let mut buttons = child(ui, foot, "wizard-footer");
        if command(
            &mut buttons,
            rect(foot.left(), y, 85., 38.),
            "close",
            Some(Icon::Close),
            "取消",
            Tone::Quiet,
        )
        .clicked()
        {
            cancel = true;
        }
        if step > usize::from(single)
            && !editing
            && command(
                &mut buttons,
                rect(foot.left() + 96., y, 99., 38.),
                "back",
                Some(Icon::Back),
                "上一步",
                Tone::Secondary,
            )
            .clicked()
        {
            go_back = Some(step - 1);
        }
        if let Some(hint) = &fail {
            fit_text(
                &p,
                rect(foot.left() + 211., y, foot.width() - 531., 38.),
                hint,
                FontId::proportional(13.),
                AMBER,
            );
            buttons.disable();
        }
        if step < 2 {
            advance = command(
                &mut buttons,
                btn,
                "next",
                Some(Icon::ArrowRight),
                "下一步",
                Tone::Primary,
            )
            .clicked();
        } else {
            if command(
                &mut buttons,
                btn,
                "solve",
                Some(Icon::Spark),
                if editing {
                    "开始智能分析"
                } else {
                    "创建并分析"
                },
                Tone::Primary,
            )
            .clicked()
            {
                solve = Some(true);
            }
            if command(
                &mut buttons,
                rect(btn.left() - 156., y, 144., 38.),
                "manual",
                None,
                if editing {
                    "只评估原方案"
                } else {
                    "创建后手动布置"
                },
                Tone::Secondary,
            )
            .clicked()
            {
                solve = Some(false);
            }
        }
        if advance {
            w.step += 1;
        }
        if let Some(i) = go_back {
            w.step = i;
        }
        if w.step != step || w.robot != prev_robot || old != w.scenario.settings {
            self.view.editor = setup_orbit(&w);
            self.dirty = true;
        }
        if ui
            .ctx()
            .input(|i| i.pointer.any_released() || i.key_pressed(Key::Enter))
        {
            self.dirty = true;
        }
        self.flow.setup = Some(w);
        if cancel {
            self.leave_wizard();
        } else if let Some(run) = solve {
            self.finish_wizard(run);
        }
    }
    fn preview_wizard(&mut self, ui: &mut Ui, r: Rect, w: &mut Setup) {
        let p = ui.painter().clone();
        plate(&p, r, BAR);
        let task = w.step == 2;
        let box_h = if r.height() < 550. { 118. } else { 151. };
        let b = rect(
            r.left() + 1.,
            r.top() + 1.,
            r.width() - 2.,
            r.height() - box_h - 1.,
        );
        let eye = self.gpu.last_editor;
        let fit = image_rect(b, self.gpu.cad.aspect());
        let factor = (b.width() / fit.width())
            .max(b.height() / fit.height())
            .min(if task { 1.04 } else { 1.17 });
        let img = Rect::from_center_size(b.center(), fit.size() * factor);
        let cp = p.with_clip_rect(b);
        pic(&cp, img, self.gpu.cad.ids[0]);
        for &z in &w.scenario.rules.forbidden {
            crate::risk_ui::box_lines(&cp, img, eye, z, RED);
        }
        if task && !w.faces {
            draw_envelope(&cp, img, eye, w.scenario.settings, w.robot.scale());
            if let Some(z) = w.scenario.rules.zone {
                crate::risk_ui::box_lines(&cp, img, eye, z, MINT);
            }
        }
        if !task || w.faces {
            crate::editor::axes(&cp, b.left_bottom() + vec2(48., -48.), eye);
        }
        let (resp, drag) = orbit(ui, b, &mut self.view.editor, "setup-orbit");
        self.dirty |= drag;
        if task {
            if let Some(idx) = segment(
                ui,
                rect(b.left() + 14., b.top() + 10., 215., 34.),
                "setup-3d",
                &["覆盖目标", "安装面"],
                usize::from(w.faces),
            ) {
                w.faces = idx == 1;
                self.view.editor = setup_orbit(w);
                self.dirty = true;
            }
            if w.faces {
                let dims = w.robot.scale();
                let mid = if w.robot.asset.starts_with("ARV") {
                    -dims.z * 60.
                        / if w.robot.asset == "ARV620" {
                            620.
                        } else {
                            500.
                        }
                } else {
                    0.
                };
                let stations = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
                let points = stations
                    .map(|n| projected(eye, img, Vec3::Z * mid + n * (dims * 0.5 + Vec3::Z * mid)));
                let anchors = points.iter().flatten().copied().collect::<Vec<_>>();
                let visible = Rect::from_min_max(b.min + vec2(8., 54.), b.max - vec2(8., 38.));
                let mut used = vec![rect(b.left(), b.bottom() - 85., 88., 85.)];
                for (i, name) in Mounts::NAMES.iter().enumerate() {
                    let Some(at) = points[i].filter(|a| b.contains(*a)) else {
                        continue;
                    };
                    let area =
                        crate::editor::label_box(at, visible, &anchors, &used, vec2(76., 30.));
                    used.push(area);
                    let face = &mut w.scenario.mounts.faces[i];
                    let c = if *face { BLUE } else { RED };
                    cp.line_segment([at, area.center()], Stroke::new(2.7_f32, BAR));
                    cp.line_segment([at, area.center()], Stroke::new(1.3_f32, c));
                    cp.circle_filled(at, 4.5, BAR);
                    cp.circle_filled(at, 3., c);
                    let select = hit(ui, area, ("wizard-area", i))
                        .on_hover_text("单击允许或排除此安装面，新机位按壳体接触点归类");
                    cp.rect_filled(
                        area,
                        5,
                        if select.hovered() {
                            HOVER
                        } else if *face {
                            BLUE_BG
                        } else {
                            rgb(0x41252e)
                        },
                    );
                    cp.rect_stroke(area, 5, Stroke::new(1_f32, c), StrokeKind::Inside);
                    icon(
                        &cp,
                        area.left_center() + vec2(17., 0.),
                        if *face { Icon::Check } else { Icon::Close },
                        16.,
                        c,
                    );
                    txt(
                        &cp,
                        area.center() + vec2(9., 0.),
                        Align2::CENTER_CENTER,
                        name,
                        13.,
                        c,
                    );
                    if select.clicked() {
                        *face = !*face;
                    }
                }
                txt(
                    &cp,
                    b.right_bottom() - vec2(15., 17.),
                    Align2::RIGHT_CENTER,
                    "单击面名切换   ·   红色为禁用",
                    12.,
                    TEXT,
                );
            }
        } else {
            txt(
                &p,
                r.min + vec2(21., 26.),
                Align2::LEFT_CENTER,
                "机体预览",
                13.,
                TEXT,
            );
        }
        let reset = command(
            ui,
            rect(b.right() - 50., b.top() + 10., 34., 32.),
            "reset-preview",
            Some(Icon::Reset),
            "",
            Tone::Secondary,
        )
        .on_hover_text("复位视角");
        if reset.clicked() || resp.double_clicked() {
            self.view.editor = setup_orbit(w);
            self.dirty = true;
        }
        let bottom = rect(r.left(), b.bottom(), r.width(), box_h);
        divider(&p, bottom);
        let x = bottom.left() + 22.;
        let y = bottom.top() + if box_h < 135. { 21. } else { 26. };
        fit_text(
            &p,
            rect(x, y - 13., bottom.width() - 44., 28.),
            &w.robot.name,
            heavy(17.),
            TEXT,
        );
        let dims = w.robot.mm;
        txt(
            &p,
            pos2(x, y + 27.),
            Align2::LEFT_CENTER,
            format!(
                "长  {:.0} mm      宽  {:.0} mm      高  {:.0} mm",
                dims[0], dims[1], dims[2]
            ),
            13.,
            SUB,
        );
        let base = w.plan(self.state.project().base());
        let summary = if w.step == 0 {
            "机身中心为原点     X 向前   ·   Y 向左   ·   Z 向上".to_owned()
        } else if w.purpose == Purpose::Settings {
            format!(
                "当前环视 {} 台     /     主视 {} 台     补光 {} 盏",
                base.count(),
                base.units.iter().filter(|u| u.main).count(),
                base.lamps.len()
            )
        } else {
            format!(
                "待求解环视机位     /     主视 {} 台      补光 {} 盏",
                base.units.iter().filter(|c| c.main).count(),
                base.lamps.len()
            )
        };
        subtitle(&p, rect(x, y + 44., bottom.width() - 40., 24.), summary);
        if task && !w.faces {
            let s = w.scenario.settings;
            let mut at = x;
            for (t, c, v) in [
                (Surface::Wall, MINT, "水平柱面"),
                (Surface::Sphere, BLUE, "球面"),
                (Surface::Floor, AMBER, "海底面"),
            ] {
                if s.task.list().contains(&t) {
                    let center = pos2(at, b.bottom() - 21.);
                    p.circle_filled(center, 4., c);
                    txt(
                        &p,
                        center + vec2(12., 0.),
                        Align2::LEFT_CENTER,
                        v,
                        13.,
                        TEXT,
                    );
                    at += 96.;
                }
            }
            if s.task == Surface::Near {
                txt(
                    &p,
                    pos2(x, b.bottom() - 21.),
                    Align2::LEFT_CENTER,
                    "外框示意范围，实际体素按壳面距离筛选",
                    13.,
                    AMBER,
                );
            }
        }
        if box_h > 135. {
            let t = if w.step == 0 {
                "拖动旋转，滚轮缩放。请核对模型比例和机首方向。".into()
            } else if task && w.faces {
                format!(
                    "允许 {} 个安装面    ·    新机位按壳面接触点分区，保留锁定设备",
                    w.scenario.mounts.active()
                )
            } else if task && w.scenario.settings.task == Surface::Near {
                "近场任务检查全部待检水体采样点。".to_owned()
            } else if task {
                format!("{}    ·    目标面通过与近场盲区分项评估", w.lens.name)
            } else {
                "环视台数与安装位置将由覆盖任务决定。".to_owned()
            };
            subtitle(&p, rect(x, y + 75., bottom.width() - 40., 26.), t);
        }
    }
}
