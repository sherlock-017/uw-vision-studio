use crate::model::*;
use anyhow::{Context, Result, ensure};
use bevy_math::{Mat4, Vec3};
use bytemuck::{Pod, Zeroable};
use std::f32::consts::TAU;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Vertex {
    pub p: [f32; 3],
    pub n: [f32; 3],
    pub color: [f32; 3],
    pub mat: f32,
    pub obj: f32,
}
#[derive(Clone, Default)]
pub struct Mesh {
    pub v: Vec<Vertex>,
    pub idx: Vec<u32>,
    pub owner: f32,
}
pub fn color(hex: u32) -> Vec3 {
    Vec3::new(
        (hex >> 16) as f32,
        ((hex >> 8) & 255) as f32,
        (hex & 255) as f32,
    ) / 255.
}
impl Mesh {
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.v.iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(lo, hi), v| {
                let p = Vec3::from(v.p);
                (lo.min(p), hi.max(p))
            },
        )
    }
    pub fn size(&self) -> Vec3 {
        let (a, b) = self.bounds();
        b - a
    }
    pub fn pt(&mut self, p: Vec3, n: Vec3, c: Vec3, m: f32) -> u32 {
        let i = self.v.len() as u32;
        self.v.push(Vertex {
            p: p.to_array(),
            n: n.to_array(),
            color: c.to_array(),
            mat: m,
            obj: self.owner,
        });
        i
    }
    pub fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, rgb: u32, m: f32) {
        let n = (b - a).cross(c - a).normalize_or_zero();
        let i = self.v.len() as u32;
        for p in [a, b, c, d] {
            self.pt(p, n, color(rgb), m);
        }
        self.idx.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
    }
    pub fn wall(&mut self, o: Vec3, r: Vec3, u: Vec3, rgb: u32, m: f32) {
        self.quad(o - r - u, o + r - u, o + r + u, o - r + u, rgb, m)
    }
    pub fn cuboid(&mut self, o: Vec3, d: Vec3, rgb: u32, m: f32) {
        for (x, y, z) in [
            (Vec3::X, Vec3::Y, Vec3::Z),
            (Vec3::Y, Vec3::Z, Vec3::X),
            (Vec3::Z, Vec3::X, Vec3::Y),
        ] {
            let a = x * d * 0.5;
            let b = y * d * 0.5;
            let c = z * d * 0.5;
            self.wall(o + c, a, b, rgb, m);
            self.wall(o - c, b, a, rgb, m);
        }
    }
    pub fn tube(&mut self, a: Vec3, b: Vec3, r: f32, rgb: u32, m: f32, sides: u32) {
        let delta = b - a;
        if delta.length_squared() < 1e-10 {
            return;
        }
        let z = delta.normalize();
        let x = z.any_orthonormal_vector();
        let y = z.cross(x);
        let c = color(rgb);
        let lo = self.pt(a, -z, c, m);
        let hi = self.pt(b, z, c, m);
        for i in 0..=sides {
            let t = TAU * i as f32 / sides as f32;
            let n = x * t.cos() + y * t.sin();
            let ix = self.pt(a + n * r, n, c, m);
            self.pt(b + n * r, n, c, m);
            self.pt(a + n * r, -z, c, m);
            self.pt(b + n * r, z, c, m);
            if i > 0 {
                self.idx.extend([
                    ix - 4,
                    ix,
                    ix + 1,
                    ix - 4,
                    ix + 1,
                    ix - 3,
                    lo,
                    ix + 2,
                    ix - 2,
                    hi,
                    ix - 1,
                    ix + 3,
                ])
            }
        }
    }
    pub fn ball(&mut self, o: Vec3, d: Vec3, rgb: u32, m: f32, rough: f32, k: u32) {
        let c = color(rgb);
        for j in 0..=k {
            let el = std::f32::consts::PI * (j as f32 / k as f32 - 0.5);
            for i in 0..=k * 2 {
                let ang = TAU * i as f32 / (k * 2) as f32;
                let n = Vec3::new(el.cos() * ang.cos(), el.cos() * ang.sin(), el.sin());
                let b = (n.dot(Vec3::new(5.2, 7.3, 3.7)) + o.x).sin()
                    * (n.dot(Vec3::new(3.2, 1.6, 8.1)) + o.y).cos()
                    * rough;
                let ix = self.pt(
                    o + d * n * (1. + b),
                    (n / d).normalize_or_zero(),
                    c * (1. + b),
                    m,
                );
                if i > 0 && j > 0 {
                    let p = ix - (k * 2 + 1);
                    self.idx.extend([p - 1, p, ix, p - 1, ix, ix - 1])
                }
            }
        }
    }
}
pub fn read_hull(bytes: &[u8], size: Option<Vec3>) -> Result<Mesh> {
    let glb = gltf::Gltf::from_slice(bytes).context("无法解析 GLB 文件")?;
    let data = glb.blob.as_ref().context("需要内嵌二进制几何的 GLB")?;
    let mut out = Mesh::default();
    let sc = glb
        .default_scene()
        .or_else(|| glb.scenes().next())
        .context("GLB 没有场景")?;
    let mut stack: Vec<_> = sc.nodes().map(|n| (n, Mat4::IDENTITY, 0)).collect();
    let mut visited = 0;
    while let Some((node, parent, depth)) = stack.pop() {
        visited += 1;
        ensure!(depth < 128 && visited < 100000, "模型层级过深");
        let tf = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        stack.extend(node.children().map(|n| (n, tf, depth + 1)));
        let Some(m) = node.mesh() else { continue };
        for p in m.primitives() {
            if p.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = p.reader(|buf| {
                if matches!(buf.source(), gltf::buffer::Source::Bin) {
                    Some(data.as_slice())
                } else {
                    None
                }
            });
            let base = p.material().pbr_metallic_roughness().base_color_factor();
            let col = Vec3::new(base[0].sqrt(), base[1].sqrt(), base[2].sqrt());
            let off = out.v.len() as u32;
            let cv = |p: Vec3| Vec3::new(p.x, -p.z, p.y);
            let normals = reader.read_normals();
            let mut ns = normals;
            let normal_matrix = tf.inverse().transpose();
            let positions = reader.read_positions().context("GLB 须含顶点坐标")?;
            ensure!(
                positions.len() + out.v.len() < 2_000_000,
                "模型超过 200 万个顶点，请先简化"
            );
            for pos in positions {
                let v = cv(tf.transform_point3(Vec3::from(pos)));
                ensure!(v.is_finite(), "模型坐标无效");
                let n = ns
                    .as_mut()
                    .and_then(|n| n.next())
                    .map(|n| cv(normal_matrix.transform_vector3(Vec3::from(n))).normalize_or_zero())
                    .unwrap_or_default();
                out.pt(v, n, col, 0.);
            }
            let indices: Vec<_> = if let Some(i) = reader.read_indices() {
                i.into_u32().collect()
            } else {
                (0..out.v.len() as u32 - off).collect()
            };
            ensure!(
                indices.len() % 3 == 0
                    && indices.len() + out.idx.len() <= 6_000_000
                    && indices
                        .iter()
                        .all(|i| (*i as usize) < out.v.len() - off as usize),
                "模型三角形无效或过多"
            );
            for tri in indices.as_chunks::<3>().0 {
                let [a, b, c] = [tri[0] + off, tri[1] + off, tri[2] + off];
                out.idx.extend([a, b, c]);
                if ns.is_none() {
                    let get = |i: u32| Vec3::from(out.v[i as usize].p);
                    let n = (get(b) - get(a)).cross(get(c) - get(a)).normalize_or_zero();
                    for i in [a, b, c] {
                        let f = &mut out.v[i as usize];
                        f.n = (Vec3::from(f.n) + n).to_array()
                    }
                }
            }
        }
    }
    let (lo, hi) = out.bounds();
    let d = hi - lo;
    ensure!(
        !out.idx.is_empty() && d.is_finite() && d.min_element() > 0.00001,
        "需要有体积的三角网格"
    );
    let scale = size.unwrap_or(d) / d;
    for v in &mut out.v {
        v.p = ((Vec3::from(v.p) - (hi + lo) * 0.5) * scale).to_array();
        v.n = (Vec3::from(v.n) / scale).normalize_or_zero().to_array();
    }
    Ok(out)
}
pub fn equipment(plan: &Plan) -> Mesh {
    let mut m = Mesh::default();
    for (i, u) in plan.units.iter().enumerate() {
        m.owner = (i + 1) as f32;
        let z = u.pose.dir();
        let a = u.pose.pos();
        let b = u.window_center();
        let r = u.camera.diameter * 0.0005;
        m.tube(a, b - z * 0.012, r, 0x304455, 6., 24);
        m.tube(
            b - z * 0.027,
            b - z * 0.011,
            r * 1.025,
            if u.main { 0xf2a448 } else { 0xa6b8bf },
            6.,
            24,
        );
        m.tube(b - z * 0.011, b - z * 0.002, r * 0.99, 0x111d29, 0., 24);
        m.tube(
            b - z * 0.002,
            b - z * 0.0002,
            r * 0.74,
            if u.enabled { 0x176996 } else { 0x151719 },
            9.,
            24,
        );
    }
    for (i, l) in plan.lamps.iter().enumerate() {
        m.owner = -(i as f32 + 1.);
        let z = l.pose.dir();
        let b = l.pose.pos();
        let r = l.light.diameter * 0.0005;
        m.tube(b - z * l.light.length * 0.001, b, r, 0x253844, 6., 18);
        m.tube(b, b + z * 0.001, r * 0.84, 0xfdfcec, 5., 16);
    }
    m
}
