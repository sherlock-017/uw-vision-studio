//! Decision data from the same rays and equipment bodies as the inspection maps.
//! Split the shell by true point-to-mesh distance, not distance to the bounding box.
use crate::{analysis::*, model::*, spatial::*};
use anyhow::{Result, ensure};
use bevy_math::Vec3;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

pub const GOALS: [&str; 5] = ["盲区达标", "台数最少", "盲区最小", "均衡优先", "冗余优先"];
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Region {
    pub center: [f32; 3],
    pub size: [f32; 3],
}
impl Default for Region {
    fn default() -> Self {
        Self {
            center: [1550., 0., -60.],
            size: [400., 1100., 600.],
        }
    }
}
impl Region {
    pub fn valid(&self) -> bool {
        self.center.iter().all(|v| v.abs() <= 200000.)
            && self.size.iter().all(|v| (1.0..=100000.).contains(v))
    }
    pub fn contains(&self, p: Vec3) -> bool {
        ((p * 1000. - Vec3::from(self.center)).abs() * 2.)
            .cmple(Vec3::from(self.size))
            .all()
    }
    pub fn dims(&self, s: &Settings) -> Result<[usize; 3]> {
        ensure!(self.valid(), "作业区的中心或尺寸无效");
        let dims = (Vec3::from(self.size) / (s.pitch * 1000.) - Vec3::splat(0.0001))
            .ceil()
            .max(Vec3::ONE);
        ensure!(
            dims.element_product() <= 500000.,
            "指定作业区超过 50 万格，请减小范围或增大步长"
        );
        Ok(dims.to_array().map(|v| v as usize))
    }
    pub fn grid(&self, hull: &Bvh, s: &Settings, stop: &Flag) -> Result<Vec<Vec3>> {
        let [nx, ny, nz] = self.dims(s)?;
        let ext = Vec3::from(self.size) * 0.001;
        let step = ext / Vec3::new(nx as f32, ny as f32, nz as f32);
        let start = Vec3::from(self.center) * 0.001 + (step - ext) * 0.5;
        let pts: Vec<_> = (0..nx * ny * nz)
            .into_par_iter()
            .filter_map(|i| {
                let p = start
                    + step * Vec3::new((i % nx) as f32, (i / nx % ny) as f32, (i / nx / ny) as f32);
                (self.contains(p)
                    && p.z >= -s.altitude
                    && !stop.load(std::sync::atomic::Ordering::Relaxed)
                    && !hull.inside(p))
                .then_some(p)
            })
            .collect();
        cancelled(stop)?;
        Ok(pts)
    }
}
/// Additional gates for selecting an admissible layout. An empty region never passes.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Rules {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbidden: Vec<Region>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve: Option<[f32; 2]>,
    pub zone: Option<Region>,
    pub zone_max: Option<f64>,
    pub inner_max: Option<f64>,
    pub dual_min: Option<f64>,
    pub worst_max: Option<f64>,
    pub light_min: Option<f64>,
    pub kg_max: Option<f64>,
    pub watt_max: Option<f64>,
}
impl Rules {
    pub fn empty(&self) -> bool {
        self == &Self::default()
    }
    pub fn check(&self, s: &Settings) -> Result<()> {
        ensure!(
            self.forbidden.len() <= 32 && self.forbidden.iter().all(Region::valid),
            "最多支持 32 个有效禁装区"
        );
        ensure!(
            self.reserve
                .is_none_or(|[l, d]| (1.0..=2000.).contains(&l) && (1.0..=500.).contains(&d)),
            "出线预留参数无效"
        );
        if let Some(z) = self.zone {
            z.dims(s)?;
        }
        ensure!(
            self.zone.is_some() || self.zone_max.is_none(),
            "请先指定作业区"
        );
        ensure!(
            [
                self.zone_max,
                self.inner_max,
                self.dual_min,
                self.worst_max,
                self.light_min
            ]
            .into_iter()
            .flatten()
            .all(|x| (0.0..=100.).contains(&x)),
            "比例约束应在 0 到 100% 之间"
        );
        ensure!(
            [self.kg_max, self.watt_max]
                .into_iter()
                .flatten()
                .all(|x| (0.0..=100000.).contains(&x)),
            "功耗或重量上限无效"
        );
        Ok(())
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Band {
    pub n: usize,
    pub blind: usize,
    pub dual: usize,
    pub joint: usize,
    pub first: Option<[f32; 3]>,
}
impl Band {
    fn record(&mut self, p: Vec3, mask: u32, lit: bool) {
        self.n += 1;
        if mask == 0 {
            self.blind += 1;
            self.first.get_or_insert(p.to_array());
        }
        if mask.count_ones() >= 2 {
            self.dual += 1;
        }
        if mask != 0 && lit {
            self.joint += 1;
        }
    }
    pub fn rate(&self, n: usize) -> Option<f64> {
        (self.n > 0).then_some(100. * n as f64 / self.n.max(1) as f64)
    }
    pub fn pct(&self) -> Option<f64> {
        self.rate(self.blind)
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Loss {
    pub id: String,
    pub seen: usize,
    pub lost: usize,
    pub first: Option<[f32; 3]>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Risk {
    pub layers: [Band; 4],
    pub zone: Option<Band>,
    pub outage: Vec<Loss>,
    /// Row-major counts of water samples visible to a pair, in outage order.
    pub pairs: Vec<usize>,
}
impl Risk {
    fn new(r: &Rig) -> Self {
        Self {
            outage: r
                .eyes
                .iter()
                .map(|(_, i)| Loss {
                    id: r.bodies[*i].0.clone(),
                    ..Default::default()
                })
                .collect(),
            pairs: vec![0; r.eyes.len().pow(2)],
            ..Default::default()
        }
    }
    pub fn valid(&self, score: &Score, p: &Plan) -> bool {
        let n = self.outage.len();
        let ok = |b: &Band| {
            b.n <= 5_000_000
                && b.blind <= b.n
                && b.dual <= b.n - b.blind
                && b.joint <= b.n - b.blind
                && b.first.is_some() == (b.blind > 0)
                && b.first.is_none_or(|v| v.into_iter().all(f32::is_finite))
        };
        n == p.count()
            && n <= crate::model::MAX_CAM
            && self.pairs.len() == n * n
            && self.layers.iter().all(ok)
            && self.zone.as_ref().is_none_or(ok)
            && self.layers.iter().map(|b| b.n).sum::<usize>() == score.samples
            && self.layers.iter().map(|b| b.blind).sum::<usize>() == score.counts[0]
            && self.outage.iter().enumerate().all(|(i, row)| {
                row.lost <= row.seen
                    && row.seen <= score.samples
                    && row.first.is_some() == (row.lost > 0)
                    && row.first.is_none_or(|v| v.into_iter().all(f32::is_finite))
                    && p.units
                        .iter()
                        .any(|u| u.enabled && !u.main && u.id == row.id)
                    && (0..n).all(|j| {
                        self.pairs[i * n + j] == self.pairs[j * n + i]
                            && self.pairs[i * n + j] <= row.seen - row.lost
                    })
            })
            && self.outage.iter().map(|l| l.lost).sum::<usize>() == score.counts[1]
    }
    pub fn worst(&self) -> Option<&Loss> {
        self.outage.iter().max_by_key(|l| l.lost)
    }
    pub fn outage_pct(&self, s: &Score) -> f64 {
        100. * (s.counts[0] + self.worst().map_or(0, |l| l.lost)) as f64 / s.samples.max(1) as f64
    }
    fn add(&mut self, p: Vec3, layer: u8, mask: u32, lit: bool) {
        self.layers[layer as usize].record(p, mask, lit);
        let n = self.outage.len();
        let mut left = mask;
        while left != 0 {
            let i = left.trailing_zeros() as usize;
            left &= left - 1;
            let l = &mut self.outage[i];
            l.seen += 1;
            if mask.is_power_of_two() {
                l.lost += 1;
                l.first.get_or_insert(p.to_array());
            }
            let mut right = left;
            while right != 0 {
                let j = right.trailing_zeros() as usize;
                right &= right - 1;
                self.pairs[i * n + j] += 1;
                self.pairs[j * n + i] += 1;
            }
        }
    }
}
/// Build once per search. All final rows use the same cell coordinates.
pub struct Domain {
    pub layer: Vec<u8>,
    pub zone: Option<Vec<Vec3>>,
}
impl Domain {
    pub fn new(h: &Bvh, s: &Settings, pts: &[Vec3], cfg: &Rules, stop: &Flag) -> Result<Self> {
        cfg.check(s)?;
        let layer = pts
            .par_iter()
            .map(|&p| {
                if s.outer <= 0.10 || h.within(p, 0.10) {
                    0
                } else if s.outer <= 0.30 || h.within(p, 0.30) {
                    1
                } else if s.outer <= 0.50 || h.within(p, 0.50) {
                    2
                } else {
                    3
                }
            })
            .collect();
        cancelled(stop)?;
        let zone = cfg.zone.map(|b| b.grid(h, s, stop)).transpose()?;
        Ok(Self { layer, zone })
    }
    pub fn enrich(
        &self,
        r: &Rig,
        pts: &[Vec3],
        s: &Settings,
        score: &mut Score,
        observed: Option<(&[u32], &Volume)>,
        stop: &Flag,
    ) -> Result<()> {
        let mut risk = Risk::new(r);
        let mut ix = 0;
        if let Some((m, v)) = observed {
            for (i, &p) in pts.iter().enumerate() {
                let flags = v.cells[v.grid.index(p)];
                if flags & 7 > 3 {
                    continue;
                }
                risk.add(
                    p,
                    self.layer[i],
                    *m.get(ix)
                        .ok_or_else(|| anyhow::anyhow!("缺少近场可见记录"))?,
                    flags & 8 != 0,
                );
                ix += 1;
            }
        } else {
            let info = points(r, pts, s, stop)?;
            *score = Score::default();
            for (i, cell) in info.into_iter().enumerate() {
                if let Some((m, lit)) = cell {
                    score.record(m.count_ones() as usize, lit, 1., pts[i]);
                    risk.add(pts[i], self.layer[i], m, lit);
                    ix += 1;
                }
            }
        }
        ensure!(ix == score.samples && ix > 0, "近场统计口径不一致");
        if let Some(z) = &self.zone {
            let mut b = Band::default();
            for (p, entry) in z.iter().zip(points(r, z, s, stop)?) {
                if let Some((mask, lit)) = entry {
                    b.record(*p, mask, lit)
                }
            }
            risk.zone = Some(b);
        }
        score.risk = Some(Box::new(risk));
        cancelled(stop)
    }
}
fn points(r: &Rig, p: &[Vec3], s: &Settings, stop: &Flag) -> Result<Vec<Option<(u32, bool)>>> {
    let result = p
        .par_iter()
        .map(|&v| {
            if stop.load(std::sync::atomic::Ordering::Relaxed) || r.occupied(v) {
                None
            } else {
                Some((r.visible_eyes(v), s.lamp_on && r.lit(v)))
            }
        })
        .collect();
    cancelled(stop)?;
    Ok(result)
}
pub fn mass(p: &Plan) -> f64 {
    p.units.iter().map(|c| c.camera.kg as f64).sum()
}
pub fn watts(p: &Plan) -> f64 {
    p.lamps
        .iter()
        .map(|l| (l.light.watts * l.power) as f64)
        .sum()
}
impl Scenario {
    pub fn weighted(&self) -> bool {
        let r = &self.rules;
        self.goal >= 3
            || r.zone.is_some()
            || r.dual_min.is_some()
            || r.inner_max.is_some()
            || r.worst_max.is_some()
            || r.light_min.is_some()
    }
    // Compare feasibility first, then total shortfall in percentage points,
    // then the selected objective. Mass and power stay fixed during a swap.
    pub fn merit(&self, p: &Plan, s: &Score) -> (bool, f64, f64, f64) {
        let r = &self.rules;
        let a = s.risk.as_ref().expect("verified water score");
        let excess =
            |v: Option<f64>, cap: Option<f64>| cap.map_or(0., |c| (v.unwrap_or(200.) - c).max(0.));
        let lack = |v: f64, t: Option<f64>| t.map_or(0., |target| (target - v).max(0.));
        let gap = excess(a.zone.as_ref().and_then(Band::pct), r.zone_max)
            + excess(a.layers[0].pct(), r.inner_max)
            + excess(Some(a.outage_pct(s)), r.worst_max)
            + lack(s.multi() * 100., r.dual_min)
            + lack(s.both_weight * 100. / s.total_weight.max(1.), r.light_min)
            + excess(
                Some(s.blind() * 100.),
                self.threshold().then_some(self.tolerance),
            );
        let (v, b) = self.rank(p, s);
        (self.rejection(p, s).is_some(), gap, v, b)
    }
    pub fn threshold(&self) -> bool {
        matches!(self.goal, 0 | 3 | 4)
    }
    pub fn rejection(&self, p: &Plan, s: &Score) -> Option<String> {
        if s.samples == 0 {
            return Some("无水体样点".into());
        }
        if self.threshold() && s.blind() * 100. > self.tolerance {
            return Some(format!("近场盲区超过 {:.2}%", self.tolerance));
        }
        let l = &self.rules;
        let reject = |name: &str, rate: Option<f64>, limit: Option<f64>, min: bool| {
            limit.and_then(|target| match rate {
                None => Some(format!("{name}无有效样点")),
                Some(v) if (min && v < target) || (!min && v > target) => {
                    Some(format!("{name} {v:.2}% 未达要求"))
                }
                _ => None,
            })
        };
        let a = s.risk.as_deref();
        if a.is_none() && (!l.empty() || self.goal >= 3) {
            return Some("请重新分析以获得分层指标".into());
        }
        reject(
            "作业区盲区",
            a.and_then(|m| m.zone.as_ref()?.pct()),
            l.zone_max,
            false,
        )
        .or_else(|| {
            reject(
                "贴壳盲区",
                a.and_then(|m| m.layers[0].pct()),
                l.inner_max,
                false,
            )
        })
        .or_else(|| reject("双路覆盖", Some(s.multi() * 100.), l.dual_min, true))
        .or_else(|| {
            reject(
                "单路中断盲区",
                a.map(|m| m.outage_pct(s)),
                l.worst_max,
                false,
            )
        })
        .or_else(|| {
            reject(
                "可见且光达",
                Some(s.both_weight * 100. / s.total_weight.max(1.)),
                l.light_min,
                true,
            )
        })
        .or_else(|| {
            l.kg_max
                .filter(|&v| mass(p) > v + 1e-5)
                .map(|_| "相机总重超限".into())
        })
        .or_else(|| {
            l.watt_max
                .filter(|&v| watts(p) > v + 1e-5)
                .map(|_| "补光功耗超限".into())
        })
    }
    pub fn rank(&self, p: &Plan, s: &Score) -> (f64, f64) {
        let n = p.count() as f64;
        let blind = s.blind() * 100.;
        let Some(r) = s.risk.as_deref().filter(|_| self.goal >= 3) else {
            return if self.goal == 2 {
                (blind, n)
            } else {
                (n, blind)
            };
        };
        let inner = r.layers[0].pct().unwrap_or(blind);
        let loss = r.outage_pct(s);
        let single = 100. - s.multi() * 100.;
        let dark = 100. - s.both_weight * 100. / s.total_weight.max(1.);
        let zone = r.zone.as_ref().and_then(Band::pct).unwrap_or(0.);
        let common = blind + inner * 0.22 + zone * 0.6 + dark * 0.12;
        let val = if self.goal == 4 {
            common + loss * 1.9 + single * 0.28 + n * 0.36
        } else {
            common + loss * 0.55 + single * 0.12 + n * 1.9 + mass(p) * 0.08 + watts(p) * 0.004
        };
        (val, n)
    }
}
