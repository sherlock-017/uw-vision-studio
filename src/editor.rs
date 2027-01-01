//! Model-space installation tools. Edits are made on the instance only.
use crate::{app::*, model::*, monitor::orbit, sim::Orbit, theme::*};
use crate::{solver::Fit, workflow::Layer};
use bevy_math::Vec3;
use egui::*;
pub(crate) fn projected(eye: Optical, dst: Rect, q: Vec3) -> Option<Pos2> {
    let [x, y] = eye.project(q)?;
    Some(pos2(
        dst.left() + dst.width() * x,
        dst.top() + dst.height() * y,
    ))
}
/// Drag the installation anchor over the local shell without changing lens aim.
/// A short, outward-facing probe avoids jumping to the far side of a thin hull.
pub(crate) fn slide_on_hull(
    hull: &crate::spatial::Bvh,
    robot: &Robot,
    cam: &Unit,
    fit: Fit,
    delta_mm: Vec3,
    eye: Vec3,
) -> Option<[f32; 3]> {
    let anchor = Mounts::contact_mm(cam, fit) * 0.001;
    let face = Mounts::face(cam, robot, fit);
    let axis = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ][face];
    let movement = delta_mm * 0.001;
    let norm = hull
        .pick(anchor + axis * 0.018, -axis)
        .filter(|(at, _)| at.distance(anchor) < 0.012)
        .map_or(axis, |(_, n)| n);
    let ray = (anchor + movement - eye).normalize_or_zero();
    let incidence = norm.dot(ray);
    let step = if incidence.abs() > 0.32 {
        movement - ray * (movement.dot(norm) / incidence)
    } else {
        movement - norm * movement.dot(norm)
    };
    let offset = (step.length() * 0.75 + 0.012).min(0.14);
    let target = anchor + step;
    let (point, normal) = hull.pick(target + norm * offset, -norm)?;
    if point.distance(target) > offset
        || normal.dot(norm) < 0.25
        || point.distance(anchor) > movement.length() * 3.5 + 0.012
    {
        return None;
    }
    let corrected = point * 1000. - cam.pose.dir() * fit.inset_mm(cam.camera.length);
    Some(corrected.to_array().map(|x| (x * 10.).round() * 0.1))
}
fn sight(p: &Painter, eye: Optical, r: Rect, cam: Optical, d: f32, col: Color32) {
    let Some(center) = projected(eye, r, cam.pos) else {
        return;
    };
    let point = |x: f32, y: f32| {
        let dir = cam.edge(x, y);
        projected(eye, r, cam.pos + dir * d)
    };
    let corners = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.], [-1., -1.]];
    let mut mesh = Mesh::default();
    let transparent = col.gamma_multiply(0.08);
    for edges in corners.windows(2) {
        let [a, b] = edges[0];
        let [x, y] = edges[1];
        let mut prev = point(a, b);
        if let Some(v) = prev {
            p.line_segment([center, v], Stroke::new(1_f32, col.gamma_multiply(0.8)));
        }
        for j in 1..=16 {
            let t = j as f32 / 16.;
            let next = point(a + (x - a) * t, b + (y - b) * t);
            if let (Some(s), Some(e)) = (prev, next) {
                let i = mesh.vertices.len() as u32;
                for q in [s, e, center] {
                    mesh.colored_vertex(q, transparent)
                }
                mesh.add_triangle(i, i + 1, i + 2);
                p.line_segment([s, e], Stroke::new(1_f32, col));
            }
            prev = next;
        }
    }
    p.add(Shape::mesh(mesh));
    if let Some(m) = point(0., 0.) {
        p.line_segment([center, m], Stroke::new(1.8_f32, col));
        p.circle_filled(m, 2.8, col);
    }
}
pub fn optical_setting(ui: &mut Ui, c: &mut Camera) {
    let mut custom = c.optical_mm.is_some();
    ui.horizontal_wrapped(|ui| {
        let check = ui.checkbox(&mut custom, "指定光心");
        crate::shots::track("optical", check.interact_rect);
        if check
            .on_hover_text("从后端面中心沿光轴量到等效投影中心。只改变投影，不改变壳长和安装基准。")
            .changed()
        {
            c.optical_mm = custom.then_some(c.length);
        }
        if let Some(mm) = &mut c.optical_mm {
            *mm = (*mm).clamp(0., c.length);
            ui.add(
                DragValue::new(mm)
                    .prefix("距后端 ")
                    .suffix(" mm")
                    .speed(0.2)
                    .range(0.0..=c.length),
            );
        } else {
            sub(ui, format!("前窗估算  {:.1} mm", c.length));
        }
    });
}
fn unit_actions(ui: &mut Ui, locked: bool) -> (bool, bool, bool) {
    let b = pad_row(ui, 32.);
    let w = (b.width() - 10.) / 3.;
    let mut events = [false; 3];
    for (i, ic, label) in [
        (0, Icon::Copy, "复制"),
        (1, Icon::Split, "镜像"),
        (2, Icon::Trash, "移除"),
    ] {
        let dst = rect(b.left() + (w + 5.) * i as f32, b.top(), w, b.height());
        if i == 2 && locked {
            icon(ui.painter(), dst.center(), Icon::Lock, 16., DIM);
            ui.interact(dst, ui.id().with("locked-action"), Sense::hover())
                .on_hover_text("解除锁定后可移除");
        } else {
            events[i] = command(
                ui,
                dst,
                ("component-action", i),
                Some(ic),
                label,
                if i == 2 {
                    Tone::Danger
                } else {
                    Tone::Secondary
                },
            )
            .clicked();
        }
    }
    (events[0], events[1], events[2])
}

fn pose_edit(ui: &mut Ui, pose: &mut Pose, locked: bool) {
    ui.add_enabled_ui(!locked, |ui| {
        sub(ui, "位置  /  mm");
        let w = ((ui.available_width() - 16.) / 3.).floor();
        for j in 0..2 {
            if j == 1 {
                sub(ui, "姿态  /  °");
            }
            let mut changed = false;
            ui.horizontal(|ui| {
                for k in 0..3 {
                    let label = if j == 0 {
                        ["X 前", "Y 左", "Z 上"][k]
                    } else {
                        ["左偏航", "下俯", "滚转"][k]
                    };
                    ui.allocate_ui_with_layout(vec2(w, 47.), Layout::top_down(Align::Min), |ui| {
                        tag(ui, label, DIM);
                        let drag = if j == 0 {
                            DragValue::new(&mut pose.xyz[k])
                                .range(-150000.0..=150000.0)
                                .speed(1.)
                        } else {
                            DragValue::new(&mut pose.angles[k])
                                .range(-360.0..=360.0)
                                .speed(0.5)
                        };
                        changed |= ui.add_sized([w, 29.], drag.fixed_decimals(1)).changed();
                    });
                }
            });
            if changed {
                ui.ctx().request_repaint();
            }
        }
    });
}
pub(crate) fn canvas(r: Rect) -> Rect {
    rect(
        r.left() + 1.,
        r.top() + 50.,
        r.width() - 2.,
        (r.height() - 100.).max(70.),
    )
}

