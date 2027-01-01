//! A pin stays in robot coordinates. Only the selected device changes while
//! cycling through cameras, editing a pose, or inspecting another candidate.
use crate::{app::*, editor::projected, model::Optical, sim::Orbit, theme::*, workflow::Layer};
use bevy_math::Vec3;
use egui::*;

#[derive(Clone, Copy)]
pub struct Trace {
    pub q: Vec3,
    restore: Orbit,
    fovs: usize,
}
struct Beam {
    id: String,
    pos: Vec3,
    state: String,
    tint: Color32,
    raw: Option<usize>,
}

// Look at both endpoints broadside from the outside of the hull. Keep the ray
// within the editor's 35-degree vertical lens, including its status strip.
fn fit(origin: Vec3, q: Vec3, size: Vec3) -> Orbit {
    let axis = q - origin;
    let center = (q + origin) * 0.5;
    let scale = size.max(Vec3::splat(0.01));
    let n = (center / scale).normalize_or_zero();
    let mut side = axis.cross(Vec3::Z).normalize_or_zero();
    if side.length_squared() < 0.1 {
        side = Vec3::new(0.35, -0.94, 0.)
    }
    if side.dot(n) < 0. {
        side = -side
    }
    // For a ray running alongside the hull, viewing down the transverse axis
    // makes a valid path look as though it passes through the solid body.
    // Look down/up along Z instead, and keep the hull in the framing.
    let lateral = axis.z.abs() < axis.length() * 0.42 && center.z.abs() < scale.z * 0.56;
    let el = if lateral {
        if center.z < -0.28 * scale.z {
            -6.0
        } else {
            6.0
        }
    } else if n.z < -0.18 {
        -0.39
    } else {
        0.42
    };
    let dir = (side + n * 0.53 + Vec3::Z * el).normalize_or_zero();
    let mut orbit = Orbit {
        target: if lateral { center * 0.64 } else { center },
        az: dir.y.atan2(dir.x),
        el: dir.z.clamp(-0.988, 0.988).asin(),
        distance: 1.,
    };
    let cam = orbit.camera(1.46, 35.);
    orbit.distance = (scale.max_element() * if lateral { 1.34 } else { 1.18 }).max(0.24);
    for point in [origin, q] {
        let h = point - orbit.target;
        let side = h.dot(cam.right).abs() / cam.tan[0] / 0.73;
        let vertical = h.dot(cam.up).abs() / cam.tan[1] / 0.60;
        orbit.distance = orbit
            .distance
            .max(vertical.max(side) + h.dot(cam.forward).abs());
    }
    orbit
}
impl Studio {
    pub(crate) fn clear_trace(&mut self) {
        if let Some(trace) = self.flow.trace.take() {
            self.view.editor = trace.restore;
            self.fovs = trace.fovs;
            self.dirty = true;
        }
    }
    pub(crate) fn trace_device(&mut self, device: EditType, q: Vec3) {
        self.review_view(Page::Layout);
        if self.flow.layer != Layer::Model {
            self.change_layer(Layer::Model)
        }
        self.snap = None;
        if let EditType::Unit(k) = device {
            self.show_unit(k)
        } else {
            self.editor = device
        }
        let trace = Trace {
            q,
            restore: self.flow.trace.map_or(self.view.editor, |t| t.restore),
            fovs: self.flow.trace.map_or(self.fovs, |t| t.fovs),
        };
        self.flow.trace = Some(trace);
        self.frame_trace();
        self.fovs = 1;
        self.dirty = true;
    }
    pub(crate) fn return_to_mount(&mut self, i: usize) {
        if let Some((k, q)) = self.flow.probe
            && k == i
        {
            self.trace_device(EditType::Unit(i), q)
        } else {
            self.review_view(Page::Layout);
            self.show_unit(i);
            self.focus_device();
        }
    }
    pub(crate) fn frame_trace(&mut self) {
        if let Some(pin) = self.flow.trace
            && let Some(beam) = self.trace_beam(pin.q)
        {
            self.view.editor = fit(beam.pos, pin.q, self.state.project().robot.scale());
            self.dirty = true;
        }
    }
    fn trace_beam(&self, q: Vec3) -> Option<Beam> {
        let plan = self.state.plan();
        let report = self.analysis.report(&self.state);
        let waiting = || ("待复核".into(), SUB);
        let status = |from: Vec3, id: &str| -> Option<String> {
            let rig = &report?.rig;
            if rig.hull.inside(q) || rig.occupied(q) {
                return Some("目标在实体内".into());
            }
            let own = rig
                .bodies
                .iter()
                .position(|(name, _)| name == id)
                .unwrap_or(usize::MAX);
            rig.blocker(from, q, own)
                .map(|block| format!("被 {block} 遮挡"))
        };
        match self.editor {
            EditType::Unit(i) => {
                let c = plan.units.get(i)?;
                let optical = c.optic(self.ocean.zoom);
                let pos = optical.pos;
                let (state, tint) = if !c.enabled {
                    ("已停用".into(), SUB)
                } else if optical.project(q).is_none() {
                    ("超出视场".into(), RED)
                } else if report.is_none() {
                    waiting()
                } else if let Some(reason) = status(pos, &c.id) {
                    (reason, RED)
                } else if c.main {
                    ("主视通视".into(), AMBER)
                } else {
                    ("通视".into(), MINT)
                };
                Some(Beam {
                    id: c.id.clone(),
                    pos,
                    state,
                    tint,
                    raw: c.enabled.then_some(i),
                })
            }
            EditType::Light(i) => {
                let light = plan.lamps.get(i)?;
                let pos = light.pose.pos();
                let (state, tint) = if !self.analysis.settings.lamp_on || light.power <= 0. {
                    ("未补光".into(), SUB)
                } else if report.is_none() {
                    waiting()
                } else if let Some(reason) = status(pos, &light.id) {
                    (reason, RED)
                } else if report?.rig.light_mask(q) & (1 << i) != 0 {
                    ("直射可达".into(), AMBER)
                } else {
                    ("超出光束".into(), RED)
                };
                Some(Beam {
                    id: light.id.clone(),
                    pos,
                    state,
                    tint,
                    raw: None,
                })
            }
            EditType::Robot => None,
        }
    }

