//! Synchronized orthographic installation views. All annotations, picking,
//! clearance checks and editing use the same vessel-local millimetre coordinates.
use crate::{
    app::*,
    editor::projected,
    mesh::Mesh,
    model::*,
    risk::Region,
    spatial::{Bvh, Housing, Rig},
    theme::*,
};
use bevy_math::Vec3;
use egui::*;
use std::sync::Arc;
const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
const COLORS: [Color32; 3] = [RED, MINT, BLUE];
#[derive(Clone, Copy)]
struct Frame2 {
    axis: usize,
    x: Vec3,
    y: Vec3,
    n: Vec3,
    zoom: f32,
    at: Pos2,
    size: Vec2,
}
impl Frame2 {
    fn new(k: usize, r: Rect, span: Vec3, zoom: f32, pan: Vec2) -> Self {
        let (x, y, n) = match k {
            0 => (Vec3::X, Vec3::Y, Vec3::Z),
            1 => (Vec3::X, Vec3::Z, -Vec3::Y),
            _ => (Vec3::Y, Vec3::Z, Vec3::X),
        };
        let size = vec2(span.dot(x), span.dot(y)).max(Vec2::splat(1.));
        let ratio =
            ((r.size() - vec2(54., 50.)).max(Vec2::splat(5.)) / (size * 1.15)).min_elem() * zoom;
        Self {
            axis: k,
            x,
            y,
            n,
            zoom: ratio,
            at: r.center() + pan + vec2(0., 7.),
            size,
        }
    }
    fn project(self, q: Vec3) -> Pos2 {
        self.at + vec2(q.dot(self.x), -q.dot(self.y)) * self.zoom
    }
    fn vector(self, v: Vec2) -> Vec3 {
        (self.x * v.x - self.y * v.y) / self.zoom
    }
    fn point(self, m: Pos2, offset: f32) -> Vec3 {
        self.vector(m - self.at) + self.n * offset
    }
    fn draw_shape(self, p: &Painter, a: Vec3, b: Vec3, rad: f32, c: Color32) {
        let axis = (b - a).normalize_or_zero();
        let q = self.project(a);
        let z = self.project(b);
        let long = if q.distance(z) < 1e-3 {
            Vec2::X
        } else {
            (z - q).normalized()
        };
        let short = long.rot90();
        let w = (rad * self.zoom).max(1.8);
        let h = axis.dot(self.n).abs() * w;
        let ellipse = |at: Pos2, start: f32, n: usize| {
            (0..=n).map(move |i| {
                let ang = start + i as f32 * std::f32::consts::PI / 14.;
                at + long * (ang.cos() * h) + short * (ang.sin() * w)
            })
        };
        let back = ellipse(q, std::f32::consts::FRAC_PI_2, 14);
        let front = ellipse(z, -std::f32::consts::FRAC_PI_2, 14);
        let poly: Vec<_> = back.chain(front).collect();
        p.add(Shape::convex_polygon(
            poly,
            c.gamma_multiply(0.82),
            Stroke::new(1.2_f32, BAR),
        ));
        if h > 1.2 {
            let side = if axis.dot(self.n) > 0. { z } else { q };
            p.add(Shape::convex_polygon(
                ellipse(side, 0., 27).collect(),
                c,
                Stroke::new(1.0_f32, INK),
            ));
        } else {
            p.line_segment([z - short * w, z + short * w], Stroke::new(2_f32, c));
        }
    }
    fn zone(self, z: &Region) -> Rect {
        let d = Vec3::from(z.size);
        Rect::from_center_size(
            self.project(z.center.into()),
            vec2(d.dot(self.x), d.dot(self.y)) * self.zoom,
        )
    }
    fn grid(self, p: &Painter, r: Rect) {
        let q = [
            0.1, 0.5, 1., 2., 5., 10., 20., 50., 100., 200., 500., 1000., 2000., 5000., 10000.,
            20000., 50000.,
        ]
        .into_iter()
        .find(|d| *d * self.zoom >= 30.)
        .unwrap_or(100000.);
        let s = q * self.zoom;
        for i in 0..2 {
            let a = (r.min[i] - self.at[i]) / s;
            let b = (r.max[i] - self.at[i]) / s;
            for t in (a.ceil() as i32..=b.floor() as i32).take(180) {
                let mut x = r.min;
                let mut y = r.max;
                x[i] = self.at[i] + t as f32 * s;
                y[i] = x[i];
                p.line_segment(
                    [x, y],
                    Stroke::new(1_f32, if t == 0 { rgb(0x425369) } else { rgb(0x202a35) }),
                );
            }
        }
        let pos = r.left_bottom() + vec2(16., -16.);
        p.line_segment([pos, pos + vec2(s, 0.)], Stroke::new(2_f32, SUB));
        txt(
            p,
            pos + vec2(s + 6., 0.),
            Align2::LEFT_CENTER,
            format!("{q} mm"),
            11.5,
            SUB,
        );
    }
    // Z-buffer the actual GLB once per view, independently of device edits.
    fn raster(self, ctx: &Context, hull: &Mesh) -> TextureHandle {
        let dims = (self.size * (720. / self.size.max_elem()))
            .ceil()
            .max(Vec2::splat(1.));
        let [w, h] = [dims.x as usize, dims.y as usize];
        let mut image = ColorImage::filled([w, h], Color32::TRANSPARENT);
        let mut depth = vec![f32::NEG_INFINITY; w * h];
        let v: Vec<_> = hull
            .v
            .iter()
            .map(|u| {
                let x = Vec3::from(u.p) * 1000.;
                let z = x.dot(self.n);
                let m = vec2(x.dot(self.x), -x.dot(self.y)) / self.size + Vec2::splat(0.5);
                (m * dims, z)
            })
            .collect();
        for tri in hull.idx.as_chunks::<3>().0 {
            let [(a, z0), (b, z1), (c, z2)] =
                [v[tri[0] as usize], v[tri[1] as usize], v[tri[2] as usize]];
            let den = (b - a).rot90().dot(c - a);
            if den.abs() < 1e-6 {
                continue;
            }
            let lo = a.min(b).min(c).floor().max(Vec2::ZERO);
            let hi = a.max(b).max(c).ceil().min(dims);
            let d = (c - a).rot90() / (-den);
            let e = (b - a).rot90() / den;
            let slope = ((d * (z1 - z0) + e * (z2 - z0)) * dims / self.size).length();
            let shade = (1. / (1. + slope * slope).sqrt() * 0.50 + 0.50).clamp(0., 1.);
            let value = Color32::from_rgb(
                (shade * 116.) as u8,
                (shade * 143.) as u8,
                (shade * 165.) as u8,
            );
            for y in lo.y as usize..hi.y as usize {
                for x in lo.x as usize..hi.x as usize {
                    let point = vec2(x as f32 + 0.5, y as f32 + 0.5) - a;
                    let u = d.dot(point);
                    let t = e.dot(point);
                    if u < -1e-5 || t < -1e-5 || u + t > 1.00001 {
                        continue;
                    }
                    let z = z0 + (z1 - z0) * u + (z2 - z0) * t;
                    if z > depth[y * w + x] {
                        depth[y * w + x] = z;
                        image.pixels[y * w + x] = value;
                    }
                }
            }
        }
        ctx.load_texture(
            format!("orthographic-{}", self.axis),
            image,
            TextureOptions::LINEAR,
        )
    }
}
fn section(hull: &Mesh, axis: Vec3, d: f32) -> Vec<[Vec3; 2]> {
    hull.idx
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|tri| {
            let mut pair = [Vec3::ZERO; 2];
            let mut n = 0;
            for j in 0..3 {
                let a = Vec3::from(hull.v[tri[j] as usize].p) * 1000.;
                let b = Vec3::from(hull.v[tri[(j + 1) % 3] as usize].p) * 1000.;
                let u = a.dot(axis) - d;
                let v = b.dot(axis) - d;
                if (u > 0.) != (v > 0.) {
                    pair[n] = a.lerp(b, u / (u - v));
                    n += 1;
                }
            }
            (n == 2).then_some(pair)
        })
        .collect()
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Move,
    Rotate,
    Measure,
    Section,
    Block,
}
struct Drag {
    id: Id,
    start: Pos2,
    origin: Plan,
}
struct Slice {
    step: f32,
    lines: Vec<[Vec3; 2]>,
}
pub struct Tools {
    view: usize,
    mode: Mode,
    tab: usize,
    ids: Vec<String>,
    zoom: [f32; 3],
    pan: [Vec2; 3],
    texture: [Option<TextureHandle>; 3],
    slices: [Option<Slice>; 3],
    cuts: [f32; 3],
    anchor: Option<Vec3>,
    finish: Option<Vec3>,
    qty: usize,
    delta: [f32; 3],
    tilt: [f32; 3],
    snap: f32,
    angular: f32,
    drag: Option<Drag>,
    box_start: Option<(usize, Pos2)>,
    depth: f32,
    hull: Arc<Bvh>,
}
#[derive(Clone)]
struct Body {
    key: EditType,
    id: String,
    pose: Pose,
    h: Housing,
    lock: bool,
}
fn bodies(p: &Plan) -> Vec<Body> {
    p.units
        .iter()
        .enumerate()
        .map(|(i, u)| Body {
            key: EditType::Unit(i),
            id: u.id.clone(),
            pose: u.pose.clone(),
            h: Housing::unit(u),
            lock: u.locked,
        })
        .chain(p.lamps.iter().enumerate().map(|(i, l)| Body {
            key: EditType::Light(i),
            id: l.id.clone(),
            pose: l.pose.clone(),
            h: Housing::lamp(l),
            lock: false,
        }))
        .collect()
}
fn transform(plan: &mut Plan, ids: &[String], offset: Vec3, angles: Vec3) {
    let adjust = |p: &mut Pose| {
        for j in 0..3 {
            p.xyz[j] = (p.xyz[j] + offset[j]).clamp(-200000., 200000.);
            if angles[j] != 0. {
                p.angles[j] = (p.angles[j] + angles[j] + 180.).rem_euclid(360.) - 180.;
            }
        }
    };
    for u in &mut plan.units {
        if !u.locked && ids.contains(&u.id) {
            adjust(&mut u.pose);
        }
    }
    for l in &mut plan.lamps {
        if ids.contains(&l.id) {
            adjust(&mut l.pose);
        }
    }
}
// Apply the entire operation or reject it. Locked devices and the main camera
// cannot accidentally be cloned into a new surround channel.
fn copies(
    p: &Plan,
    ids: &[String],
    n: usize,
    delta: Vec3,
    turn: Vec3,
    mirror: bool,
) -> anyhow::Result<(Plan, Vec<String>)> {
    let mut out = p.clone();
    let mut new = vec![];
    for k in 1..=n {
        let mut inserted = vec![];
        for mut u in p
            .units
            .iter()
            .filter(|u| ids.contains(&u.id) && !u.locked && !u.main)
            .cloned()
        {
            anyhow::ensure!(out.units.len() < MAX_CAM, "超出 32 台相机容量，未执行复制");
            u.id = out.uid();
            inserted.push(u.id.clone());
            if mirror {
                u.pose.mirror();
            }
            out.units.push(u);
        }
        for mut l in p.lamps.iter().filter(|l| ids.contains(&l.id)).cloned() {
            anyhow::ensure!(out.lamps.len() < MAX_LAMP, "超出 32 台灯容量，未执行复制");
            l.id = crate::editor::lamp_id(&out);
            inserted.push(l.id.clone());
            if mirror {
                l.pose.mirror();
            }
            out.lamps.push(l);
        }
        anyhow::ensure!(!inserted.is_empty(), "所选设备中没有可复制的环视相机或灯");
        if !mirror {
            transform(&mut out, &inserted, delta * k as f32, turn * k as f32);
        }
        new.extend(inserted);
    }
    Ok((out, new))
}

