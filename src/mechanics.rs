//! Clearances use capsules around finite device axes. The optional rear
//! envelope represents connectors and the initial straight run of a cable.
use crate::{
    risk::{Region, Rules},
    spatial::Housing,
};
use bevy_math::Vec3;
impl Region {
    // Exact segment to AABB distance. Squared distance is a different quadratic
    // between each pair of consecutive slab crossings.
    pub fn intersects(self, h: Housing, gap: f32) -> bool {
        let a = h.a * 1000. - Vec3::from(self.center);
        let d = h.dir * (h.length * 1000.);
        let r = h.radius * 1000. + gap;
        let half = Vec3::from(self.size) * 0.5;
        if a.min(a + d).cmpgt(half + Vec3::splat(r)).any()
            || a.max(a + d).cmplt(-half - Vec3::splat(r)).any()
        {
            return false;
        }
        let mut knots = [0f32; 8];
        knots[1] = 1.;
        let mut n = 2;
        for j in 0..3 {
            if d[j].abs() < 1e-7 {
                continue;
            }
            for side in [-half[j], half[j]] {
                let t = (side - a[j]) / d[j];
                if t > 0. && t < 1. {
                    knots[n] = t;
                    n += 1;
                }
            }
        }
        knots[..n].sort_unstable_by(f32::total_cmp);
        knots[..n].windows(2).any(|span| {
            let m = a + d * ((span[0] + span[1]) * 0.5);
            let mut v = Vec3::ZERO;
            let mut u = Vec3::ZERO;
            for j in 0..3 {
                if m[j].abs() > half[j] {
                    v[j] = d[j];
                    u[j] = a[j] - m[j].signum() * half[j];
                }
            }
            let t = (-u.dot(v) / v.length_squared().max(1e-10)).clamp(span[0], span[1]);
            ((a + d * t).abs() - half).max(Vec3::ZERO).length_squared() <= r * r
        })
    }
}
impl Rules {
    pub fn lead(&self, h: Housing) -> Option<Housing> {
        self.reserve.map(|[len, d]| Housing {
            a: h.a,
            dir: -h.dir,
            length: len * 0.001,
            radius: d * 0.0005,
        })
    }
    pub fn exclusion(&self, h: Housing, gap: f32) -> Option<usize> {
        self.forbidden.iter().position(|&b| {
            b.intersects(h, gap) || self.lead(h).is_some_and(|tail| b.intersects(tail, gap))
        })
    }
    pub fn cable_conflict(&self, a: Housing, b: Housing, gap: f32) -> bool {
        if let (Some(x), Some(y)) = (self.lead(a), self.lead(b)) {
            x.too_close(b, gap) || y.too_close(a, gap) || x.too_close(y, gap)
        } else {
            false
        }
    }
    pub fn conflict(&self, a: Housing, b: Housing, gap: f32) -> bool {
        a.too_close(b, gap) || self.cable_conflict(a, b, gap)
    }
    pub fn mechanical(&self, bodies: &[(String, Housing)], gap: f32) -> Vec<String> {
        let mut errors = vec![];
        for (i, (id, h)) in bodies.iter().enumerate() {
            if let Some(k) = self.exclusion(*h, gap) {
                errors.push(format!("{id} 侵入禁装区 {} 或净距不足", k + 1));
            }
            for (name, b) in &bodies[..i] {
                if self.cable_conflict(*h, *b, gap) {
                    errors.push(format!("{id} 与 {name} 的出线空间冲突"));
                }
            }
        }
        errors
    }
}
#[cfg(test)]
mod test {
    use super::*;
    #[test]
    fn capsule_crossings_and_corners() {
        let region = Region {
            center: [0.; 3],
            size: [50.; 3],
        };
        let cylinder = |y: f32, z: f32| Housing {
            a: Vec3::new(-1., y, z),
            dir: Vec3::X,
            length: 2.,
            radius: 0.010,
        };
        assert!(region.intersects(cylinder(0., 0.), 0.));
        assert!(!region.intersects(cylinder(0.034, 0.034), 0.));
        assert!(region.intersects(cylinder(0.034, 0.034), 3.));
        let mut unit = cylinder(0., 0.);
        unit.a.x = 0.11;
        let rules = Rules {
            forbidden: vec![region],
            reserve: Some([120., 12.]),
            ..Default::default()
        };
        assert!(!region.intersects(unit, 0.));
        assert_eq!(rules.exclusion(unit, 0.), Some(0));
    }
}
