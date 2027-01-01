//! Print-scale drawings from the actual GLB triangles and installed bodies.
use crate::{
    analysis::Map,
    docx::Picture,
    gpu::*,
    mesh::{self, Mesh},
    model::*,
    verify,
};
use ab_glyph::{Font, FontRef, ScaleFont, point};
use anyhow::Result;
use bevy_math::{Vec2, Vec3, vec2, vec3};
type Ink = [u8; 3];
const PAPER: Ink = [248, 250, 252];
const DARK: Ink = [19, 31, 44];
struct Canvas {
    w: usize,
    h: usize,
    ink: Vec<Ink>,
    depth: Vec<f32>,
}
impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            ink: vec![PAPER; w * h],
            depth: vec![f32::NEG_INFINITY; w * h],
        }
    }
    fn finish(self) -> Result<Picture> {
        Picture::rgb(self.w as u32, self.h as u32, self.ink.as_flattened())
    }
    fn dot(&mut self, x: i32, y: i32, c: Ink, amount: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let out = &mut self.ink[y as usize * self.w + x as usize];
        for i in 0..3 {
            out[i] = (out[i] as f32 + (c[i] as f32 - out[i] as f32) * amount.clamp(0., 1.)) as u8;
        }
    }
    fn disk(&mut self, p: Vec2, r: f32, c: Ink) {
        for y in (p.y - r - 1.) as i32..=(p.y + r + 1.) as i32 {
            for x in (p.x - r - 1.) as i32..=(p.x + r + 1.) as i32 {
                self.dot(x, y, c, 0.5 + r - p.distance(vec2(x as f32, y as f32)));
            }
        }
    }
    fn line(&mut self, a: Vec2, b: Vec2, c: Ink, r: f32, dash: bool) {
        let n = a.distance(b).ceil() as usize;
        for j in 0..=n {
            if !dash || j % 16 < 9 {
                self.disk(a.lerp(b, j as f32 / n.max(1) as f32), r, c);
            }
        }
    }
    fn text(&mut self, at: Vec2, s: &str, px: f32, c: Ink) {
        let font =
            FontRef::try_from_slice(epaint_default_fonts::HACK_REGULAR).expect("bundled font");
        let f = font.as_scaled(px);
        let len: f32 = s.chars().map(|c| f.h_advance(f.glyph_id(c))).sum();
        let mut x = at.x - len * 0.5;
        let base = at.y + (f.ascent() + f.descent()) * 0.5;
        for ch in s.chars() {
            let glyph = f.glyph_id(ch);
            if let Some(g) = font.outline_glyph(glyph.with_scale_and_position(px, point(x, base))) {
                let bb = g.px_bounds();
                g.draw(|a, b, v| {
                    self.dot(bb.min.x as i32 + a as i32, bb.min.y as i32 + b as i32, c, v)
                });
            }
            x += f.h_advance(glyph);
        }
    }
    fn draw(&mut self, m: &Mesh, project: impl Fn(Vec3) -> (Vec2, f32), light: Vec3, front: Vec3) {
        let v: Vec<_> =
            m.v.iter()
                .map(|q| {
                    let (xy, z) = project(Vec3::from(q.p));
                    let n = Vec3::from(q.n).normalize_or_zero();
                    let spec = (front + light).normalize_or_zero().dot(n).max(0.).powi(25) * 0.44;
                    let shade = 0.59 + 0.41 * n.dot(light).max(0.) + 0.12 * n.dot(front).max(0.);
                    (
                        xy,
                        z,
                        (Vec3::from(q.color) * shade + Vec3::splat(spec)) * 255.,
                    )
                })
                .collect();
        let bounds = vec2(self.w as f32, self.h as f32);
        for ids in m.idx.as_chunks::<3>().0 {
            let [(a, z0, c0), (b, z1, c1), (c, z2, c2)] = ids.map(|idx| v[idx as usize]);
            let den = (b - a).perp_dot(c - a);
            if den.abs() < 1e-7 {
                continue;
            }
            let lo = a.min(b).min(c).floor().max(Vec2::ZERO);
            let hi = a.max(b).max(c).ceil().min(bounds);
            let d = -(c - a).perp() / den;
            let e = (b - a).perp() / den;
            for y in lo.y as usize..hi.y as usize {
                for x in lo.x as usize..hi.x as usize {
                    let p = vec2(x as f32 + 0.5, y as f32 + 0.5) - a;
                    let u = d.dot(p);
                    let t = e.dot(p);
                    if u < -1e-5 || t < -1e-5 || t + u > 1.00001 {
                        continue;
                    }
                    let z = z0 + (z1 - z0) * u + (z2 - z0) * t;
                    let idx = y * self.w + x;
                    if z > self.depth[idx] {
                        self.depth[idx] = z;
                        self.ink[idx] = (c0 + (c1 - c0) * u + (c2 - c0) * t)
                            .to_array()
                            .map(|s| s as u8);
                    }
                }
            }
        }
    }
}
pub enum Direction {
    Top,
    Bottom,
    Side,
    FrontQuarter,
    Under,
}
pub fn mount(hull: &Mesh, p: &Plan, d: Direction, lights: bool) -> Result<Picture> {
    let (right, up) = match d {
        Direction::Top => (Vec3::X, Vec3::Y),
        Direction::Bottom => (Vec3::X, -Vec3::Y),
        Direction::Side => (Vec3::X, Vec3::Z),
        Direction::FrontQuarter | Direction::Under => {
            let dir = if matches!(d, Direction::Under) {
                vec3(0.36, -1., -0.70)
            } else {
                vec3(0.63, -1., 0.57)
            }
            .normalize();
            let r = Vec3::Z.cross(dir).normalize();
            (r, dir.cross(r))
        }
    };
    let front = right.cross(up);
    let light = (-right * 0.40 + up * 0.65 + front).normalize();
    let (w, h) = if lights { (1640, 535) } else { (1152, 510) };
    let mut canvas = Canvas::new(w, h);
    let gear = mesh::equipment(p);
    let xy = |q: Vec3| vec2(right.dot(q), -up.dot(q));
    let mut lo = Vec2::splat(f32::INFINITY);
    let mut hi = -lo;
    for v in hull.v.iter().chain(&gear.v) {
        let here = xy(Vec3::from(v.p));
        lo = lo.min(here);
        hi = hi.max(here);
    }
    let bounds = vec2(w as f32, h as f32);
    let scale = ((bounds - vec2(88., if lights { 122. } else { 140. }))
        / (hi - lo).max(Vec2::splat(0.001)))
    .min_element();
    let project = |q: Vec3| {
        (
            (xy(q) - (lo + hi) * 0.5) * scale + bounds * 0.5,
            front.dot(q),
        )
    };
    canvas.draw(hull, project, light, front);
    let anchors: Vec<_> = if lights {
        p.lamps
            .iter()
            .map(|u| (u.id.as_str(), u.pose.pos()))
            .collect()
    } else {
        p.units
            .iter()
            .map(|u| (u.id.as_str(), u.window_center()))
            .collect()
    };
    let mut tags = anchors
        .into_iter()
        .map(|(name, q)| {
            let (at, z) = project(q);
            let idx = (at.y as usize).min(h - 1) * w + (at.x as usize).min(w - 1);
            let behind = canvas.depth[idx] > z + 0.002;
            (name, at, behind)
        })
        .collect::<Vec<_>>();
    canvas.draw(&gear, project, light, front);
    tags.sort_by(|l, r| l.1.y.total_cmp(&r.1.y));
    let middle = tags.partition_point(|v| v.1.y < bounds.y * 0.5);
    let split = middle.clamp(tags.len().saturating_sub(16), 16.min(tags.len()));
    let (top, bottom) = tags.split_at_mut(split);
    for (k, side) in [top, bottom].into_iter().enumerate() {
        if side.is_empty() {
            continue;
        }
        side.sort_by(|l, r| l.1.x.total_cmp(&r.1.x));
        let max_chars = side
            .iter()
            .map(|s| s.0.chars().count())
            .max()
            .unwrap_or(3)
            .clamp(3, 6);
        let px = (if lights { 33_f32 } else { 47_f32 })
            .min((bounds.x - 24.) / (side.len() as f32 * (max_chars as f32 * 0.52 + 0.59)));
        let step = px * (max_chars as f32 * 0.52 + 0.53);
        let mut last = 12. - step * 0.5;
        for (j, &(name, pos, behind)) in side.iter().enumerate() {
            let end = bounds.x - 10. - step * (side.len() as f32 - j as f32 - 0.5);
            let x = pos.x.max(last + step).min(end);
            last = x;
            let sign = if k == 0 { -1_f32 } else { 1. };
            let at = vec2(x, if k == 0 { 29. } else { bounds.y - 29. });
            let to = at - Vec2::Y * sign * px * 0.49;
            let ink = if behind { [61, 81, 95] } else { DARK };
            canvas.line(pos, to, [255; 3], 2.85, behind);
            canvas.line(pos, to, ink, 1.42, behind);
            canvas.disk(pos, 7.2, [255; 3]);
            canvas.disk(pos, 5.6, ink);
            if behind {
                canvas.disk(pos, 3.2, [255; 3]);
            }
            canvas.text(at, &crate::app::short(name, 6), px, [0; 3]);
        }
    }
    canvas.finish()
}
pub fn map(m: &Map, lit: bool) -> Result<Picture> {
    let colors = [
        [223, 79, 66],
        [242, 190, 85],
        [80, 173, 141],
        [64, 132, 193],
        [78, 93, 113],
        [243, 246, 248],
    ];
    let mut image = Vec::with_capacity(m.pixels.len() * 3);
    for &val in &m.pixels {
        let n = val & 7;
        let key = if lit {
            match n {
                0 | 4 | 5 => n as usize,
                _ if val & 8 == 0 => 1,
                _ => 2,
            }
        } else {
            n.min(5) as usize
        };
        image.extend_from_slice(&colors[key]);
    }
    Picture::rgb(m.w as u32, m.h as u32, &image)
}
pub fn frame(g: &Gpu, tex: &Images, slot: usize) -> Result<Picture> {
    let raw = verify::read(&g.d, &g.q, &tex.tex, slot as u32)?;
    let pixels: Vec<_> = raw
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    Picture::rgb(tex.w, tex.h, &pixels)
}