pub(crate) fn axes(p: &Painter, o: Pos2, eye: Optical) {
    let arms = [
        ("X", Vec3::X, rgb(0xff9686)),
        ("Y", Vec3::Y, MINT),
        ("Z", Vec3::Z, BLUE),
    ];
    for (label, axis, c) in arms {
        let v = vec2(axis.dot(eye.right), -axis.dot(eye.up));
        let end = o + v * 23.;
        if v.length() > 0.26 {
            p.line_segment([o, end], Stroke::new(1.65_f32, c));
            p.circle_filled(end, 2.4, c);
            mono(
                p,
                end + v.normalized() * 10.,
                Align2::CENTER_CENTER,
                label,
                11.5,
                c,
            );
        }
    }
    p.circle_filled(o, 3., SUB);
}

// Place labels away from the hull centre, preferring short leaders. Test
// every label against all anchors, not just the preceding labels.
pub(crate) fn label_box(
    at: Pos2,
    bounds: Rect,
    anchors: &[Pos2],
    used: &[Rect],
    size: Vec2,
) -> Rect {
    if bounds.width() <= size.x || bounds.height() <= size.y {
        return Rect::from_center_size(bounds.center(), size);
    }
    let v = (at - bounds.center()) / bounds.size();
    let away = vec2(v.x, v.y * 1.6).normalized();
    let mut best = Rect::from_center_size(at, size);
    let mut cost = f32::INFINITY;
    let h = size * 0.5;
    for dist in [40., 58., 78., 101., 126., 153., 182., 216., 252., 292.] {
        for j in 0..16 {
            let angle = j as f32 * std::f32::consts::TAU / 16.;
            let dir = vec2(angle.cos(), angle.sin());
            let q = at + dir * dist;
            let center = pos2(
                q.x.clamp(bounds.left() + h.x, bounds.right() - h.x),
                q.y.clamp(bounds.top() + h.y, bounds.bottom() - h.y),
            );
            let r = Rect::from_center_size(center, size);
            let length = at.distance(center);
            if length < 27. {
                continue;
            }
            let mut penalty = length
                + 0.25 * (dist - length).abs()
                + 36. * (1. - dir.dot(away))
                + (1. - dir.x.abs().max(dir.y.abs())) * 10.;
            if penalty >= cost {
                continue;
            }
            for &b in used {
                if b.intersects(r.expand(3.)) {
                    penalty += 1500.;
                } else if (1..6).any(|k| b.expand(3.).contains(at.lerp(center, k as f32 / 6.))) {
                    penalty += 80.;
                }
            }
            for &q in anchors {
                if r.expand(6.).contains(q) {
                    penalty += 165.;
                }
            }
            if penalty < cost {
                best = r;
                cost = penalty;
            }
        }
        if cost < dist + 10. {
            break;
        }
    }
    best
}

