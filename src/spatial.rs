//! Acceleration structure for model-space visibility, independent of rendering.
use crate::{mesh::Mesh, model::*};
use bevy_math::{Vec3, vec3};
use std::sync::Arc;

#[derive(Clone, Copy)]
struct Tri {
    a: Vec3,
    b: Vec3,
    c: Vec3,
}
impl Tri {
    fn hit(self, o: Vec3, d: Vec3) -> (f32, i32) {
        let ab = self.b - self.a;
        let ac = self.c - self.a;
        let p = d.cross(ac);
        let det = ab.dot(p);
        if det.abs() < 1e-12 {
            return (f32::MAX, 0);
        }
        let v = o - self.a;
        let u = v.dot(p) / det;
        if !(0.0..=1.0).contains(&u) {
            return (f32::MAX, 0);
        }
        let q = v.cross(ab);
        let t = d.dot(q) / det;
        if t < 0. || t + u > 1. {
            return (f32::MAX, 0);
        }
        let x = ac.dot(q) / det;
        if x > 1e-5 {
            (x, if det < 0. { 1 } else { -1 })
        } else {
            (f32::MAX, 0)
        }
    }
    // Closest point classified by the seven Voronoi regions of the triangle.
    fn distance2(self, p: Vec3) -> f32 {
        let a = self.a;
        let b = self.b;
        let c = self.c;
        let ab = b - a;
        let ac = c - a;
        let ap = p - a;
        let d1 = ab.dot(ap);
        let d2 = ac.dot(ap);
        if d1 <= 0. && d2 <= 0. {
            return ap.length_squared();
        }
        let bp = p - b;
        let d3 = ab.dot(bp);
        let d4 = ac.dot(bp);
        if d3 >= 0. && d4 <= d3 {
            return bp.length_squared();
        }
        let vc = d1 * d4 - d3 * d2;
        if vc <= 0. && d1 >= 0. && d3 <= 0. {
            return (ap - ab * (d1 / (d1 - d3))).length_squared();
        }
        let cp = p - c;
        let d5 = ab.dot(cp);
        let d6 = ac.dot(cp);
        if d6 >= 0. && d5 <= d6 {
            return cp.length_squared();
        }
        let vb = d5 * d2 - d1 * d6;
        if vb <= 0. && d2 >= 0. && d6 <= 0. {
            return (ap - ac * (d2 / (d2 - d6))).length_squared();
        }
        let va = d3 * d6 - d5 * d4;
        if va <= 0. && d4 >= d3 && d5 >= d6 {
            return (bp - (c - b) * ((d4 - d3) / (d4 - d3 + d5 - d6))).length_squared();
        }
        let n = ab.cross(ac);
        ap.dot(n).powi(2) / n.length_squared().max(1e-30)
    }
}
struct Node {
    lo: Vec3,
    hi: Vec3,
    start: usize,
    count: usize,
    end: usize,
}
impl Node {
    fn hits(&self, o: Vec3, inv: Vec3, limit: f32) -> bool {
        let a = (self.lo - o) * inv;
        let b = (self.hi - o) * inv;
        a.min(b).max_element().max(0.) <= a.max(b).min_element().min(limit)
    }
}
pub struct Bvh {
    tris: Vec<Tri>,
    nodes: Vec<Node>,
}
fn inverse(d: Vec3) -> Vec3 {
    Vec3::from_array(
        d.to_array()
            .map(|x| if x.abs() < 1e-15 { 1e15 } else { x.recip() }),
    )
}
impl Bvh {
    pub fn new(mesh: &Mesh) -> Self {
        let tris = mesh
            .idx
            .as_chunks::<3>()
            .0
            .iter()
            .map(|v| {
                let p = |i: usize| Vec3::from(mesh.v[v[i] as usize].p);
                Tri {
                    a: p(0),
                    b: p(1),
                    c: p(2),
                }
            })
            .filter(|t| (t.a - t.b).cross(t.a - t.c).length_squared() > 1e-24)
            .collect();
        let mut b = Self {
            tris,
            nodes: vec![],
        };
        b.build(0, b.tris.len());
        b
    }
    fn build(&mut self, start: usize, n: usize) {
        let tri = &mut self.tris[start..start + n];
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = -lo;
        for t in tri.iter() {
            lo = lo.min(t.a).min(t.b).min(t.c);
            hi = hi.max(t.a).max(t.b).max(t.c);
        }
        let idx = self.nodes.len();
        self.nodes.push(Node {
            lo: lo - Vec3::splat(1e-6),
            hi: hi + Vec3::splat(1e-6),
            start,
            count: if n > 7 { 0 } else { n },
            end: idx + 1,
        });
        if n > 7 {
            let d = hi - lo;
            let axis = if d.x >= d.y && d.x >= d.z {
                0
            } else if d.y >= d.z {
                1
            } else {
                2
            };
            let proj = |t: &Tri| (t.a + t.b + t.c)[axis];
            tri.select_nth_unstable_by(n / 2, |a, b| proj(a).total_cmp(&proj(b)));
            self.build(start, n / 2);
            self.build(start + n / 2, n - n / 2);
            self.nodes[idx].end = self.nodes.len();
        }
    }
    pub fn distance(&self, o: Vec3, dir: Vec3, max: f32) -> f32 {
        let inv = inverse(dir);
        let mut i = 0;
        let mut best = max;
        while i < self.nodes.len() {
            let n = &self.nodes[i];
            if !n.hits(o, inv, best) {
                i = n.end;
                continue;
            }
            for t in &self.tris[n.start..n.start + n.count] {
                best = best.min(t.hit(o, dir).0)
            }
            i += 1;
        }
        best
    }
    // Closest front-facing position and outward normal in the editing view.
    pub fn pick(&self, o: Vec3, dir: Vec3) -> Option<(Vec3, Vec3)> {
        let inv = inverse(dir);
        let mut i = 0;
        let mut best = f32::MAX;
        let mut normal = None;
        while i < self.nodes.len() {
            let n = &self.nodes[i];
            if !n.hits(o, inv, best) {
                i = n.end;
                continue;
            }
            for t in &self.tris[n.start..n.start + n.count] {
                let d = t.hit(o, dir).0;
                if d < best {
                    best = d;
                    let surface = (t.b - t.a).cross(t.c - t.a).normalize();
                    normal = Some(if dir.dot(surface) > 0. {
                        -surface
                    } else {
                        surface
                    });
                }
            }
            i += 1;
        }
        normal.map(|n| (o + dir * best, n))
    }
    pub fn blocks(&self, a: Vec3, b: Vec3) -> bool {
        let delta = b - a;
        let d = delta.length();
        if d < 1e-6 {
            return false;
        }
        let v = delta / d;
        self.distance(a, v, d) < d - 1e-6
    }
    pub fn inside(&self, o: Vec3) -> bool {
        let n = &self.nodes[0];
        if o.cmplt(n.lo).any() || o.cmpgt(n.hi).any() {
            return false;
        }
        let d = vec3(1., 0.231, 0.113);
        let inv = inverse(d);
        let mut i = 0;
        let mut winding = 0;
        while i < self.nodes.len() {
            let n = &self.nodes[i];
            if !n.hits(o, inv, f32::MAX) {
                i = n.end;
                continue;
            }
            for t in &self.tris[n.start..n.start + n.count] {
                winding += t.hit(o, d).1
            }
            i += 1;
        }
        winding != 0
    }
    pub fn within(&self, p: Vec3, r: f32) -> bool {
        let mut i = 0;
        let r2 = r * r;
        while i < self.nodes.len() {
            let n = &self.nodes[i];
            if (p - p.clamp(n.lo, n.hi)).length_squared() > r2 {
                i = n.end;
                continue;
            }
            for t in &self.tris[n.start..n.start + n.count] {
                if t.distance2(p) <= r2 {
                    return true;
                }
            }
            i += 1;
        }
        false
    }
}
#[derive(Clone, Copy)]
pub struct Housing {
    pub a: Vec3,
    pub dir: Vec3,
    pub length: f32,
    pub radius: f32,
}
impl Housing {
    pub fn unit(u: &Unit) -> Self {
        Self {
            a: u.pose.pos(),
            dir: u.pose.dir(),
            length: u.camera.length * 0.001,
            radius: u.camera.diameter * 0.0005,
        }
    }
    pub fn lamp(l: &Lamp) -> Self {
        let length = l.light.length * 0.001;
        Self {
            a: l.pose.pos() - l.pose.dir() * length,
            dir: l.pose.dir(),
            length,
            radius: l.light.diameter * 0.0005,
        }
    }
    pub fn end(self) -> Vec3 {
        self.a + self.dir * self.length
    }
    pub fn contains(self, p: Vec3) -> bool {
        let d = p - self.a;
        let z = d.dot(self.dir);
        z >= 0.
            && z <= self.length
            && (d - self.dir * z).length_squared() <= self.radius * self.radius
    }
    pub fn blocks(self, start: Vec3, end: Vec3) -> bool {
        let rel = start - self.a;
        let d = end - start;
        let z = rel.dot(self.dir);
        let dz = d.dot(self.dir);
        let (mut low, mut high) = (0.00001f32, 0.99999f32);
        if dz.abs() < 1e-8 {
            if z < 0. || z > self.length {
                return false;
            }
        } else {
            let a = -z / dz;
            let b = (self.length - z) / dz;
            low = low.max(a.min(b));
            high = high.min(a.max(b));
            if low > high {
                return false;
            }
        }
        let o = rel - self.dir * z;
        let s = d - self.dir * dz;
        let t = (-o.dot(s) / s.length_squared().max(1e-15)).clamp(low, high);
        (o + s * t).length_squared() < self.radius * self.radius
    }
    // Conservative capsule envelopes for rejecting conflicting installation proposals.
    pub fn conflicts(self, other: Self) -> bool {
        self.too_close(other, 0.)
    }
    pub fn too_close(self, other: Self, clearance_mm: f32) -> bool {
        let u = self.dir;
        let v = other.dir;
        let m = self.a - other.a;
        let a = m.dot(u);
        let b = m.dot(v);
        let c = u.dot(v);
        let mut s = ((c * b - a) / (1. - c * c).max(1e-9)).clamp(0., self.length);
        let t = (b + c * s).clamp(0., other.length);
        s = (c * t - a).clamp(0., self.length);
        (m + s * u - t * v).length_squared()
            < (self.radius + other.radius + clearance_mm * 0.001).powi(2)
    }
}
pub struct Beam {
    housing: Housing,
    cosine: f32,
    body: usize,
    slot: usize,
}
impl Beam {
    fn reaches(&self, r: &Rig, p: Vec3) -> bool {
        let d = p - self.housing.end();
        d.dot(self.housing.dir) > self.cosine * d.length()
            && r.blocker(self.housing.end(), p, self.body).is_none()
    }
}
pub struct Rig {
    pub hull: Arc<Bvh>,
    pub eyes: Vec<(Optical, usize)>,
    pub bodies: Vec<(String, Housing)>,
    lights: Vec<Beam>,
}
impl Rig {
    pub fn new(hull: Arc<Bvh>, plan: &Plan, full: bool, zoom: f32) -> Self {
        let mut eyes = vec![];
        let mut bodies = vec![];
        let mut lights = vec![];
        for u in &plan.units {
            if u.main && !full {
                continue;
            }
            if u.enabled && !u.main {
                eyes.push((u.optic(zoom), bodies.len()));
            }
            bodies.push((u.id.clone(), Housing::unit(u)));
        }
        for (slot, l) in plan.lamps.iter().enumerate() {
            let h = Housing::lamp(l);
            if l.power > 0. {
                lights.push(Beam {
                    housing: h,
                    cosine: (l.light.beam.to_radians() * 0.5).cos(),
                    body: if full { bodies.len() } else { usize::MAX },
                    slot,
                });
            }
            if full {
                bodies.push((l.id.clone(), h));
            }
        }
        Self {
            hull,
            eyes,
            bodies,
            lights,
        }
    }
    pub fn occupied(&self, p: Vec3) -> bool {
        self.bodies.iter().any(|b| b.1.contains(p))
    }
    pub fn blocker(&self, eye: Vec3, p: Vec3, own: usize) -> Option<&str> {
        if self.hull.blocks(eye, p) {
            return Some("机体");
        }
        for (i, (name, h)) in self.bodies.iter().enumerate() {
            if i != own && h.blocks(eye, p) {
                return Some(name);
            }
        }
        None
    }
    /// One bit per enabled ring eye. Housing indices need not equal the
    /// bit position (main cameras and disabled units still obstruct rays).
    pub fn visible_eyes(&self, p: Vec3) -> u32 {
        self.eyes.iter().enumerate().fold(0, |mask, (eye, (o, k))| {
            if o.project(p).is_some() && self.blocker(o.pos, p, *k).is_none() {
                mask | (1_u32 << eye)
            } else {
                mask
            }
        })
    }
    pub fn eye_index(&self, id: &str) -> Option<usize> {
        self.eyes.iter().position(|(_, k)| self.bodies[*k].0 == id)
    }
    pub fn count(&self, p: Vec3, n: usize) -> usize {
        self.eyes
            .iter()
            .filter(|(o, k)| o.project(p).is_some() && self.blocker(o.pos, p, *k).is_none())
            .take(n)
            .count()
    }
    pub fn lit(&self, p: Vec3) -> bool {
        self.lights.iter().any(|b| b.reaches(self, p))
    }
    /// One bit per installed lamp, including gaps for switched-off fixtures.
    pub fn light_mask(&self, p: Vec3) -> u32 {
        self.lights
            .iter()
            .filter(|b| b.reaches(self, p))
            .fold(0, |mask, b| mask | (1_u32 << b.slot))
    }
    pub fn checks(&self) -> Vec<String> {
        self.check_gaps(0.)
    }
    pub fn check_gaps(&self, clearance_mm: f32) -> Vec<String> {
        let mut issues = Vec::new();
        for (optic, k) in &self.eyes {
            let (id, h) = &self.bodies[*k];
            if optic.pos.distance(h.end()) > 1e-5
                && self.hull.inside(optic.pos)
                && !self.hull.inside(h.end())
            {
                issues.push(format!("{id} 光心在机壳内，请核对开孔"));
            }
        }
        for (i, (id, body)) in self.bodies.iter().enumerate() {
            if self.hull.inside(body.end()) {
                issues.push(format!("{id} 前窗在机体内"))
            }
            for (name, other) in &self.bodies[..i] {
                if body.conflicts(*other) {
                    issues.push(format!("{name} 与 {id} 包络接近"))
                } else if clearance_mm > 0. && body.too_close(*other, clearance_mm) {
                    issues.push(format!("{name} 与 {id} 净距不足 {clearance_mm} mm"))
                }
            }
        }
        issues
    }
}