impl Tools {
    pub fn new(app: &Studio) -> Self {
        let ids = bodies(app.state.plan())
            .into_iter()
            .find(|x| x.key == app.editor)
            .map(|x| x.id)
            .into_iter()
            .collect();
        Self {
            view: 0,
            mode: Mode::Move,
            tab: 0,
            ids,
            zoom: [1.; 3],
            pan: [Vec2::ZERO; 3],
            texture: Default::default(),
            slices: Default::default(),
            cuts: [0.; 3],
            anchor: None,
            finish: None,
            qty: 1,
            delta: [200., 0., 0.],
            tilt: [0.; 3],
            snap: 5.,
            angular: 1.,
            drag: None,
            box_start: None,
            depth: 160.,
            hull: Arc::new(Bvh::new(&app.hull)),
        }
    }
    fn choose(&mut self, app: &mut Studio, b: &Body, add: bool) {
        if !add {
            self.ids.clear();
        }
        if self.ids.contains(&b.id) {
            self.ids.retain(|x| *x != b.id)
        } else {
            self.ids.push(b.id.clone());
        }
        app.editor = bodies(app.state.plan())
            .into_iter()
            .find(|q| Some(&q.id) == self.ids.last())
            .map_or(EditType::Robot, |q| q.key);
        app.dirty = true;
    }
    fn movement(&mut self, app: &mut Studio, r: &Response, map: impl Fn(Vec2) -> (Vec3, Vec3)) {
        if !r.dragged() || app.state.project().selection().is_some() {
            return;
        }
        let Some(q) = r.interact_pointer_pos() else {
            return;
        };
        if self.drag.as_ref().is_none_or(|a| a.id != r.id) {
            let a = r.ctx.input(|i| i.pointer.press_origin()).unwrap_or(q);
            self.drag = Some(Drag {
                id: r.id,
                start: a,
                origin: app.state.plan().clone(),
            });
        }
        let drag = self.drag.as_ref().unwrap();
        let (offset, rotation) = map(q - drag.start);
        let snap = |v: Vec3, s: f32| if s > 0. { (v / s).round() * s } else { v };
        let mut next = drag.origin.clone();
        transform(
            &mut next,
            &self.ids,
            snap(offset, self.snap),
            snap(rotation, self.angular),
        );
        *app.state.plan_mut() = next;
    }
    fn measure(&mut self, q: Vec3) {
        if self.anchor.is_some() && self.finish.is_none() {
            self.finish = Some(q);
        } else {
            self.anchor = Some(q);
            self.finish = None;
        }
    }
    fn ruler(&self, p: &Painter, project: impl Fn(Vec3) -> Option<Pos2>) {
        if self.mode != Mode::Measure {
            return;
        }
        let Some(a) = self.anchor else {
            return;
        };
        let Some(start) = project(a) else {
            return;
        };
        p.circle_filled(start, 4., MINT);
        let Some(b) = self.finish else {
            return;
        };
        let Some(end) = project(b) else {
            return;
        };
        p.circle_filled(end, 4., MINT);
        p.line_segment([start, end], Stroke::new(1.8_f32, MINT));
        let mid = start.lerp(end, 0.5) - vec2(0., 12.);
        p.rect_filled(Rect::from_center_size(mid, vec2(108., 21.)), 4, BG);
        txt(
            p,
            mid,
            Align2::CENTER_CENTER,
            format!("{:.2} mm", a.distance(b)),
            12.5,
            MINT,
        );
    }
    fn orthographic(&mut self, app: &mut Studio, ui: &mut Ui, r: Rect, k: usize) {
        let p = ui.painter().with_clip_rect(r.shrink(1.));
        let span = app.state.project().robot.scale() * 1000.;
        let f = Frame2::new(k, r, span, self.zoom[k], self.pan[k]);
        let response = ui.interact(r, ui.id().with(("ortho", k)), Sense::click_and_drag());
        crate::shots::track(("ortho", k), r);
        f.grid(&p, r);
        let hull = &app.hull;
        let texture = self.texture[k].get_or_insert_with(|| f.raster(ui.ctx(), hull));
        let bounds = Rect::from_center_size(f.at, f.size * f.zoom);
        let cut = self.mode == Mode::Section;
        p.image(
            texture.id(),
            bounds,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::from_white_alpha(if cut { 42 } else { 182 }),
        );
        let d = self.cuts[2 - k];
        if cut {
            let normal = f.n.abs();
            if self.slices[k].as_ref().is_none_or(|s| s.step != d) {
                self.slices[k] = Some(Slice {
                    step: d,
                    lines: section(hull, normal, d),
                });
            }
            for [a, b] in &self.slices[k].as_ref().unwrap().lines {
                p.line_segment([f.project(*a), f.project(*b)], Stroke::new(1.5_f32, AMBER));
            }
            txt(
                &p,
                r.right_bottom() - vec2(14., 16.),
                Align2::RIGHT_CENTER,
                format!("{} = {:.1} mm", ["Z", "Y", "X"][k], d),
                12.,
                AMBER,
            );
        }
        let rules = &app.state.plan().scenario.rules;
        for (i, z) in rules.forbidden.iter().enumerate() {
            let b = f.zone(z);
            p.rect_filled(b, 0, Color32::from_rgba_unmultiplied(227, 68, 73, 36));
            p.rect_stroke(b, 0, Stroke::new(1.5_f32, RED), StrokeKind::Inside);
            txt(
                &p,
                b.center(),
                Align2::CENTER_CENTER,
                format!("禁 {}", i + 1),
                11.,
                RED,
            );
        }
        if let Some(z) = &rules.zone {
            p.rect_stroke(f.zone(z), 0, Stroke::new(1.5_f32, MINT), StrokeKind::Inside);
        }
        let preview = app.state.project().selection().is_some();
        let devices = bodies(app.state.plan());
        let mut primary = None;
        let mut tip = None;
        for b in &devices {
            let selected = self.ids.contains(&b.id);
            let color = if selected {
                MINT
            } else if matches!(b.key, EditType::Unit(_)) {
                BLUE
            } else {
                AMBER
            };
            let cross =
                ((b.h.a * 1000.).dot(f.n.abs()) - d) * ((b.h.end() * 1000.).dot(f.n.abs()) - d);
            let fade = cut
                && cross > 0.
                && ((b.h.a * 1000.).dot(f.n.abs()) - d)
                    .abs()
                    .min(((b.h.end() * 1000.).dot(f.n.abs()) - d).abs())
                    > b.h.radius * 1000.;
            let color = if fade {
                color.gamma_multiply(0.30)
            } else {
                color
            };
            let a = b.h.a * 1000.;
            let q = b.h.end() * 1000.;
            if let Some(t) = app.state.plan().scenario.rules.lead(b.h) {
                let ends = [f.project(a), f.project(t.end() * 1000.)];
                p.line_segment(ends, Stroke::new((t.radius * 2000. * f.zoom).max(1.), DIM));
            }
            f.draw_shape(&p, a, q, b.h.radius * 1000., color);
            let handle = f.project(Vec3::from(b.pose.xyz));
            if !r.shrink(4.).contains(handle) {
                continue;
            }
            let target = Rect::from_center_size(handle, vec2(16., 16.));
            let active = Some(&b.id) == self.ids.last();
            p.circle_filled(handle, if active { 5. } else { 3. }, BG);
            p.circle_stroke(
                handle,
                if active { 6. } else { 4. },
                Stroke::new(1.5_f32, color),
            );
            if selected {
                let end = f.project(q + b.h.dir * 100.);
                p.arrow(
                    f.project(q),
                    end - f.project(q),
                    Stroke::new(1.4_f32, color),
                );
                txt(
                    &p,
                    handle - vec2(0., 15.),
                    Align2::CENTER_CENTER,
                    &b.id,
                    12.5,
                    color,
                );
            }
            if active && !b.lock {
                primary = Some(handle);
            }
            if self.mode == Mode::Block {
                continue;
            }
            let id = ("adjust", k, &b.id);
            let hit = ui
                .interact(
                    target.intersect(r),
                    ui.id().with(id),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(if b.lock || preview {
                    CursorIcon::PointingHand
                } else {
                    CursorIcon::Grab
                });
            crate::shots::track(id, target);
            if hit.hovered() {
                tip = Some(format!(
                    "{}    X {:.1}   Y {:.1}   Z {:.1}",
                    b.id, b.pose.xyz[0], b.pose.xyz[1], b.pose.xyz[2]
                ));
            }
            if hit.clicked() {
                if self.mode == Mode::Measure {
                    self.measure(b.pose.xyz.into());
                } else {
                    self.choose(
                        app,
                        b,
                        ui.input(|i| i.modifiers.shift || i.modifiers.command),
                    );
                }
            }
            if !b.lock && self.mode == Mode::Move && hit.dragged() {
                if !selected {
                    self.choose(app, b, false);
                }
                self.movement(app, &hit, |v| (f.vector(v), Vec3::ZERO));
            }
        }
        if !preview
            && let Some(o) = primary
            && self.mode == Mode::Rotate
        {
            let unit = [Vec3::X, Vec3::Y, Vec3::Z][k];
            let target = o + vec2(39., 0.);
            crate::shots::track(("angle", k), Rect::from_center_size(target, vec2(20., 20.)));
            p.circle_stroke(o, 39., Stroke::new(1.4_f32, AMBER));
            p.circle_filled(target, 6., AMBER);
            let hit = ui
                .interact(
                    Rect::from_center_size(target, vec2(20., 20.)).intersect(r),
                    ui.id().with(("angle", k)),
                    Sense::drag(),
                )
                .on_hover_cursor(CursorIcon::Grab);
            self.movement(app, &hit, |v| {
                let p = v + vec2(39., 0.);
                let angle = (-p.y).atan2(p.x).to_degrees();
                (Vec3::ZERO, unit * angle * if k == 1 { -1. } else { 1. })
            });
        }
        if response.hovered() {
            let wheel = ui.input(|i| i.smooth_scroll_delta.y);
            if wheel.abs() > 0.01 {
                let z = (self.zoom[k] * (wheel * 0.003).exp()).clamp(0.1, 20.);
                if let Some(m) = response.hover_pos() {
                    self.pan[k] += (m - f.at) * (1. - z / self.zoom[k]);
                }
                self.zoom[k] = z;
                ui.ctx().request_repaint();
            }
        }
        if response.double_clicked() && self.mode != Mode::Measure {
            self.pan[k] = Vec2::ZERO;
            self.zoom[k] = 1.;
        }
        if self.mode == Mode::Block && !preview && !response.dragged_by(PointerButton::Secondary) {
            if response.drag_started()
                && let Some(m) = ui.input(|i| i.pointer.press_origin())
            {
                self.box_start = Some((k, m));
            }
            if let Some((key, a)) = self.box_start
                && key == k
                && let Some(b) = response
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|i| i.pointer.latest_pos()))
            {
                let box2 = Rect::from_two_pos(a, b).intersect(r);
                p.rect_stroke(box2, 0, Stroke::new(2_f32, RED), StrokeKind::Inside);
                if response.drag_stopped() {
                    self.box_start = None;
                    if box2.width() > 4.
                        && box2.height() > 4.
                        && app.state.plan().scenario.rules.forbidden.len() < 32
                    {
                        let center = f
                            .point(box2.center(), self.cuts[2 - k] * f.n.element_sum())
                            .round()
                            .clamp(Vec3::splat(-200000.), Vec3::splat(200000.));
                        let size = (f.vector(box2.size()).abs() + f.n.abs() * self.depth)
                            .round()
                            .clamp(Vec3::ONE, Vec3::splat(100000.));
                        app.state.plan_mut().scenario.rules.forbidden.push(Region {
                            center: center.to_array(),
                            size: size.to_array(),
                        });
                    }
                }
            }
        } else if response.dragged() {
            self.pan[k] += response.drag_delta();
        }
        if self.mode == Mode::Measure
            && response.clicked()
            && let Some(m) = response.interact_pointer_pos()
        {
            let origin = f.point(m, span.length() + 500.) * 0.001;
            if let Some((q, _)) = self.hull.pick(origin, -f.n) {
                self.measure(q * 1000.);
            } else {
                app.note("请点击壳面或设备的圆形基准点");
            }
        }
        self.ruler(&p, |q| Some(f.project(q)));
        if let Some(line) = tip {
            txt(
                &p,
                r.center_bottom() - vec2(0., 16.),
                Align2::CENTER_CENTER,
                line,
                11.5,
                TEXT,
            );
        }
    }

    fn perspective(&mut self, app: &mut Studio, ui: &mut Ui, r: Rect) {
        let p = ui.painter().with_clip_rect(r.shrink(1.));
        pic(&p, r, app.gpu.cad.ids[0]);
        let (response, moved) = crate::monitor::orbit(ui, r, &mut app.view.editor, "tools-orbit");
        app.dirty |= moved;
        let eye = app.gpu.last_editor;
        let loc = |q: Vec3| projected(eye, r, q * 0.001);
        let plan = app.state.plan();
        for &z in &plan.scenario.rules.forbidden {
            crate::risk_ui::box_lines(&p, r, eye, z, RED);
        }
        if let Some(z) = plan.scenario.rules.zone {
            crate::risk_ui::box_lines(&p, r, eye, z, MINT);
        }
        let all = bodies(plan);
        let mut active = None;
        for b in &all {
            let center = Vec3::from(b.pose.xyz);
            let Some(o) = loc(center).filter(|q| r.contains(*q)) else {
                continue;
            };
            let selected = self.ids.contains(&b.id);
            let color = if selected {
                MINT
            } else if matches!(b.key, EditType::Light(_)) {
                AMBER
            } else {
                BLUE
            };
            p.circle_filled(o, 5., BG);
            p.circle_stroke(o, 4., Stroke::new(1.75_f32, color));
            if selected {
                txt(
                    &p,
                    o - vec2(0., 16.),
                    Align2::CENTER_CENTER,
                    &b.id,
                    12.,
                    color,
                );
            }
            if Some(&b.id) == self.ids.last() && !b.lock {
                active = Some((o, center));
            }
            let hit = ui
                .interact(
                    Rect::from_center_size(o, vec2(14., 14.)).intersect(r),
                    ui.id().with(("3d-handle", &b.id)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if hit.clicked() {
                if self.mode == Mode::Measure {
                    self.measure(center);
                } else {
                    self.choose(
                        app,
                        b,
                        ui.input(|i| i.modifiers.shift || i.modifiers.command),
                    );
                }
            }
        }
        if let Some((o, center)) = active
            && app.state.project().selection().is_none()
            && matches!(self.mode, Mode::Move | Mode::Rotate)
        {
            let rotate = self.mode == Mode::Rotate;
            for i in 0..3 {
                let (axis, side, up) = if rotate {
                    let device = all.iter().find(|b| Some(&b.id) == self.ids.last()).unwrap();
                    let rotation = device.pose.rotation();
                    let axis = match i {
                        0 => rotation * Vec3::X,
                        1 => {
                            bevy_math::Quat::from_rotation_z(device.pose.angles[0].to_radians())
                                * Vec3::Y
                        }
                        _ => Vec3::Z,
                    };
                    let side = axis.any_orthonormal_vector();
                    (axis, side, axis.cross(side))
                } else {
                    (AXES[i], AXES[(i + 1) % 3], AXES[(i + 2) % 3])
                };
                let color = COLORS[i];
                let Some(q) = loc(center + axis * 10.) else {
                    continue;
                };
                let scaled = (q - o) / 10.;
                if !rotate && scaled.length() < 1e-5 {
                    continue;
                }
                let dir = scaled.normalized();
                let length = if rotate {
                    (eye.pos - center * 0.001).length() * 1000. * eye.tan[1] * 0.28
                } else {
                    0.
                };
                let mut knob = o + dir * 64.;
                let mut tangent = dir;
                if rotate {
                    let mut last = None;
                    let mut best = 0.;
                    for j in 0..=80 {
                        let t = j as f32 * std::f32::consts::TAU / 80.;
                        let v = loc(center + (t.cos() * side + t.sin() * up) * length);
                        if let (Some(a), Some(b)) = (last, v) {
                            p.line_segment([a, b], Stroke::new(1.4_f32, color));
                            let rate = (b - a).length() * b.distance(o);
                            if rate > best && r.shrink(15.).contains(b) {
                                knob = b;
                                best = rate;
                                tangent = (b - a).normalized();
                            }
                        }
                        last = v;
                    }
                    if best == 0. {
                        continue;
                    }
                } else {
                    p.arrow(o, dir * 60., Stroke::new(2_f32, color));
                }
                p.circle_filled(knob, 9., color);
                txt(
                    &p,
                    knob,
                    Align2::CENTER_CENTER,
                    ["X", "Y", "Z"][i],
                    11.5,
                    INK,
                );
                let target = Rect::from_center_size(knob, vec2(19., 19.)).intersect(r);
                let id = ("tool-axis", i);
                crate::shots::track(id, target);
                let hit = ui
                    .interact(target, ui.id().with(id), Sense::drag())
                    .on_hover_cursor(CursorIcon::Grab);
                self.movement(app, &hit, |v| {
                    if rotate {
                        let amount = v.dot(tangent) * 1.2;
                        (Vec3::ZERO, AXES[2 - i] * amount)
                    } else {
                        (axis * (v.dot(dir) / scaled.length()), Vec3::ZERO)
                    }
                });
            }
        }
        if self.mode == Mode::Measure
            && response.clicked()
            && let Some(m) = response.interact_pointer_pos()
        {
            let ndc = (m - r.min) / r.size() * 2. - Vec2::splat(1.);
            let ray = (eye.forward + eye.right * ndc.x * eye.tan[0] - eye.up * ndc.y * eye.tan[1])
                .normalize();
            if let Some((pt, _)) = self.hull.pick(eye.pos, ray) {
                self.measure(pt * 1000.);
            }
        }
        self.ruler(&p, loc);
        crate::editor::axes(&p, r.left_bottom() + vec2(38., -38.), eye);
    }
    fn devices(&mut self, app: &mut Studio, ui: &mut Ui) {
        let bs = bodies(app.state.plan());
        self.ids.retain(|id| bs.iter().any(|b| b.id == *id));
        ui.horizontal_wrapped(|ui| {
            tag(ui, format!("已选 {} 项", self.ids.len()), BLUE);
            for (j, t) in ["环视", "灯组", "清空"].into_iter().enumerate() {
                if ui.small_button(t).clicked() {
                    self.ids = bs
                        .iter()
                        .filter(|b| match b.key {
                            EditType::Unit(i) => {
                                j == 0 && !b.lock && !app.state.plan().units[i].main
                            }
                            EditType::Light(_) => j == 1,
                            _ => false,
                        })
                        .map(|b| b.id.clone())
                        .collect();
                    app.editor = bs
                        .iter()
                        .find(|b| Some(&b.id) == self.ids.last())
                        .map_or(EditType::Robot, |b| b.key.clone());
                    app.dirty = true;
                }
            }
        });
        ScrollArea::vertical()
            .id_salt("device-pills")
            .max_height(119.)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5., 5.);
                    for b in &bs {
                        let selected = self.ids.contains(&b.id);
                        let r = chip(ui, &b.id, selected);
                        crate::shots::track(("tool-device", &b.id), r.interact_rect);
                        if r.on_hover_text(if b.lock {
                            "已锁定"
                        } else {
                            "按住 Ctrl 或 Shift 多选"
                        })
                        .clicked()
                        {
                            self.choose(
                                app,
                                b,
                                ui.input(|i| i.modifiers.shift || i.modifiers.command),
                            );
                        }
                    }
                });
            });
    }
    fn inspector(&mut self, app: &mut Studio, ui: &mut Ui) {
        let preview = app.state.project().selection().is_some();
        let w = ui.available_width();
        if preview {
            let action = pad_row(ui, 34.);
            if command(
                ui,
                action,
                "tools-copy",
                Some(Icon::Copy),
                "另存候选并编辑",
                Tone::Primary,
            )
            .clicked()
            {
                app.accept_preview(true);
            }
            sub(ui, "候选只读，另存后可移动或复制设备。");
        }
        match self.mode {
            Mode::Measure => {
                title(ui, "三维量距");
                sub(
                    ui,
                    "在任一视图单击机壳表面或设备的基准点，再选第二个点。后续点击重新取点。",
                );
                for (name, value) in [("A", self.anchor), ("B", self.finish)] {
                    if let Some(v) = value {
                        ui.label(format!(
                            "{name}    {:.1}    {:.1}    {:.1} mm",
                            v.x, v.y, v.z
                        ));
                    }
                }
                if let (Some(a), Some(b)) = (self.anchor, self.finish) {
                    let d = b - a;
                    ui.label(
                        RichText::new(format!("{:.2} mm", d.length()))
                            .size(22.)
                            .color(MINT),
                    );
                    sub(
                        ui,
                        format!("ΔX {:.1}    ΔY {:.1}    ΔZ {:.1}", d.x, d.y, d.z),
                    );
                }
                if ui.button("清除量距").clicked() {
                    self.anchor = None;
                    self.finish = None;
                }
                line(ui);
            }
            Mode::Section => {
                title(ui, "壳面剖切");
                sub(ui, "金色线段为壳面交线，淡色设备未穿过此剖面。");
                for (i, x) in ["正视  X", "侧视  Y", "俯视  Z"].into_iter().enumerate() {
                    let lim = app.state.project().robot.mm[i] * 0.5;
                    ui.label(format!("{x} / mm"));
                    ui.add(Slider::new(&mut self.cuts[i], -lim..=lim).fixed_decimals(1));
                }
                if ui.button("过原点").clicked() {
                    self.cuts = [0.; 3];
                }
                line(ui);
            }
            Mode::Block => {
                title(ui, "绘制禁装区");
                sub(
                    ui,
                    "在正投影视图中拖出矩形。中心深度取该视图的剖切值。可在下方按毫米调整。",
                );
                ui.add_enabled_ui(!preview, |ui| {
                    ui.add(
                        DragValue::new(&mut self.depth)
                            .prefix("厚度  ")
                            .suffix(" mm")
                            .range(1.0..=100000.),
                    );
                    if !preview {
                        crate::risk_ui::exclusions(ui, &mut app.state.plan_mut().scenario.rules);
                    } else {
                        let mut r = app.state.plan().scenario.rules.clone();
                        crate::risk_ui::exclusions(ui, &mut r);
                    }
                });
                return;
            }
            _ => {}
        }
        self.devices(app, ui);
        line(ui);
        let tab = pad_row(ui, 32.);
        if let Some(j) = segment(
            ui,
            tab,
            "tool-tab",
            &["位姿", "批量处理", "装配检查"],
            self.tab,
        ) {
            self.tab = j;
        }
        ui.add_space(6.);
        if self.tab == 2 {
            let plan = app.state.plan();
            let rig = Rig::new(self.hull.clone(), plan, true, 1.);
            let gap = plan.scenario.mounts.clearance_mm;
            let mut issues = rig.check_gaps(gap);
            issues.extend(plan.scenario.rules.mechanical(&rig.bodies, gap));
            for u in plan
                .units
                .iter()
                .filter(|c| !c.main && !c.locked && c.enabled)
            {
                let q = Mounts::contact_mm(u, u.anchor.unwrap_or(plan.scenario.fit)) * 0.001;
                if !self.hull.within(q, 0.006) {
                    issues.push(format!("{} 安装接触点偏离壳面", u.id));
                }
            }
            tag(
                ui,
                format!("{} 项提示  ·  净距 {:.1} mm", issues.len(), gap),
                if issues.is_empty() { MINT } else { AMBER },
            );
            for reason in &issues {
                ui.label(RichText::new(reason).color(AMBER));
            }
            sub(ui, "按设备轴线胶囊包络检查，未计支架和接插件实际外形。");
            return;
        }
        let bs = bodies(app.state.plan());
        let active = bs.iter().find(|b| Some(&b.id) == self.ids.last());
        if self.tab == 0 {
            let Some(b) = active else {
                sub(ui, "选择一个机位或灯位。");
                return;
            };
            let locked = b.lock || preview;
            tag(
                ui,
                format!(
                    "{}   {}",
                    b.id,
                    if b.lock {
                        "位姿已锁定"
                    } else if matches!(b.key, EditType::Light(_)) {
                        "出光面中心"
                    } else {
                        "相机后端中心"
                    }
                ),
                if locked { SUB } else { MINT },
            );
            let mut edit = b.pose.clone();
            ui.add_enabled_ui(!locked, |ui| {
                crate::risk_ui::xyz(ui, "位置 / mm", &mut edit.xyz, false);
                angles(ui, &mut edit.angles);
            });
            if edit != b.pose && !locked {
                transform(
                    app.state.plan_mut(),
                    &self.ids,
                    Vec3::from(edit.xyz) - Vec3::from(b.pose.xyz),
                    Vec3::from(edit.angles) - Vec3::from(b.pose.angles),
                );
            }
            ui.add_space(5.);
            sub(ui, "拖动步长  ·  设为 0 关闭吸附");
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    DragValue::new(&mut self.snap)
                        .suffix(" mm")
                        .speed(0.1)
                        .range(0.0..=500.),
                );
                ui.add(
                    DragValue::new(&mut self.angular)
                        .suffix("°")
                        .speed(0.1)
                        .range(0.0..=90.),
                );
            });
            if self.ids.len() > 1 {
                sub(ui, "同一增量应用于所有未锁定项，旋转围绕各自基准点。");
            }
        } else {
            ui.add_enabled_ui(!preview, |ui| {
                crate::risk_ui::xyz(ui, "每次偏移 / mm", &mut self.delta, false);
                angles(ui, &mut self.tilt);
                ui.add(
                    DragValue::new(&mut self.qty)
                        .prefix("新增组数  ")
                        .range(1..=31),
                );
                for (i, t) in ["应用一次增量", "复制为线性阵列", "沿左右舷镜像复制"]
                    .iter()
                    .enumerate()
                {
                    let hit = ui.add_sized([w, 30.], Button::new(*t));
                    crate::shots::track(("batch", i), hit.interact_rect);
                    if hit.clicked() && !preview {
                        if i == 0 {
                            transform(
                                app.state.plan_mut(),
                                &self.ids,
                                self.delta.into(),
                                self.tilt.into(),
                            );
                        } else {
                            match copies(
                                app.state.plan(),
                                &self.ids,
                                if i == 2 { 1 } else { self.qty },
                                self.delta.into(),
                                self.tilt.into(),
                                i == 2,
                            ) {
                                Ok((plan, new)) => {
                                    self.ids = new;
                                    *app.state.plan_mut() = plan;
                                    app.editor = bodies(app.state.plan())
                                        .into_iter()
                                        .find(|b| Some(&b.id) == self.ids.last())
                                        .map_or(EditType::Robot, |b| b.key);
                                    self.tab = 2;
                                }
                                Err(e) => app.warn(e.to_string()),
                            }
                        }
                    }
                }
            });
            sub(
                ui,
                "增量跳过锁定位姿。阵列与镜像保留原设备，跳过锁定项和主相机。",
            );
        }
    }

    pub fn panels(stage: Rect, view: usize) -> ([Rect; 4], Rect, Rect) {
        let bar = rect(stage.left(), stage.top(), stage.width(), 46.);
        let side = rect(
            stage.right() - (stage.width() * 0.234).clamp(285., 366.),
            bar.bottom() + 10.,
            (stage.width() * 0.234).clamp(285., 366.),
            stage.height() - 56.,
        );
        let all = Rect::from_min_max(
            pos2(stage.left(), side.top()),
            pos2(side.left() - 10., stage.bottom()),
        );
        let cells = std::array::from_fn(|i| {
            let size = (all.size() - Vec2::splat(9.)) * 0.5;
            let v = vec2((i % 2) as f32, (i / 2) as f32);
            if view == i + 1 {
                all
            } else {
                Rect::from_min_size(all.min + v * (size + Vec2::splat(9.)), size)
            }
        });
        (cells, side, bar)
    }
    pub fn aspect(&self, stage: Rect) -> f32 {
        Self::panels(stage, self.view).0[0]
            .aspect_ratio()
            .clamp(0.2, 8.)
    }
    pub fn show(&mut self, app: &mut Studio, ui: &mut Ui, stage: Rect) -> bool {
        if ui.input(|i| !i.pointer.primary_down()) {
            self.drag = None;
        }
        let (cells, side, bar) = Self::panels(stage, self.view);
        plate(ui.painter(), bar, BAR);
        let y = bar.top() + 7.;
        let tools = rect(
            bar.left() + 10.,
            y,
            ((bar.width() - 600.) * 0.8).clamp(320., 455.),
            32.,
        );
        let modes = [
            Mode::Move,
            Mode::Rotate,
            Mode::Measure,
            Mode::Section,
            Mode::Block,
        ];
        let m = modes.iter().position(|m| *m == self.mode).unwrap_or(0);
        if let Some(i) = segment(
            ui,
            tools,
            "precision-mode",
            &["平移", "旋转", "量距", "剖切", "禁装区"],
            m,
        ) {
            self.mode = modes[i];
            self.box_start = None;
            if i >= 3 && self.view == 1 {
                self.view = 0;
            }
        }
        let layouts = rect(
            tools.right() + 10.,
            y,
            ((bar.width() - tools.width() - 282.) * 0.92).clamp(208., 322.),
            32.,
        );
        if let Some(i) = segment(
            ui,
            layouts,
            "precision-layout",
            &["四视图", "三维", "俯视", "侧视", "正视"],
            self.view,
        ) {
            self.view = i;
            app.dirty = true;
        }
        if command(
            ui,
            rect(bar.right() - 257., y, 32., 32.),
            "tool-home",
            Some(Icon::Reset),
            "",
            Tone::Quiet,
        )
        .on_hover_text("还原全部视图")
        .clicked()
        {
            self.zoom = [1.; 3];
            self.pan = [Vec2::ZERO; 3];
            app.view.editor = crate::sim::Orbit::new(
                -56.,
                26.,
                app.state.project().robot.scale().max_element() * 1.57,
            );
            app.dirty = true;
        }
        if command(
            ui,
            rect(bar.right() - 217., y, 98., 32.),
            "tool-lights",
            Some(Icon::Light),
            "补光设计",
            Tone::Secondary,
        )
        .clicked()
        {
            app.open_lighting();
        }
        if command(
            ui,
            rect(bar.right() - 110., y, 100., 32.),
            "tool-back",
            Some(Icon::Back),
            "返回布局",
            Tone::Primary,
        )
        .clicked()
        {
            app.dirty = true;
            return false;
        }
        for (i, cell) in cells.into_iter().enumerate() {
            if self.view > 0 && self.view != i + 1 {
                continue;
            }
            plate(ui.painter(), cell, BAR);
            if i == 0 {
                self.perspective(app, ui, cell);
            } else {
                self.orthographic(app, ui, cell, i - 1);
            }
            let label = ["三维  ·  透视", "俯视  ·  XY", "侧视  ·  XZ", "正视  ·  YZ"][i];
            let mark = rect(cell.left() + 8., cell.top() + 8., 94., 24.);
            ui.painter()
                .rect_filled(mark, 4, Color32::from_black_alpha(146));
            txt(
                ui.painter(),
                mark.center(),
                Align2::CENTER_CENTER,
                label,
                12.5,
                TEXT,
            );
            if command(
                ui,
                rect(cell.right() - 36., cell.top() + 5., 30., 27.),
                ("axis-expand", i),
                Some(if self.view == 0 {
                    Icon::Expand
                } else {
                    Icon::Grid
                }),
                "",
                Tone::Quiet,
            )
            .on_hover_text("切换单视图与四视图")
            .clicked()
            {
                self.view = if self.view == 0 { i + 1 } else { 0 };
                app.dirty = true;
            }
        }
        plate(ui.painter(), side, PANEL);
        let panel = side.shrink(14.);
        let mut body = child(ui, panel, "tools-side");
        ScrollArea::vertical().auto_shrink([false,false]).id_salt(("inspector",m)).show(&mut body,|ui|{
            title(ui,"精密布置");
            sub(ui,match self.mode{
                Mode::Move=>"拖动彩色轴或正视图中的设备圆点。Ctrl 多选，滚轮缩放，拖动空白处平移正投影。",
                Mode::Rotate=>"拖动环上的圆点调整偏航、俯仰或滚转，也可输入角度。多选时各自转动。",
                Mode::Measure=>"距离取三维直线长度，坐标原点位于机体中心。",
                Mode::Section=>"三个剖面可分别移动，位置单位为毫米。",
                Mode::Block=>"与智能搜索和装配检查使用相同的禁装区。",
            });
            ui.add_space(6.);
            self.inspector(app,ui);
        });
        true
    }
}
fn angles(ui: &mut Ui, a: &mut [f32; 3]) {
    sub(ui, "左偏航    /    下俯    /    滚转");
    ui.columns(3, |columns| {
        for (c, angle) in columns.iter_mut().zip(a) {
            c.add_sized(
                [c.available_width(), 28.],
                DragValue::new(angle)
                    .speed(0.25)
                    .suffix("°")
                    .range(-360.0..=360.),
            );
        }
    });
}
impl Studio {
    pub(crate) fn precision_test(&mut self, mode: usize) {
        if let Some(t) = &mut self.precision {
            t.mode = if mode == 1 { Mode::Section } else { Mode::Move };
            t.tab = if mode == 2 { 1 } else { 0 };
        }
    }
    pub fn precision_start(&mut self) {
        self.precision = Some(Tools::new(self));
        self.sim.control().playing = false;
        self.snap = None;
        self.dirty = true;
        if self.state.project().selection().is_none() {
            self.flow.editing = true;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orthographic_inverse_and_glb_sections() {
        let size = Robot::default().scale() * 1000.;
        let model = crate::mesh::read_hull(crate::model::STD_MODEL, None).unwrap();
        for i in 0..3 {
            let f = Frame2::new(i, rect(5., 20., 620., 320.), size, 1.7, vec2(34., -66.));
            let x = Vec3::new(271., -125., 155.);
            let pos = f.project(x);
            assert!(f.point(pos, x.dot(f.n)).distance(x) < 0.001);
            let lines = section(&model, f.n, 50.);
            assert!(
                lines.len() > 6
                    && lines
                        .iter()
                        .flatten()
                        .all(|p| (p.dot(f.n) - 50.).abs() < 0.01)
            );
        }
    }
    #[test]
    fn group_move_mirror_and_limits() {
        let p = Plan::preset(false);
        let ids = [
            p.units[0].id.clone(),
            p.lamps[0].id.clone(),
            String::from("M01"),
        ];
        let (q, list) = copies(&p, &ids, 1, Vec3::ZERO, Vec3::ZERO, true).unwrap();
        assert_eq!(list.len(), 2);
        let (mut q, list) = copies(&q, &list, 2, Vec3::new(200., 0., 0.), Vec3::Z, false).unwrap();
        assert_eq!(list.len(), 4);
        assert_eq!(q.count(), p.count() + 3);
        let before = q.units.last().unwrap().pose.clone();
        transform(&mut q, &list, Vec3::X * 10., Vec3::ZERO);
        assert_eq!(q.units.last().unwrap().pose.xyz[0], before.xyz[0] + 10.);
        assert!(copies(&q, &ids, 31, Vec3::ZERO, Vec3::ZERO, false).is_err());
    }
}
