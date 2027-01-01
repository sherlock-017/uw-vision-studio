//! Procedural inspection site. Geometry is built once per environment change.
use crate::mesh::Mesh;
use bevy_math::{Vec3, vec3 as v};
use std::f32::consts::TAU;
struct Rng(u32);
impl Rng {
    fn f(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f32 / 16777216.
    }
    fn signed(&mut self) -> f32 {
        self.f() * 2. - 1.
    }
}
fn pillar(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let p = |z| v(x, y, z);
    m.tube(p(-0.3), p(0.18), 0.48, 0x485562, 6., 24);
    m.tube(p(0.18), p(h), 0.19, 0xa4a59b, 6., 28);
    for i in 0..(h * 2.) as usize {
        let z = 0.31 + i as f32 * 0.5;
        m.tube(
            p(z),
            p(z + 0.24),
            0.195,
            if i % 4 == 2 { 0xd96620 } else { 0xeeb234 },
            6.,
            28,
        );
        m.tube(p(z + 0.24), p(z + 0.29), 0.195, 0x1c2c39, 6., 28);
    }
    m.tube(p(h), p(h + 0.12), 0.25, 0x485765, 6., 24);
    for i in 0..8 {
        let t = i as f32 * TAU / 8.;
        let a = v(x + t.cos() * 0.38, y + t.sin() * 0.38, 0.18);
        m.tube(a, a + Vec3::Z * 0.045, 0.033, 0xb9b9ab, 6., 6);
    }
}
fn pipeline(m: &mut Mesh, y: f32) {
    let p = |x| v(x, y, 0.39);
    m.tube(p(-15.), p(15.), 0.185, 0xe39a32, 6., 28);
    for i in -6..=6 {
        let x = i as f32 * 2.4 + 0.8;
        m.tube(p(x - 0.16), p(x + 0.16), 0.205, 0x324b59, 6., 24);
        for q in [x - 0.11, x + 0.11] {
            m.tube(p(q - 0.035), p(q + 0.035), 0.264, 0x929c95, 6., 24);
        }
        m.cuboid(v(x, y, 0.035), v(0.6, 1.0, 0.32), 0x757970, 3.);
        for j in 0..8 {
            let a = j as f32 * TAU / 8.;
            let b = v(0., 0.237 * a.cos(), 0.237 * a.sin());
            m.tube(p(x - 0.17) + b, p(x + 0.17) + b, 0.014, 0x243537, 6., 7);
        }
    }
}
fn checker(m: &mut Mesh, x: f32, y: f32) {
    let origin = v(x, y, 1.2);
    for side in [-1., 1.] {
        let q = origin + Vec3::Y * 0.67 * side;
        m.tube(
            q - Vec3::Z * 1.38,
            q + Vec3::Z * 0.76,
            0.045,
            0xbac5c5,
            6.,
            12,
        );
    }
    m.cuboid(origin, v(0.07, 1.5, 1.18), 0xedeae2, 2.);
    for i in 0..8 {
        for j in 0..6 {
            let c = if j == 5 {
                [
                    0xe04a33, 0xf29a20, 0xf0d53c, 0x55be71, 0x33c3dc, 0x2253af, 0x81309c, 0x232730,
                ][i]
            } else if (i + j) % 2 == 0 {
                0x131b26
            } else {
                0xe9e4da
            };
            m.wall(
                origin + v(-0.037, (i as f32 - 3.5) * 0.16, (j as f32 - 2.5) * 0.16),
                -Vec3::Y * 0.08,
                Vec3::Z * 0.08,
                c,
                2.,
            );
        }
    }
}
pub fn site(kind: usize) -> Mesh {
    let mut m = Mesh::default();
    let mut rng = Rng(554737);
    let flat = kind == 1;
    let height = |x: f32, y: f32| {
        if flat {
            0.
        } else {
            let r = (x * x + y * y).sqrt();
            (r * 0.2).min(1.)
                * ((x * 0.51 + y * 0.33).sin() * 0.069
                    + (x * 1.71 - y * 0.29).cos() * 0.039
                    + (x * 0.41 + y * 1.97).sin() * 0.031)
        }
    };
    for j in 0..=100 {
        for i in 0..=100 {
            let x = (i as f32 - 50.) * 0.4;
            let y = (j as f32 - 50.) * 0.4;
            let n = v(
                height(x - 0.1, y) - height(x + 0.1, y),
                height(x, y - 0.1) - height(x, y + 0.1),
                0.2,
            )
            .normalize();
            let k = m.pt(
                v(x, y, height(x, y)),
                n,
                v(0.68, 0.65, 0.51),
                if flat { 10. } else { 1. },
            );
            if i > 0 && j > 0 {
                m.idx.extend([k - 102, k - 101, k, k - 102, k, k - 1]);
            }
        }
    }
    if kind != 2 {
        pipeline(&mut m, 1.55);
        for (x, y, h) in [
            (2.9, -1.65, 5.7),
            (-3.7, 2.65, 4.9),
            (6.7, 2.3, 6.1),
            (-6.8, -2.5, 6.0),
            (4.2, -5.3, 3.8),
        ] {
            pillar(&mut m, x, y, h)
        }
        checker(&mut m, if flat { 3.45 } else { 5.6 }, 0.);
        // Guard frame and a parked test weight.
        let o = v(-2.55, -1.88, 0.);
        for j in 0..=3 {
            for k in 0..=2 {
                let q = o + v(j as f32 * 0.36, k as f32 * 0.36, -0.14);
                if j == 0 || j == 3 || k == 0 || k == 2 {
                    m.tube(q, q + Vec3::Z * 1.13, 0.026, 0xf5a627, 6., 8)
                }
            }
        }
        for z in [0.24, 0.96] {
            for sign in [0., 1.] {
                let q = o + v(sign * 1.08, 0., z);
                m.tube(q, q + Vec3::Y * 0.72, 0.034, 0xe8a238, 6., 8);
                let q = o + v(0., sign * 0.72, z);
                m.tube(q, q + Vec3::X * 1.08, 0.034, 0xe8a238, 6., 8);
            }
        }
        m.cuboid(o + v(0.54, 0.36, 0.35), v(0.8, 0.49, 0.59), 0x364b54, 6.);
    }
    if !flat {
        let stone = [0x61635c, 0x707369, 0x646455, 0x494f4b, 0x858774, 0xa09474];
        for i in 0..620 {
            let x = rng.signed() * 14.;
            let y = rng.signed() * 14.;
            if x.abs() < 1.9 && y.abs() < 0.95
                || kind == 0 && ((y - 1.55).abs() < 0.5 || x.abs() < 5. && y.abs() < 0.6)
            {
                continue;
            }
            let k = if i < 86 {
                0.27 + rng.f() * 0.75
            } else {
                0.03 + rng.f().powi(2) * 0.16
            };
            let d = v(
                k * 1.2,
                k * (0.5 + rng.f() * 0.55),
                k * (0.25 + 0.83 * rng.f()),
            );
            let o = v(x, y, height(x, y) - 0.009);
            m.ball(o, d, stone[i % 6], 3., 0.26, if i < 86 { 6 } else { 3 });
            if i % 4 == 0 {
                for j in 0..9 {
                    let b = o + v(k * rng.signed(), k * rng.signed(), 0.);
                    let lean = v(rng.signed(), rng.signed(), 0.) * 0.14;
                    let h = 0.1 + 0.49 * rng.f();
                    let t = j as f32 * 2.31;
                    let w = v(t.cos(), t.sin(), 0.) * 0.023;
                    let mid = b + lean * 0.49 + Vec3::Z * h * 0.55;
                    let end = b + lean + Vec3::Z * h;
                    let rgb = if j % 3 == 1 { 0x96a153 } else { 0x568158 };
                    m.quad(b - w, b + w, mid + w * 0.72, mid - w * 0.72, rgb, 4.);
                    m.quad(
                        mid - w * 0.72,
                        mid + w * 0.72,
                        end + w * 0.07,
                        end - w * 0.07,
                        rgb,
                        4.,
                    );
                }
            }
        }
    }
    // Fine suspended particles are rendered as screen-facing quads.
    for _ in 0..1700 {
        let p = v(rng.signed() * 11., rng.signed() * 11., rng.f() * 6.);
        let k = m.v.len() as u32;
        for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
            m.pt(p, v(x, y, 0.), Vec3::splat(0.7), 8.);
        }
        m.idx.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
    }
    m
}