    pub(crate) fn paint_trace(&self, p: &Painter, dst: Rect, eye: Optical) -> Option<Pos2> {
        let pin = self.flow.trace?;
        let b = projected(eye, dst, pin.q)?;
        let beam = self.trace_beam(pin.q)?;
        let col = beam.tint;
        if let Some(a) = projected(eye, dst, beam.pos) {
            let line = [a, b];
            p.line_segment(line, Stroke::new(4_f32, Color32::from_black_alpha(128)));
            if col == RED || col == SUB {
                p.extend(Shape::dashed_line(&line, Stroke::new(1.8_f32, col), 6., 4.));
            } else {
                p.line_segment(line, Stroke::new(1.85_f32, col));
            }
        }
        p.circle_filled(b, 7.5, BG);
        p.circle_stroke(b, 7.5, Stroke::new(2_f32, col));
        p.circle_filled(b, 2.7, TEXT);
        for d in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
            p.line_segment([b + d * 9., b + d * 14.], Stroke::new(1.6_f32, col));
        }
        Some(b)
    }
    pub(crate) fn trace_toolbar(&mut self, ui: &mut Ui, dst: Rect) {
        let Some(pin) = self.flow.trace else { return };
        let Some(beam) = self.trace_beam(pin.q) else {
            self.clear_trace();
            return;
        };
        let p = ui.painter().with_clip_rect(dst);
        let r = rect(
            dst.left() + 9.,
            dst.top() + 8.,
            (dst.width() - 18.).min(660.),
            36.,
        );
        p.rect_filled(r, 6, Color32::from_black_alpha(196));
        let mut x = r.right() - 34.;
        if command(
            ui,
            rect(x, r.top() + 3., 30., 30.),
            "trace-close",
            Some(Icon::Close),
            "",
            Tone::Quiet,
        )
        .on_hover_text("取消设计点并还原视角   Esc")
        .clicked()
        {
            self.clear_trace();
            return;
        }
        let wide = r.width() > 554.;
        let button = if wide { 71. } else { 39. };
        for (key, ic, name) in [
            ("trace-diagnose", Icon::List, "诊断"),
            ("trace-raw", Icon::Camera, "原图"),
            ("trace-fit", Icon::Target, "定位"),
        ] {
            if key == "trace-raw" && beam.raw.is_none() {
                continue;
            }
            x -= button + 4.;
            if command(
                ui,
                rect(x, r.top() + 3., button, 30.),
                key,
                Some(ic),
                if wide { name } else { "" },
                Tone::Secondary,
            )
            .on_hover_text(match key {
                "trace-diagnose" => "在该位置做逐路诊断",
                "trace-raw" => "在原图中标出该点的理论投影",
                _ => "同时定位选中的设备与空间点",
            })
            .clicked()
            {
                match key {
                    "trace-diagnose" => self.analysis.diagnostic = Some(pin.q),
                    "trace-raw" => {
                        if let Some(k) = beam.raw {
                            self.expand_stream(Some(k));
                            self.sim.control().playing = false;
                            self.flow.probe = Some((k, pin.q));
                        }
                    }
                    _ => self.frame_trace(),
                }
            }
        }
        let left = r.left() + 11.;
        let col = beam.tint;
        let mm = pin.q * 1000.;
        let label = format!(
            "{}   {}   ·   {:.2} m",
            beam.id,
            beam.state,
            beam.pos.distance(pin.q)
        );
        let budget = (x - left - 8.).max(1.);
        let g = p.layout_no_wrap(label.clone(), heavy(13.), col);
        let label_width = g.size().x.min(budget);
        fit_text(
            &p,
            rect(left, r.top(), label_width + 1., 36.),
            label,
            heavy(13.),
            col,
        );
        let hint = format!("X {:+.0}   Y {:+.0}   Z {:+.0} mm", mm.x, mm.y, mm.z);
        let small = format!("({:.0}, {:.0}, {:.0}) mm", mm.x, mm.y, mm.z);
        let info = if budget - label_width > 228. {
            &hint
        } else {
            &small
        };
        if budget - label_width - 13.
            >= p.layout_no_wrap(info.clone(), FontId::monospace(12.), SUB)
                .size()
                .x
        {
            fit_text(
                &p,
                rect(
                    left + label_width + 13.,
                    r.top(),
                    budget - label_width - 13.,
                    36.,
                ),
                info,
                FontId::monospace(12.),
                SUB,
            );
        }
        ui.interact(
            rect(left, r.top(), budget, 36.),
            ui.make_persistent_id("trace-status"),
            Sense::hover(),
        )
        .on_hover_text(format!(
            "设计点    {hint}\n连线反映机体坐标系内的几何判断，切换设备可检查同一点。"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_both_endpoints() {
        let size = Vec3::new(2.5, 0.8, 0.5);
        let a = Vec3::new(0.95, -0.46, -0.06);
        for q in [
            Vec3::new(-1.275, -0.625, -0.075),
            a,
            Vec3::Z * 2.,
            -Vec3::Z * 2.,
            Vec3::new(-3., -1.5, -1.),
        ] {
            let c = fit(a, q, size).camera(1.46, 35.);
            for point in [a, q] {
                assert!(
                    c.project(point)
                        .is_some_and(|uv| uv.iter().all(|x| (0.085..0.915).contains(x)))
                )
            }
        }
    }
}