impl Studio {
    pub(crate) fn focus_device(&mut self) {
        if self.flow.trace.is_some() {
            self.frame_trace();
            return;
        }
        let p = self.state.plan();
        let (q, n) = match self.editor {
            EditType::Unit(i) if i < p.units.len() => {
                let cam = &p.units[i];
                (cam.optic(self.ocean.zoom).pos, cam.pose.dir())
            }
            EditType::Light(i) if i < p.lamps.len() => {
                (p.lamps[i].pose.pos(), p.lamps[i].pose.dir())
            }
            _ => return,
        };
        let size = self.state.project().robot.scale().max(Vec3::splat(0.01));
        let normal = (q / size / size).normalize_or_zero();
        let v = (normal * 0.82 + n * 0.55 + Vec3::new(-0.13, -0.15, 0.22)).normalize_or_zero();
        if self.flow.layer == Layer::Task {
            self.flow.layer = Layer::Model;
        }
        self.flow.saved_view = None;
        self.view.editor = Orbit {
            az: v.y.atan2(v.x),
            el: v.z.clamp(-0.98, 0.98).asin(),
            target: q * 0.74,
            distance: (size.max_element() * 0.64).max(0.5),
        };
        self.dirty = true;
    }
    fn camera_controls(&mut self, ui: &mut Ui, r: Rect, can_snap: bool) {
        let w = r.width();
        let scale = self.state.project().robot.scale().max_element();
        let y = r.top() + 25.;
        let angles: [(f32, f32); 5] = [
            (-56., 26.),
            (-90., 89.9),
            (-90., 0.),
            (0., 0.),
            (-90., -89.9),
        ];
        let orb = &self.view.editor;
        let selected = angles
            .iter()
            .position(|&(a, e)| {
                (orb.az.to_degrees() - a).abs() < 0.12 && (orb.el.to_degrees() - e).abs() < 0.12
            })
            .unwrap_or(5);
        let span = (w - if can_snap { 302. } else { 194. }).clamp(175., 270.);
        let bar = rect(r.left() + 11., y - 17., span, 34.);
        if let Some(i) = segment(
            ui,
            bar,
            "model-direction",
            &["斜视", "俯视", "侧视", "正视", "底视"],
            selected,
        ) {
            let (a, e) = angles[i];
            self.view.editor = Orbit::new(
                a,
                e,
                if self.flow.layer == Layer::Task {
                    self.task_distance()
                } else {
                    scale
                        * if i == 3 {
                            0.99
                        } else if i == 0 {
                            1.57
                        } else {
                            1.68
                        }
                },
            );
            self.dirty = true;
        }
        let mut end = r.right() - 11.;
        for (i, icon, caption) in [
            (
                0,
                if self.flow.expanded {
                    Icon::Close
                } else {
                    Icon::Expand
                },
                "展开安装视图  /  Esc 退出",
            ),
            (1, Icon::Reset, "恢复默认视角"),
            (2, Icon::Target, "定位到选中设备  /  双击编号"),
        ] {
            if i == 2 && self.editor == EditType::Robot {
                continue;
            }
            let b = rect(end - 31., y - 15., 31., 30.);
            end -= 34.;
            if command(ui, b, ("cam-action", i), Some(icon), "", Tone::Quiet)
                .on_hover_text(caption)
                .clicked()
            {
                match i {
                    0 => {
                        self.flow.expanded = !self.flow.expanded;
                        self.sim.control().playing = false;
                    }
                    1 => {
                        self.view.editor = Orbit::new(
                            -56.,
                            26.,
                            if self.flow.layer == Layer::Task {
                                self.task_distance()
                            } else {
                                scale * 1.57
                            },
                        )
                    }
                    _ => self.focus_device(),
                }
                self.dirty = true;
            }
        }
        let offset = if can_snap { 108. } else { 0. };
        let space = end - offset - bar.right() - 7.;
        let long = space >= 103.;
        let length = if long { 100. } else { space.clamp(32., 75.) };
        let b = rect(end - offset - length, y - 15., length, 30.);
        if command(
            ui,
            b,
            "precision",
            if long || length < 65. {
                Some(Icon::Grid)
            } else {
                None
            },
            if length < 65. { "" } else { "精密布置" },
            Tone::Secondary,
        )
        .on_hover_text("四视图、三轴调整、量距、批量阵列、禁装区和补光设计")
        .clicked()
        {
            self.precision_start();
        }
        if space - length > 86.
            && command(
                ui,
                rect(b.left() - 86., b.top(), 80., 30.),
                "open-light",
                Some(Icon::Light),
                "补光",
                Tone::Quiet,
            )
            .on_hover_text("查看照度和优化灯组")
            .clicked()
        {
            self.open_lighting();
        }
        if can_snap {
            let active = self.snap.is_some();
            let b = rect(end - 104., y - 15., 100., 30.);
            if command(
                ui,
                b,
                "pick position",
                Some(Icon::Target),
                if active {
                    "取消取点"
                } else {
                    "机身取点"
                },
                if active {
                    Tone::Selected
                } else {
                    Tone::Secondary
                },
            )
            .on_hover_text("在机身表面拾取安装点，Esc 退出")
            .clicked()
            {
                if !active && let EditType::Unit(k) = self.editor {
                    let plan = self.state.plan();
                    self.snap_fit = plan.units[k].anchor.unwrap_or(plan.scenario.fit);
                }
                self.snap = if active {
                    None
                } else {
                    Some(self.editor.clone())
                };
            }
        }
    }
    fn task_distance(&self) -> f32 {
        crate::wizard::target_distance(
            self.state.plan().scenario.settings,
            self.state.project().robot.scale().max_element(),
        )
    }
    pub(crate) fn equipment_tree(&mut self, ui: &mut Ui, left: Rect) {
        let p = ui.painter().clone();
        let pr = self.state.project();
        let plan = pr.plan();
        let n = plan.units.len();
        let l = plan.lamps.len();
        let mut selected = None;
        let mut focus = false;
        let robot = rect(left.left(), left.top(), left.width(), 37.);
        let resp = hit(ui, robot, "select-robot");
        let active = self.editor == EditType::Robot;
        if active || resp.hovered() {
            p.rect_filled(robot, 5, if active { BLUE_BG } else { RAISED });
        }
        icon(
            &p,
            robot.left_center() + vec2(17., 0.),
            Icon::Layout,
            16.,
            if active { BLUE } else { SUB },
        );
        fit_text(
            &p,
            rect(robot.left() + 36., robot.top(), robot.width() - 65., 37.),
            &pr.robot.name,
            heavy(13.5),
            if active { BLUE } else { TEXT },
        );
        icon(
            &p,
            robot.right_center() - vec2(13., 0.),
            Icon::Arrow,
            14.,
            DIM,
        );
        if resp.clicked() {
            selected = Some(EditType::Robot)
        }
        if self.editor != EditType::Robot {
            self.flow.light_tab = matches!(self.editor, EditType::Light(_));
        }
        let tabs = robot.translate(vec2(0., 45.));
        if let Some(tab) = segment(
            ui,
            tabs,
            "installed-tabs",
            &[&format!("相机  {n}"), &format!("补光灯  {l}")],
            usize::from(self.flow.light_tab),
        ) {
            self.flow.light_tab = tab == 1;
            selected = Some(match tab {
                1 if l > 0 => EditType::Light(0),
                0 if n > 0 => EditType::Unit(0),
                _ => EditType::Robot,
            });
        }
        let lights = self.flow.light_tab;
        let issues = self
            .analysis
            .report(&self.state)
            .map_or(&[][..], |r| r.issues.as_slice());
        let footer = rect(
            left.left() + 3.,
            left.bottom() - 38.,
            left.width() - 6.,
            33.,
        );
        let area = Rect::from_min_max(
            pos2(left.left(), tabs.bottom() + 9.),
            pos2(left.right(), footer.top() - 7.),
        );
        let mut list = child(ui, area, "unit-list");
        list.spacing_mut().item_spacing.y = 2.;
        ScrollArea::vertical()
            .id_salt(("mounted", lights))
            .auto_shrink([false, false])
            .show(&mut list, |ui| {
                let count = if lights { l } else { n };
                if count == 0 {
                    ui.add_space(12.);
                    sub(
                        ui,
                        if lights {
                            "还没有补光灯"
                        } else {
                            "还没有相机"
                        },
                    );
                }
                for i in 0..count {
                    let (kind, id, name, tail, color) = if lights {
                        let lamp = &plan.lamps[i];
                        (
                            EditType::Light(i),
                            &lamp.id,
                            &lamp.label,
                            format!("{:.0}%", lamp.power * 100.),
                            AMBER,
                        )
                    } else {
                        let c = &plan.units[i];
                        (
                            EditType::Unit(i),
                            &c.id,
                            &c.label,
                            if !c.enabled {
                                "停用"
                            } else if c.main {
                                "主视"
                            } else {
                                ""
                            }
                            .to_owned(),
                            if !c.enabled {
                                DIM
                            } else if c.main {
                                AMBER
                            } else {
                                SUB
                            },
                        )
                    };
                    let selected_row = self.editor == kind;
                    let locked = !lights && plan.units[i].locked;
                    let b = pad_row(ui, 34.);
                    let issue = issues
                        .iter()
                        .find(|text| text.split_whitespace().any(|part| part == id));
                    let resp = hit(ui, b, ("select", lights, i)).on_hover_text(format!(
                        "{}   {}\n{}双击定位安装位置",
                        id,
                        name,
                        issue.map_or(String::new(), |s| format!("{s}\n"))
                    ));
                    let p = ui.painter();
                    if selected_row || resp.hovered() {
                        p.rect_filled(b, 5, if selected_row { BLUE_BG } else { RAISED });
                    }
                    let col = if selected_row { BLUE } else { color };
                    icon(
                        p,
                        b.left_center() + vec2(16., 0.),
                        if lights { Icon::Light } else { Icon::Camera },
                        15.,
                        col,
                    );
                    mono(
                        p,
                        b.left_center() + vec2(32., 0.),
                        Align2::LEFT_CENTER,
                        short(id, 5),
                        12.5,
                        col,
                    );
                    let mut end = b.right() - if locked { 26. } else { 9. };
                    if issue.is_some() {
                        txt(
                            p,
                            pos2(end, b.center().y),
                            Align2::RIGHT_CENTER,
                            "待核",
                            12.,
                            AMBER,
                        );
                        end -= 32.;
                    }
                    let tail_width = if tail.is_empty() { 0. } else { 42. };
                    fit_text(
                        p,
                        rect(
                            b.left() + 76.,
                            b.top(),
                            end - b.left() - 76. - tail_width,
                            b.height(),
                        ),
                        name,
                        FontId::proportional(13.),
                        if selected_row { TEXT } else { SUB },
                    );
                    if !tail.is_empty() {
                        txt(
                            p,
                            pos2(end, b.center().y),
                            Align2::RIGHT_CENTER,
                            tail,
                            12.,
                            col,
                        );
                    }
                    if locked {
                        icon(p, b.right_center() - vec2(12., 0.), Icon::Lock, 14., col);
                    }
                    if resp.clicked() {
                        selected = Some(kind);
                    }
                    if resp.double_clicked() {
                        focus = true;
                    }
                }
            });
        let add = rect(
            footer.left(),
            footer.top(),
            footer.width() - 42.,
            footer.height(),
        );
        let cap = if lights { l >= MAX_LAMP } else { n >= MAX_CAM };
        if command(
            ui,
            add,
            "new-component",
            Some(Icon::Plus),
            if lights {
                "添加补光灯"
            } else {
                "添加相机"
            },
            Tone::Secondary,
        )
        .clicked()
        {
            let side = pr.robot.mm[1] * 0.5;
            let origin = Vec3::Y * (side * 0.001 + 0.1);
            let surface = self
                .picker
                .get_or_insert_with(|| crate::spatial::Bvh::new(&self.hull))
                .pick(origin, -Vec3::Y)
                .map_or(side, |(p, _)| p.y * 1000.);
            if cap {
                self.warn("当前方案已达实时资源上限");
                return;
            }
            if lights {
                let light = self
                    .state
                    .library
                    .lights
                    .first()
                    .cloned()
                    .unwrap_or_default();
                let id = lamp_id(plan);
                let y = surface + light.length + 2.;
                self.state.plan_mut().lamps.push(Lamp {
                    id,
                    label: "新灯位".into(),
                    light,
                    pose: Pose::new(0., y, 0., 90., 0.),
                    power: 0.65,
                });
                selected = Some(EditType::Light(l));
            } else {
                let c = plan
                    .scenario
                    .lens
                    .clone()
                    .or_else(|| self.state.library.cameras.first().cloned())
                    .unwrap_or_else(Camera::wide);
                let mut u = Unit::new(
                    &plan.uid(),
                    "新机位",
                    Pose::new(
                        0.,
                        surface - plan.scenario.fit.inset_mm(c.length),
                        0.,
                        90.,
                        0.,
                    ),
                );
                u.camera = c;
                self.state.plan_mut().units.push(u);
                selected = Some(EditType::Unit(n));
            }
            self.note("已添加设备。可使用机身取点重新放置。");
        }
        if command(
            ui,
            rect(footer.right() - 35., footer.top(), 35., 33.),
            "open-templates",
            Some(Icon::Library),
            "",
            Tone::Secondary,
        )
        .on_hover_text("从设备库添加")
        .clicked()
        {
            self.catalog(if lights { 2 } else { 1 });
        }
        if let Some(id) = selected {
            self.editor = id;
            self.dirty = true;
            self.snap = None;
            if focus {
                self.focus_device();
            }
        }
    }
    pub(crate) fn model_panel(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        plate(&p, r, BAR);
        let w = r.width() - 24.;
        let can_snap = self.flow.editing
            && self.state.project().selection().is_none()
            && match self.editor {
                EditType::Unit(i) => self.state.plan().units.get(i).is_some_and(|c| !c.locked),
                EditType::Light(_) => true,
                _ => false,
            };
        if self.snap.as_ref() != Some(&self.editor) || !can_snap {
            self.snap = None
        }
        self.camera_controls(ui, r, can_snap);
        let dst = canvas(r);
        crate::shots::track("canvas", dst);
        let image = dst;
        let clip = p.with_clip_rect(dst);
        pic(&clip, image, self.gpu.cad.ids[0]);
        let (resp, moved) = orbit(ui, dst, &mut self.view.editor, "edit view");
        self.dirty |= moved;
        if resp.double_clicked() && self.snap.is_none() {
            self.view.editor = Orbit::new(
                -56.,
                26.,
                self.state.project().robot.scale().max_element() * 1.7,
            );
            self.dirty = true
        }
        let eye = self.gpu.last_editor;
        for &z in &self.state.plan().scenario.rules.forbidden {
            crate::risk_ui::box_lines(&clip, dst, eye, z, RED);
        }
        if self.flow.layer == Layer::Task
            && let Some(z) = self.state.plan().scenario.rules.zone
        {
            crate::risk_ui::box_lines(&clip, dst, eye, z, MINT);
        }
        if self.flow.layer == Layer::Task {
            crate::wizard::draw_envelope(
                &clip,
                dst,
                eye,
                self.state.plan().scenario.settings,
                self.state.project().robot.scale(),
            );
        }
        let mut drag = None;
        let picking = self.snap.is_some();
        let points = matches!(self.flow.layer, Layer::Blind | Layer::Solo);
        if !picking && points {
            self.paint_layer(&clip, dst, eye, &resp);
        }
        if picking {
            let mut options = child(
                ui,
                rect(r.left() + 13., r.top() + 52., w, 36.),
                "mount_kind",
            );
            options.horizontal(|ui| {
                if matches!(self.editor, EditType::Unit(_)) {
                    for (k, name) in [
                        (Fit::Half, "半嵌入"),
                        (Fit::Exposed, "外置"),
                        (Fit::Flush, "内嵌"),
                    ] {
                        if chip(ui, name, self.snap_fit == k).clicked() {
                            self.snap_fit = k;
                        }
                    }
                }
                ui.checkbox(&mut self.snap_normal, "沿壳面法线");
            });
            if let Some(mouse) = resp
                .hover_pos()
                .filter(|m| m.y > r.top() + 93. && image.contains(*m))
            {
                let ndc = (mouse - image.min) / image.size() * 2. - Vec2::splat(1.);
                let ray = (eye.forward + eye.right * ndc.x * eye.tan[0]
                    - eye.up * ndc.y * eye.tan[1])
                    .normalize();
                let geo = self
                    .picker
                    .get_or_insert_with(|| crate::spatial::Bvh::new(&self.hull));
                if let Some((pt, normal)) = geo.pick(eye.pos, ray) {
                    ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                    clip.circle_stroke(mouse, 9., Stroke::new(2_f32, MINT));
                    clip.circle_filled(mouse, 2.5, INK);
                    if let Some(edge) = projected(eye, image, pt + normal * 0.28) {
                        clip.line_segment([mouse, edge], Stroke::new(2_f32, MINT));
                    }
                    let hint = rect(
                        dst.left() + 14.,
                        dst.bottom() - 45.,
                        (dst.width() - 28.).min(390.),
                        33.,
                    );
                    clip.rect_filled(hint, 5, Color32::from_black_alpha(203));
                    txt(
                        &clip,
                        hint.left_center() + vec2(11., 0.),
                        Align2::LEFT_CENTER,
                        format!(
                            "壳面   X {:.0}     Y {:.0}     Z {:.0} mm   ·   单击放置",
                            pt.x * 1000.,
                            pt.y * 1000.,
                            pt.z * 1000.
                        ),
                        13.,
                        TEXT,
                    );
                    if resp.clicked() {
                        let plan = self.state.plan_mut();
                        let (pose, offset) = match self.editor {
                            EditType::Unit(k) => {
                                let c = &mut plan.units[k];
                                let offset = -self.snap_fit.inset_mm(c.camera.length);
                                c.anchor = Some(self.snap_fit);
                                (&mut c.pose, offset)
                            }
                            EditType::Light(k) => {
                                let l = &mut plan.lamps[k];
                                (&mut l.pose, l.light.length + 2.)
                            }
                            _ => unreachable!(),
                        };
                        if self.snap_normal {
                            pose.angles[0] = normal.y.atan2(normal.x).to_degrees();
                            pose.angles[1] = -normal.z.clamp(-1., 1.).asin().to_degrees();
                        }
                        pose.xyz = (pt * 1000. + pose.dir() * offset)
                            .to_array()
                            .map(|x| (x * 10.).round() * 0.1);
                        self.snap = None;
                        self.note("已放置，可继续微调。需复核舱内净空与开孔。");
                    }
                } else if resp.clicked() {
                    self.warn("请点击机身轮廓内的表面");
                }
            }
        }
        let plan = self.state.plan();
        let mut tags = vec![];
        for (i, c) in plan.units.iter().enumerate() {
            let oc = c.optic(self.ocean.zoom);
            let active = self.editor == EditType::Unit(i);
            if !picking && c.enabled && (self.fovs == 2 || self.fovs == 1 && active) {
                sight(
                    &clip,
                    eye,
                    image,
                    oc,
                    self.cone_distance,
                    if active { MINT } else { rgb(0x559fca) },
                );
            }
            if !matches!(self.editor, EditType::Light(_)) || self.fovs == 2 {
                tags.push((oc.pos, c.id.clone(), EditType::Unit(i), c.locked, c.main));
            }
        }
        for (i, l) in plan.lamps.iter().enumerate() {
            let pt = l.pose.pos();
            if !picking && self.editor == EditType::Light(i) {
                let v = l.pose.rotation();
                let half = l.light.beam.to_radians() * 0.5;
                if let Some(at) = projected(eye, image, pt) {
                    let mut prev = None;
                    for j in 0..=48 {
                        let a = j as f32 * std::f32::consts::TAU / 48.;
                        let ray =
                            v * Vec3::new(half.cos(), a.cos() * half.sin(), a.sin() * half.sin());
                        let cur = projected(eye, image, pt + ray * self.cone_distance);
                        if let Some(q) = cur {
                            if let Some(s) = prev {
                                clip.line_segment([s, q], Stroke::new(1.5_f32, AMBER));
                            }
                            if j % 6 == 0 {
                                clip.line_segment(
                                    [at, q],
                                    Stroke::new(1_f32, AMBER.gamma_multiply(0.75)),
                                );
                            }
                        }
                        prev = cur;
                    }
                }
            }
            if matches!(self.editor, EditType::Light(_)) {
                tags.push((pt, l.id.clone(), EditType::Light(i), false, true));
            }
        }
        let trace = self.flow.trace.is_some() && !picking && !points;
        let mut taken = Vec::new();
        if trace {
            taken.push(rect(dst.left(), dst.top(), dst.width(), 47.));
            if let Some(mark) = self.paint_trace(&clip, dst, eye) {
                taken.push(Rect::from_center_size(mark, Vec2::splat(34.)));
            }
        }
        let geometry = self
            .picker
            .get_or_insert_with(|| crate::spatial::Bvh::new(&self.hull));
        let mut focus = false;
        let mut rear_count = 0;
        let mut marks = Vec::new();
        for (q, id, key, locked, warm) in tags {
            if picking || !self.markers && self.editor != key {
                continue;
            }
            let Some(at) = projected(eye, image, q).filter(|p| dst.contains(*p)) else {
                continue;
            };
            let behind = geometry.blocks(eye.pos, q);
            if behind {
                rear_count += 1;
                if !self.flow.rear_tags && self.editor != key {
                    continue;
                }
            }
            marks.push((at, behind, q, id, key, locked, warm));
        }
        marks.sort_by_key(|(_, behind, _, _, key, _, _)| (key != &self.editor, *behind));
        let anchors = marks.iter().map(|v| v.0).collect::<Vec<_>>();
        let shelf = Rect::from_min_max(
            dst.min + vec2(7., if dst.height() > 240. { 37. } else { 6. }),
            dst.max - vec2(7., 6.),
        );
        if !picking {
            taken.push(rect(dst.left() + 3., dst.bottom() - 85., 80., 80.));
            if dst.height() > 208. {
                taken.push(rect(dst.right() - 44., dst.bottom() - 80., 36., 72.));
            }
        }
        let mut labels = vec![];
        for (at, behind, q, id, key, locked, warm) in marks {
            let selected = self.editor == key;
            let muted = behind && !selected;
            let locked = locked || !self.flow.editing || self.state.project().selection().is_some();
            let width = (id.chars().count() as f32 * 7.5 + 19.).clamp(44., 100.);
            let label = label_box(at, shelf, &anchors, &taken, vec2(width, 23.));
            taken.push(label);
            let color = if selected {
                MINT
            } else if muted {
                rgb(0xb2c1d4)
            } else if warm {
                AMBER
            } else {
                TEXT
            };
            let leader = if selected {
                MINT
            } else if muted {
                rgb(0x94aabb)
            } else {
                color
            };
            let ends = [at, label.center()];
            if behind {
                for line in Shape::dashed_line(
                    &ends,
                    Stroke::new(2.7_f32, Color32::from_black_alpha(130)),
                    4.,
                    3.,
                ) {
                    clip.add(line);
                }
                for line in Shape::dashed_line(&ends, Stroke::new(1.15_f32, leader), 4., 3.) {
                    clip.add(line);
                }
                clip.circle_stroke(at, 3.6, Stroke::new(2.5_f32, BG));
                clip.circle_stroke(at, 3.6, Stroke::new(1.45_f32, leader));
            } else {
                clip.line_segment(ends, Stroke::new(2.6_f32, Color32::from_black_alpha(112)));
                clip.line_segment(ends, Stroke::new(1.1_f32, leader));
                clip.circle_filled(at, 4., INK);
                clip.circle_filled(at, 2.7, color);
            }
            if selected {
                clip.circle_stroke(at, 7., Stroke::new(1.7_f32, MINT));
            }
            labels.push((label, behind, q, id, key, locked, selected, color));
        }
        for (label, behind, q, id, key, locked, selected, color) in labels {
            let tip = match key {
                EditType::Unit(i) => format!("{}  {}", id, self.state.plan().units[i].label),
                EditType::Light(i) => format!("{}  {}", id, self.state.plan().lamps[i].light.name),
                _ => id.clone(),
            };
            crate::shots::track(("mount", &id), label);
            let res = ui
                .interact(
                    label,
                    ui.make_persistent_id(("label", &id)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(if locked {
                    CursorIcon::PointingHand
                } else {
                    CursorIcon::Grab
                })
                .on_hover_text(format!(
                    "{}{}\n双击定位{}",
                    tip,
                    if behind {
                        "  ·  当前视角被机体遮挡"
                    } else {
                        ""
                    },
                    if locked {
                        ""
                    } else if matches!(key, EditType::Unit(_)) {
                        "  ·  拖动沿机壳移动  ·  Shift 自由拖动"
                    } else {
                        "  ·  拖动调整位置"
                    }
                ));
            clip.rect_filled(
                label,
                5,
                if selected {
                    MINT
                } else if res.hovered() {
                    HOVER
                } else if behind {
                    rgb(0x293747)
                } else {
                    BG
                },
            );
            if behind {
                clip.rect_stroke(
                    label,
                    5,
                    Stroke::new(1_f32, if selected { INK } else { rgb(0x7791a8) }),
                    StrokeKind::Inside,
                );
            }
            mono(
                &clip,
                label.center(),
                Align2::CENTER_CENTER,
                short(&id, 9),
                12.5,
                if selected { INK } else { color },
            );
            if res.clicked() || res.drag_started() {
                self.editor = key.clone();
                self.dirty = true;
            }
            if res.double_clicked() {
                focus = true;
            }
            if res.dragged() && !locked {
                let delta = res.drag_delta();
                let z = eye.forward.dot(q - eye.pos);
                let v = (eye.right * delta.x * eye.tan[0] / image.width()
                    - eye.up * delta.y * eye.tan[1] / image.height())
                    * 2000.
                    * z;
                drag = Some((key, v));
            }
        }
        if focus {
            self.focus_device();
        }
        if let Some((key, v)) = drag
            && v.length_squared() > 0.
        {
            let free = ui.input(|i| i.modifiers.shift);
            let plan = self.state.plan();
            let absolute = |a: [f32; 3]| {
                (Vec3::from(a) + v)
                    .to_array()
                    .map(|x| (x * 10.).round() * 0.1)
            };
            match key {
                EditType::Unit(i) => {
                    let c = &plan.units[i];
                    let fit = c.anchor.unwrap_or(plan.scenario.fit);
                    let position = if free {
                        Some(absolute(c.pose.xyz))
                    } else {
                        slide_on_hull(
                            self.picker.as_ref().unwrap(),
                            &self.state.project().robot,
                            c,
                            fit,
                            v,
                            eye.pos,
                        )
                    };
                    if let Some(at) = position {
                        self.state.plan_mut().units[i].pose.xyz = at;
                    } else {
                        clip.rect_filled(
                            rect(
                                dst.left() + 10.,
                                dst.bottom() - 38.,
                                (dst.width() - 20.).min(324.),
                                30.,
                            ),
                            4,
                            BG,
                        );
                        txt(
                            &clip,
                            pos2(dst.left() + 22., dst.bottom() - 23.),
                            Align2::LEFT_CENTER,
                            "已到壳面边缘，可重新取点或按 Shift 移动",
                            12.5,
                            AMBER,
                        );
                    }
                }
                EditType::Light(i) => {
                    self.state.plan_mut().lamps[i].pose.xyz = absolute(plan.lamps[i].pose.xyz)
                }
                _ => {}
            }
        }
        if !picking {
            if trace {
                self.trace_toolbar(ui, dst);
            } else if dst.height() > 240. && !points {
                let tip = if self.flow.editing
                    && matches!(self.editor, EditType::Unit(_))
                    && dst.width() > 480.
                {
                    "拖动编号沿壳面移动    ·    Shift 自由移动"
                } else if self.flow.editing {
                    "拖动编号移动设备"
                } else {
                    "双击编号定位"
                };
                let tip = if rear_count > 0 && self.markers && self.flow.rear_tags {
                    format!("{tip}    ·    虚线表示机身遮挡")
                } else {
                    format!("{tip}    ·    拖动旋转    ·    滚轮缩放")
                };
                txt(
                    &clip,
                    dst.min + vec2(14., 12.),
                    Align2::LEFT_TOP,
                    tip,
                    12.,
                    SUB,
                );
                if self.flow.layer == Layer::Task && dst.width() >= 545. {
                    txt(
                        &clip,
                        dst.right_top() + vec2(-14., 12.),
                        Align2::RIGHT_TOP,
                        crate::workflow::task_name(self.state.plan().scenario.settings.task),
                        12.,
                        BLUE,
                    );
                }
            }
            axes(&clip, dst.left_bottom() + vec2(43., -43.), eye);
            if dst.height() > 208. {
                for (i, ic, ratio, name) in [
                    (0, Icon::ZoomIn, 0.83, "放大"),
                    (1, Icon::ZoomOut, 1.20, "缩小"),
                ] {
                    let b = rect(
                        dst.right() - 41.,
                        dst.bottom() - 76. + i as f32 * 34.,
                        30.,
                        30.,
                    );
                    if command(ui, b, ("cad-zoom", i), Some(ic), "", Tone::Secondary)
                        .on_hover_text(name)
                        .clicked()
                    {
                        self.view.editor.distance =
                            (self.view.editor.distance * ratio).clamp(0.13, 120.);
                        self.dirty = true;
                    }
                }
            }
        }
        self.layer_controls(ui, r);
    }
    /// Render the same samples used by the result panel, with the editor's
    /// actual projection and occluders. A pick opens the per-lens inspector.
    fn paint_layer(&mut self, clip: &Painter, dst: Rect, eye: Optical, resp: &Response) {
        let Some(report) = self.analysis.report(&self.state) else {
            txt(
                clip,
                dst.min + vec2(14., 12.),
                Align2::LEFT_TOP,
                if self.analysis.busy() {
                    "正在更新覆盖点"
                } else {
                    "等待布局评估"
                },
                12.5,
                SUB,
            );
            return;
        };
        let (points, title, color) = match self.flow.layer {
            Layer::Blind => (&report.blind_points, "近场盲区".to_owned(), rgb(0xff6659)),
            Layer::Solo if matches!(self.editor, EditType::Light(_)) => {
                let EditType::Light(i) = self.editor else {
                    return;
                };
                let Some(light) = report.near_lamps.get(i) else {
                    return;
                };
                let id = &self.state.plan().lamps[i].id;
                (&light.exclusive_points, format!("仅 {id} 光达"), AMBER)
            }
            Layer::Solo => {
                let lens = match self.editor {
                    EditType::Unit(k) => self.state.plan().units.get(k),
                    _ => None,
                };
                let Some((cam, k)) =
                    lens.and_then(|c| report.rig.eye_index(&c.id).map(|idx| (c, idx)))
                else {
                    txt(
                        clip,
                        dst.min + vec2(14., 12.),
                        Align2::LEFT_TOP,
                        "请选择一台已启用的环视相机查看独占区域",
                        13.,
                        SUB,
                    );
                    return;
                };
                (&report.solo_points[k], format!("仅 {} 可见", cam.id), MINT)
            }
            _ => return,
        };
        let step = points.len().div_ceil(4000).max(1);
        let size = (dst.width() * 0.006).clamp(3.5, 6.5);
        let mut mesh = egui::Mesh::default();
        let mut nearest = None;
        let mut best = 105.;
        for &q in points.iter().step_by(step) {
            let Some(at) = projected(eye, dst, q) else {
                continue;
            };
            if !dst.contains(at) || report.rig.blocker(eye.pos, q, usize::MAX).is_some() {
                continue;
            }
            mesh.add_colored_rect(
                Rect::from_center_size(at, Vec2::splat(size)),
                color.gamma_multiply(0.72),
            );
            if let Some(cursor) = resp.hover_pos() {
                let d = cursor.distance_sq(at);
                if d < best {
                    best = d;
                    nearest = Some((q, at));
                }
            }
        }
        let visible = !mesh.vertices.is_empty();
        if let Some(v) = mesh.vertices.iter().step_by(4).find(|v| {
            v.pos.distance(dst.center()) < dst.height() * 0.4
                && v.pos.x < dst.center().x - dst.width() * 0.13
        }) {
            crate::shots::track(
                "cad-point",
                Rect::from_center_size(v.pos + Vec2::splat(size * 0.5), vec2(2., 2.)),
            );
        }
        if visible {
            clip.add(Shape::mesh(mesh));
        }
        let note = if points.is_empty() {
            "当前无采样点"
        } else if !visible {
            "旋转查看背面"
        } else if step == 1 {
            "单击采样点诊断"
        } else {
            "抽样显示，单击点诊断"
        };
        let r = rect(
            dst.left() + 10.,
            dst.top() + 9.,
            (dst.width() - 20.).min(if step > 1 { 338. } else { 290. }),
            28.,
        );
        clip.rect_filled(r, 5, Color32::from_black_alpha(180));
        clip.circle_filled(r.left_center() + vec2(13., 0.), 4., color);
        fit_text(
            clip,
            rect(r.left() + 26., r.top(), r.width() - 30., r.height()),
            format!("{title}   {} 点     ·     {note}", points.len()),
            FontId::proportional(12.5),
            TEXT,
        );
        if let Some((point, at)) = nearest {
            resp.ctx.set_cursor_icon(CursorIcon::Crosshair);
            clip.circle_stroke(at, 7., Stroke::new(3_f32, BG));
            clip.circle_stroke(at, 8., Stroke::new(1.5_f32, TEXT));
            let p = point * 1000.;
            let r = rect(dst.center().x - 126., dst.bottom() - 39., 252., 29.);
            clip.rect_filled(r, 4, Color32::from_black_alpha(215));
            mono(
                clip,
                r.center(),
                Align2::CENTER_CENTER,
                format!("X {:.0}    Y {:.0}    Z {:.0} mm", p.x, p.y, p.z),
                12.5,
                TEXT,
            );
            if resp.clicked() {
                self.analysis.diagnostic = Some(point);
            }
        }
    }
    pub(crate) fn change_layer(&mut self, next: Layer) {
        if next != Layer::Model {
            self.clear_trace();
        }
        let previous = self.flow.layer;
        let scale = self.state.project().robot.scale().max_element();
        if previous == Layer::Model {
            self.flow.saved_view = Some(self.view.editor);
        }
        if next == Layer::Model {
            if let Some(saved) = self.flow.saved_view.take() {
                self.view.editor = saved;
            }
        } else if next == Layer::Task {
            self.view.editor = Orbit::new(-63., 18., self.task_distance());
        } else if previous == Layer::Model || previous == Layer::Task {
            let outer = self.state.plan().scenario.settings.outer;
            let old = self.flow.saved_view.unwrap_or(self.view.editor);
            self.view.editor = Orbit {
                distance: (scale + 2. * outer) * 1.35,
                target: Vec3::ZERO,
                ..old
            };
        }
        if next == Layer::Solo
            && !matches!(self.editor, EditType::Light(_))
            && !matches!(self.editor,EditType::Unit(k) if self.state.plan().units.get(k).is_some_and(|u|u.enabled&&!u.main))
            && let Some(k) = self
                .state
                .plan()
                .units
                .iter()
                .position(|u| u.enabled && !u.main)
        {
            self.show_unit(k);
        }
        self.flow.layer = next;
        self.dirty = true;
    }
    fn layer_controls(&mut self, ui: &mut Ui, r: Rect) {
        let foot = rect(r.left() + 10., r.bottom() - 42., r.width() - 20., 34.);
        let slim = foot.width() < 580.;
        let span = if slim { 168. } else { 218. };
        let b = rect(foot.left(), foot.top(), span, 34.);
        let names = if slim {
            ["视场关", "单台", "全部"]
        } else {
            ["隐藏视场", "选中视场", "全部视场"]
        };
        if let Some(i) = segment(ui, b, "cad-fov", &names, self.fovs) {
            self.fovs = i;
        }
        let w = if slim {
            183.
        } else {
            (foot.width() - span - 133.).clamp(198., 242.)
        };
        let modes = rect(b.right() + 8., foot.top(), w, 34.);
        let names = if slim || w < 224. {
            ["模型", "盲区", "独占", "目标"]
        } else if matches!(self.editor, EditType::Light(_)) {
            ["模型", "盲区", "本灯独占", "目标面"]
        } else {
            ["模型", "盲区", "本机独占", "目标面"]
        };
        let options = [Layer::Model, Layer::Blind, Layer::Solo, Layer::Task];
        if let Some(i) = segment(ui, modes, "cad-layer", &names, self.flow.layer as usize)
            && options[i] != self.flow.layer
        {
            self.change_layer(options[i]);
        }
        let mut tools = child(
            ui,
            rect(
                modes.right() + 9.,
                foot.top(),
                foot.right() - modes.right() - 9.,
                36.,
            ),
            "vis",
        );
        tools.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            ui.checkbox(&mut self.markers, "编号");
            ui.add_enabled_ui(self.markers, |ui| {
                ui.checkbox(&mut self.flow.rear_tags, "背面")
                    .on_hover_text("显示被机体挡住的设备编号");
            });
            let lines = self.fovs != 0 || matches!(self.editor, EditType::Light(_));
            if lines && ui.available_width() >= 108. {
                ui.add(
                    DragValue::new(&mut self.cone_distance)
                        .prefix("视距线 ")
                        .suffix(" m")
                        .speed(0.02)
                        .range(0.05..=20.),
                )
                .on_hover_text("只改变示意线长度，不限制实际视距");
            }
        });
    }
    pub(crate) fn properties(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        let mut delete = false;
        let mut mirror = false;
        let mut duplicate = false;
        let mut next = None;
        let plan = self.state.plan();
        let id = match self.editor {
            EditType::Unit(i) => plan.units.get(i).map(|u| &u.id),
            EditType::Light(i) => plan.lamps.get(i).map(|l| &l.id),
            EditType::Robot => None,
        };
        if let Some(id) = id
            && let Some(rep) = self.analysis.report(&self.state)
        {
            for warning in rep
                .issues
                .iter()
                .filter(|msg| msg.split_whitespace().any(|key| key == id))
                .take(2)
            {
                tag(ui, warning, AMBER);
            }
        }
        match self.editor.clone() {
            EditType::Robot => {
                title(ui, "机身与基准");
                line(ui);
                let rob = &self.state.project().robot;
                ui.label(&rob.name);
                sub(
                    ui,
                    format!(
                        "长 {:.0}  ×  宽 {:.0}  ×  高 {:.0} mm",
                        rob.mm[0], rob.mm[1], rob.mm[2]
                    ),
                );
                line(ui);
                sub(
                    ui,
                    "机身中心为原点。X 向前，Y 向左，Z 向上。镜头以设备后端面中心定位，灯具以出光面中心定位。",
                );
                if primary(ui, "从设备库选择机体").clicked() {
                    self.catalog(0);
                }
            }
            EditType::Unit(i) => {
                let plan_fit = plan.scenario.fit;
                let cams = &self.state.library.cameras;
                let u = &mut self.state.projects[self.state.active].plan_mut().units[i];
                title(ui, &format!("{}   相机属性", u.id));
                ui.add(
                    TextEdit::singleline(&mut u.label)
                        .desired_width(w - 12.)
                        .margin(Margin::symmetric(6, 6))
                        .char_limit(24),
                );
                ComboBox::from_id_salt("lens_profile")
                    .width(w - 2.)
                    .truncate()
                    .selected_text(short(&u.camera.name, 24))
                    .show_ui(ui, |ui| {
                        for c in cams {
                            if ui.selectable_label(*c == u.camera, &c.name).clicked() {
                                u.camera = c.clone();
                            }
                        }
                    });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut u.enabled, "启用");
                    ui.checkbox(&mut u.locked, "锁定位姿");
                    ui.checkbox(&mut u.main, "主视")
                        .on_hover_text("主视不参与环视融合");
                });
                line(ui);
                if !self.flow.preview_strip
                    && let Some(id) = self.gpu.streams.ids.get(i)
                {
                    let (r, resp) = ui.allocate_exact_size(vec2(w, w * 0.53), Sense::click());
                    ui.painter().rect_filled(r, 6, BG);
                    if self.view.selected == Some(i) && u.enabled {
                        pic(
                            ui.painter(),
                            image_rect(r, u.camera.width as f32 / u.camera.height as f32),
                            *id,
                        );
                    } else {
                        txt(
                            ui.painter(),
                            r.center(),
                            Align2::CENTER_CENTER,
                            if u.enabled {
                                "预览更新中"
                            } else {
                                "输入已关闭"
                            },
                            13.,
                            DIM,
                        );
                    }
                    if resp.on_hover_text("在仿真中放大此路画面").clicked() {
                        next = Some(i)
                    }
                }
                if u.locked {
                    tag(ui, "位姿已锁定，智能分析会保留此机位", AMBER);
                }
                pose_edit(ui, &mut u.pose, u.locked);
                let anchor = u.anchor.unwrap_or(plan_fit);
                sub(
                    ui,
                    format!(
                        "{}  ·  后端面中心，左偏和下俯为正。",
                        crate::workflow::fit_label(anchor)
                    ),
                );
                line(ui);
                if let Some(c) = &u.camera.calibration {
                    tag(
                        ui,
                        format!("已加载鱼眼内参 · {} × {}", c.width, c.height),
                        MINT,
                    );
                    if ui.button("本机位改用标称视场").clicked() {
                        u.camera.calibration = None;
                        u.camera.residuals = None;
                    }
                } else if u.camera.port.is_some() {
                    let f = u.camera.water_fov();
                    tag(ui, format!("平窗估算   {:.1}° × {:.1}°", f[0], f[1]), BLUE);
                    if ui.button("本机位改用水下标称视场").clicked() {
                        u.camera.port = None;
                    }
                } else {
                    sub(ui, "水下视场  /  °    ·    仅此实例");
                    ui.horizontal(|ui| {
                        ui.label("水平");
                        ui.add(
                            DragValue::new(&mut u.camera.fov[0])
                                .range(1.0..=179.0)
                                .speed(0.2),
                        );
                        ui.label("垂直");
                        ui.add(
                            DragValue::new(&mut u.camera.fov[1])
                                .range(1.0..=179.0)
                                .speed(0.2),
                        );
                    });
                    ui.checkbox(&mut u.camera.equidistant, "等距鱼眼近似")
                        .on_hover_text(
                            "默认矩形近似。等距预览按五面视图重采样，边角超过 90° 时无输入。",
                        );
                }
                optical_setting(ui, &mut u.camera);
                line(ui);
                (duplicate, mirror, delete) = unit_actions(ui, u.locked);
            }
            EditType::Light(i) => {
                let lights = &self.state.library.lights;
                let l = &mut self.state.projects[self.state.active].plan_mut().lamps[i];
                title(ui, &format!("{}   补光灯属性", l.id));
                ui.add(
                    TextEdit::singleline(&mut l.label)
                        .desired_width(w - 12.)
                        .margin(Margin::symmetric(6, 6))
                        .char_limit(24),
                );
                ComboBox::from_id_salt("lamp_type")
                    .width(w - 2.)
                    .truncate()
                    .selected_text(short(&l.light.name, 24))
                    .show_ui(ui, |ui| {
                        for c in lights {
                            if ui.selectable_label(*c == l.light, &c.name).clicked() {
                                l.light = c.clone()
                            }
                        }
                    });
                sub(
                    ui,
                    format!(
                        "{} lm · {} W · {}° 光束角",
                        l.light.lumen, l.light.watts, l.light.beam
                    ),
                );
                line(ui);
                let mut val = l.power * 100.;
                ui.horizontal(|ui| {
                    sub(ui, "光束角试算");
                    ui.add(
                        DragValue::new(&mut l.light.beam)
                            .suffix("°")
                            .range(1.0..=179.)
                            .speed(0.5),
                    )
                    .on_hover_text("仅模拟此灯的光束，不代表实物可变角");
                });
                if ui
                    .add(Slider::new(&mut val, 0.0..=100.).suffix("%").text("亮度"))
                    .changed()
                {
                    l.power = val / 100.
                }
                pose_edit(ui, &mut l.pose, false);
                sub(
                    ui,
                    "位置为出光面中心。光束按圆锥近似，调节亮度不改变标称光束角。",
                );
                let sync = ui.button("同步至同名灯组").clicked();
                let power = l.power;
                let name = l.label.clone();
                if sync {
                    for v in &mut self.state.plan_mut().lamps {
                        if v.label == name {
                            v.power = power;
                        }
                    }
                }
                line(ui);
                (duplicate, mirror, delete) = unit_actions(ui, false);
            }
        }
        if let Some(i) = next {
            self.expand_stream(Some(i));
            self.focus = Some(Focus::Camera(i));
        }
        let plan = self.state.plan_mut();
        if delete {
            match self.editor {
                EditType::Unit(i) => {
                    plan.units.remove(i);
                }
                EditType::Light(i) => {
                    plan.lamps.remove(i);
                }
                _ => {}
            }
            self.editor = EditType::Robot;
        }
        if duplicate || mirror {
            match self.editor {
                EditType::Unit(i) if plan.units.len() < MAX_CAM => {
                    let mut item = plan.units[i].clone();
                    item.id = plan.uid();
                    item.locked = false;
                    if mirror {
                        item.pose.mirror();
                        item.label = format!("镜像 {}", item.label)
                    } else {
                        item.pose.xyz[1] += item.camera.diameter + 10.;
                    }
                    self.editor = EditType::Unit(plan.units.len());
                    plan.units.push(item);
                }
                EditType::Light(i) if plan.lamps.len() < MAX_LAMP => {
                    let mut l = plan.lamps[i].clone();
                    l.id = lamp_id(plan);
                    if mirror {
                        l.pose.mirror()
                    } else {
                        l.pose.xyz[1] += l.light.diameter + 10.;
                    }
                    self.editor = EditType::Light(plan.lamps.len());
                    plan.lamps.push(l);
                }
                _ => self.warn("达到当前实时资源上限"),
            }
        }
    }
}
pub fn lamp_id(p: &Plan) -> String {
    (1..1000)
        .map(|v| format!("L{v:02}"))
        .find(|s| p.lamps.iter().all(|l| l.id != *s) && p.units.iter().all(|u| u.id != *s))
        .unwrap()
}
