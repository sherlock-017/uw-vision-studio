//! Direct flux estimate and constrained pose/dimmer search for installed lamps.
//! Light levels do not participate in the binary geometric visibility test.
use crate::{
    analysis::{Flag, Settings, Surface, assess, cancelled, grid},
    model::*,
    risk::watts,
    spatial::{Bvh, Housing, Rig},
};
use anyhow::{Result, ensure};
use bevy_math::Vec3;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, atomic::Ordering};

pub const AREAS: [&str; 6] = [
    "距壳近场",
    "重点作业区",
    "海底面",
    "水平柱面",
    "球面",
    "水平切片",
];
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Design {
    pub domain: usize,
    pub lux: f32,
    pub extinction: f32,
    pub budget: f32,
    pub travel: f32,
    pub degrees: f32,
    pub dim: bool,
    pub lock: Vec<String>,
    pub priority: usize,
}
impl Default for Design {
    fn default() -> Self {
        Self {
            domain: 0,
            lux: 100.,
            extinction: 0.24,
            budget: 0.,
            travel: 0.,
            degrees: 25.,
            dim: true,
            lock: vec![],
            priority: 0,
        }
    }
}
impl Design {
    pub fn valid(&self) -> bool {
        self.domain < AREAS.len()
            && (0.1..=1e6).contains(&self.lux)
            && (0.0..=5.).contains(&self.extinction)
            && (0.0..=100000.).contains(&self.budget)
            && (0.0..=500.).contains(&self.travel)
            && (0.0..=90.).contains(&self.degrees)
            && self.priority < 3
            && self.lock.len() <= MAX_LAMP
    }
    pub fn effective(&self, p: &Plan) -> f32 {
        let config = p.scenario.rules.watt_max.unwrap_or(1e9) as f32;
        config.min(if self.budget > 0. { self.budget } else { 1e9 })
    }
    pub fn surface(&self) -> Surface {
        match self.domain {
            2 => Surface::Floor,
            3 => Surface::Wall,
            4 => Surface::Sphere,
            5 => Surface::Horizontal,
            _ => Surface::Near,
        }
    }
    fn points(&self, body: &Bvh, p: &Plan, size: Vec3, stop: &Flag) -> Result<Vec<Vec3>> {
        let s = &p.scenario.settings;
        if self.domain == 0 {
            return grid(body, s, size, stop);
        }
        if self.domain == 1 {
            return p
                .scenario
                .rules
                .zone
                .ok_or_else(|| anyhow::anyhow!("请先在分析设置中添加重点作业区"))?
                .grid(body, s, stop);
        }
        let surface = self.surface();
        // Uniform on a sphere via equal steps in sin(latitude).
        let pts = (0..360 * 180)
            .into_par_iter()
            .filter_map(|i| {
                if stop.load(Ordering::Relaxed) {
                    return None;
                }
                let u = ((i % 360) as f32 + 0.5) / 360.;
                let v = ((i / 360) as f32 + 0.5) / 180.;
                let v = if surface == Surface::Sphere {
                    (1. - 2. * v).acos() / std::f32::consts::PI
                } else {
                    v
                };
                let q = surface.point(u, v, s, size);
                (q.z >= -s.altitude - 1e-5 && !body.inside(q)).then_some(q)
            })
            .collect();
        cancelled(stop)?;
        Ok(pts)
    }
}
#[derive(Default, Clone, Debug)]
pub struct Metrics {
    pub n: usize,
    pub covered: usize,
    pub visible: usize,
    pub good: usize,
    pub excess: usize,
    pub p10: f32,
    pub median: f32,
    pub p90: f32,
    pub haze: f32,
    pub sampled_paths: usize,
    pub watts: f32,
    pub target: bool,
    pub near: f64,
    pub blocked: Vec<String>,
}
impl Metrics {
    pub fn rate(&self, v: usize) -> f32 {
        100. * v as f32 / self.n.max(1) as f32
    }
    pub fn joint(&self) -> f32 {
        self.rate(self.good)
    }
}
#[derive(Clone)]
pub struct Pair {
    pub base: Plan,
    pub candidate: Plan,
    pub before: Metrics,
    pub after: Metrics,
    pub config: Design,
    pub map: Vec<[f32; 4]>,
    pub stride: usize,
    pub note: String,
    pub unchanged: bool,
}
#[derive(Clone, Copy)]
struct Spot {
    at: Vec3,
    aim: Vec3,
    cos: f32,
    cd: f32,
    slot: usize,
    dist_min: f32,
}
impl Spot {
    fn new(l: &Lamp, slot: usize) -> Self {
        let c = (0.5 * l.light.beam.to_radians()).cos().clamp(-1., 0.99999);
        Self {
            at: l.pose.pos(),
            aim: l.pose.dir(),
            cos: c,
            cd: 1.65 * l.light.lumen.max(0.) * l.power / (std::f32::consts::TAU * (1. - c)),
            slot,
            dist_min: (l.light.diameter * 0.0005).max(0.02),
        }
    }
    fn lux(&self, rig: &Rig, x: Vec3, c: f32, ground: bool) -> f32 {
        let d = x - self.at;
        let dist = d.length();
        if dist < 1e-5 || self.cd <= 0. {
            return 0.;
        }
        let cos = d.dot(self.aim) / dist;
        if cos <= self.cos || (ground && d.z >= 0.) || rig.blocker(self.at, x, self.slot).is_some()
        {
            return 0.;
        }
        let falloff = ((cos - self.cos) / (1. - self.cos))
            .clamp(0., 1.)
            .powf(0.65);
        let incidence = if ground { -d.z / dist } else { 1. };
        self.cd * falloff * incidence * (-c * dist).exp() / dist.max(self.dist_min).powi(2)
    }
}
fn spots(p: &Plan) -> Vec<Spot> {
    p.lamps
        .iter()
        .enumerate()
        .map(|(i, l)| Spot::new(l, p.units.len() + i))
        .collect()
}
#[derive(Clone, Copy)]
struct Path {
    q: Vec3,
    view: Option<Vec3>,
}
fn path(r: &Rig, q: Vec3) -> Path {
    let view = r
        .eyes
        .iter()
        .filter_map(|(cam, i)| {
            if cam.project(q).is_none() || r.blocker(cam.pos, q, *i).is_some() {
                return None;
            }
            Some(cam.pos)
        })
        .min_by(|a, b| a.distance_squared(q).total_cmp(&b.distance_squared(q)));
    Path { q, view }
}
fn haze(ray: Path, lights: &[Spot], rig: &Rig, cfg: &Design) -> Option<f32> {
    let pos = ray.view?;
    let mut value = 0.;
    let length = pos.distance(ray.q).min(1.);
    for f in [0.16, 0.5, 0.84] {
        let q = pos + (ray.q - pos).normalize_or_zero() * f * length;
        let e: f32 = lights
            .iter()
            .map(|l| l.lux(rig, q, cfg.extinction, false))
            .sum();
        value += e / (e + cfg.lux);
    }
    Some(100. * value / 3. * (1. - (-cfg.extinction * length).exp()))
}
struct Evaluation<'a> {
    cfg: &'a Design,
    stop: &'a Flag,
    hull: Arc<Bvh>,
    size: Vec3,
}
impl Evaluation<'_> {
    fn detail(&self, p: &Plan, points: &[Vec3]) -> Result<(Metrics, Vec<(f32, bool)>)> {
        let cfg = self.cfg;
        let s = Settings {
            full: true,
            lamp_on: true,
            ..p.scenario.settings
        };
        let check = assess(self.hull.clone(), p, &s, self.size, self.stop, &|_| {})?;
        let rig = &check.rig;
        let lamps = spots(p);
        let stride = points.len().div_ceil(4000).max(1);
        let all: Vec<_> = points
            .par_iter()
            .enumerate()
            .map(|(i, &q)| {
                if self.stop.load(Ordering::Relaxed) {
                    return (0., false, None);
                }
                let ray = path(rig, q);
                let value: f32 = lamps
                    .iter()
                    .map(|l| l.lux(rig, q, cfg.extinction, cfg.domain == 2))
                    .sum();
                let fog = if i % stride == 0 {
                    haze(ray, &lamps, rig, cfg)
                } else {
                    None
                };
                (value, ray.view.is_some(), fog)
            })
            .collect();
        cancelled(self.stop)?;
        let mut m = Metrics {
            n: points.len(),
            near: check.near.blind() * 100.,
            watts: watts(p) as f32,
            target: check.passes(s.task),
            blocked: check.issues,
            ..Default::default()
        };
        let mut values = Vec::with_capacity(m.n);
        for &(e, seen, fog) in &all {
            values.push(e);
            if let Some(t) = fog {
                m.haze += t;
                m.sampled_paths += 1;
            }
            m.visible += usize::from(seen);
            m.covered += usize::from(e >= cfg.lux);
            m.good += usize::from(seen && e >= cfg.lux);
            m.excess += usize::from(e > 10. * cfg.lux);
        }
        m.haze /= m.sampled_paths.max(1) as f32;
        values.sort_unstable_by(f32::total_cmp);
        let percent = |i: usize| values[(values.len() - 1) * i / 100];
        (m.p10, m.median, m.p90) = (percent(10), percent(50), percent(90));
        if let Some(e) = p.scenario.rejection(p, &check.near) {
            m.blocked.push(e);
        }
        Ok((m, all.into_iter().map(|(e, v, _)| (e, v)).collect()))
    }
    fn can_put(&self, r: &Rig, p: &Plan, b: Housing, slot: usize) -> bool {
        let gap = p.scenario.mounts.clearance_mm;
        let cfg = &p.scenario.rules;
        !self.hull.inside(b.end())
            && cfg.exclusion(b, gap).is_none()
            && r.bodies
                .iter()
                .enumerate()
                .all(|(i, (_, x))| i == slot || !cfg.conflict(b, *x, gap))
    }
    fn possibilities(&self, p: &Plan, rig: &Rig, i: usize) -> Vec<Lamp> {
        let cfg = self.cfg;
        let l = &p.lamps[i];
        let mut poses = vec![l.clone()];
        let travel = cfg.travel * 0.001;
        let step = cfg.degrees;
        let h = Housing::lamp(l);
        let n = h.dir;
        let mut shifts = vec![Vec3::ZERO];
        if travel > 0. {
            // Shift along local tangents. Project back to the same hull and
            // retain the original window stand-off from the nearest surface.
            let original = self.hull.pick(h.end() + n * 0.002, -n);
            if let Some((q, normal)) =
                original.filter(|(q, _)| q.distance(h.end()) < h.length + 0.3)
            {
                let side = normal.any_orthonormal_vector();
                let rise = side.cross(normal).normalize_or_zero();
                for v in [side, -side, rise, -rise] {
                    let start = q + v * travel * 0.90 + normal * (travel + 0.15);
                    if let Some((hit, _)) = self.hull.pick(start, -normal)
                        && hit.distance(q) <= travel
                    {
                        shifts.push(hit - q);
                    }
                }
            }
        }
        let directions = if step > 0. {
            vec![
                (0., 0.),
                (-1., 0.),
                (1., 0.),
                (0., -1.),
                (0., 1.),
                (-0.5, -0.5),
                (0.5, -0.5),
                (-0.5, 0.5),
                (0.5, 0.5),
            ]
        } else {
            vec![(0., 0.)]
        };
        for offset in shifts {
            for &(yaw, pitch) in &directions {
                if offset == Vec3::ZERO && yaw == 0. && pitch == 0. {
                    continue;
                }
                let mut v = l.clone();
                v.pose.xyz = ((l.pose.pos() + offset) * 1000.)
                    .to_array()
                    .map(|x| (x * 10.).round() * 0.1);
                v.pose.angles[0] += step * yaw;
                v.pose.angles[1] = (v.pose.angles[1] + step * pitch).clamp(-90., 90.);
                if self.can_put(rig, p, Housing::lamp(&v), p.units.len() + i) {
                    poses.push(v);
                }
            }
        }
        poses
    }

    fn optimize(&self, base: &Plan, points: &[Vec3], status: &dyn Fn(String)) -> Result<Plan> {
        let cfg = self.cfg;
        let mut p = base.clone();
        let locked = |l: &Lamp| cfg.lock.contains(&l.id);
        let limit = cfg.effective(base);
        let fixed = base
            .lamps
            .iter()
            .filter(|l| locked(l))
            .map(|l| l.power * l.light.watts)
            .sum::<f32>();
        ensure!(fixed <= limit + 0.001, "锁定灯功耗已超过设定上限");
        let total = watts(base) as f32;
        if total > limit + 0.001 {
            ensure!(
                cfg.dim,
                "固定调光比例下已超过功耗预算，请允许调光或调整预算"
            );
            let factor = (limit - fixed).max(0.) / (total - fixed).max(1e-6);
            for l in p.lamps.iter_mut().filter(|l| !locked(l)) {
                l.power *= factor;
            }
        }
        let stride = points.len().div_ceil(2100).max(1);
        let mut ixs: Vec<_> = (0..p.lamps.len())
            .filter(|&i| !locked(&p.lamps[i]))
            .collect();
        ixs.sort_by(|&i, &j| p.lamps[j].light.lumen.total_cmp(&p.lamps[i].light.lumen));
        for (j, i) in ixs.iter().copied().enumerate() {
            cancelled(self.stop)?;
            status(format!(
                "优化 {}  ·  {} / {}",
                p.lamps[i].id,
                j + 1,
                ixs.len()
            ));
            let rig = Rig::new(self.hull.clone(), &p, true, p.scenario.settings.zoom);
            let mut lamps = spots(&p);
            lamps.remove(i);
            let ground = cfg.domain == 2;
            let rays: Vec<_> = points
                .par_iter()
                .step_by(stride)
                .filter_map(|&q| {
                    if rig.occupied(q) {
                        return None;
                    }
                    let ray = path(&rig, q);
                    let pos = ray.view?;
                    let lux: f32 = lamps
                        .iter()
                        .map(|v| v.lux(&rig, q, cfg.extinction, ground))
                        .sum();
                    let fog = pos + (q - pos).normalize_or_zero() * q.distance(pos).min(1.) * 0.42;
                    Some((q, lux, fog))
                })
                .collect();
            ensure!(!rays.is_empty(), "选定区域没有相机可见的优化样点");
            let l = &p.lamps[i];
            let watts_left = (limit - watts(&p) as f32 + l.light.watts * l.power).max(0.);
            let cap = (watts_left / l.light.watts.max(0.01)).min(1.);
            let poses = self.possibilities(&p, &rig, i);
            let other_power = (watts(&p) as f32 - l.light.watts * l.power).max(0.);
            let rates = [(1.0, 0.035, 0.09), (0.55, 0.15, 0.10), (0.78, 0.04, 0.42)][cfg.priority];
            let best = poses
                .into_par_iter()
                .enumerate()
                .filter_map(|(k, mut candidate)| {
                    if self.stop.load(Ordering::Relaxed) {
                        return None;
                    }
                    let spot = Spot::new(
                        &Lamp {
                            power: 1.,
                            ..candidate.clone()
                        },
                        p.units.len() + i,
                    );
                    let contributions: Vec<_> = rays
                        .iter()
                        .map(|&(q, lux, fog)| {
                            (
                                lux,
                                spot.lux(&rig, q, cfg.extinction, ground),
                                spot.lux(&rig, fog, cfg.extinction, false),
                            )
                        })
                        .collect();
                    let powers = if cfg.dim {
                        vec![l.power.min(cap), 0., 0.15, 0.25, 0.4, 0.55, 0.7, 0.85, cap]
                    } else {
                        vec![l.power]
                    };
                    let mut optimum = f32::NEG_INFINITY;
                    for power in powers.into_iter().filter(|&v| v <= cap + 0.0001) {
                        let mut value = 0.;
                        for (j, &(rest, add, near)) in contributions.iter().enumerate() {
                            let level = (rest + add * power) / cfg.lux;
                            let cover = if level >= 1. { 1. } else { 0. };
                            let hotspot = ((level - 10.) * 0.04).clamp(0., 1.);
                            let scatter = if j % 2 == 0 {
                                2. * near * power / (cfg.lux + near * power)
                            } else {
                                0.
                            };
                            value += rates.0 * (0.68 * cover + 0.32 * level.min(1.))
                                - 0.04 * hotspot
                                - rates.2 * scatter;
                        }
                        value = value / rays.len() as f32
                            - rates.1 * (other_power + power * l.light.watts)
                                / total.max(l.light.watts).max(1.);
                        if value > optimum {
                            optimum = value;
                            candidate.power = power;
                        }
                    }
                    (optimum.is_finite()).then_some((optimum, k, candidate))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
            if let Some((_, _, lamp)) = best {
                p.lamps[i] = lamp;
            }
        }
        cancelled(self.stop)?;
        ensure!(watts(&p) <= limit as f64 + 0.01, "搜索结果超过功耗预算");
        Ok(p)
    }
}
/// Estimate the same direct-light pass criterion used in the design panel.
pub(crate) fn print_sample(
    rig: &Rig,
    p: &Plan,
    size: Vec3,
    cfg: &Design,
    stop: &Flag,
) -> Result<(usize, usize)> {
    ensure!(cfg.valid(), "补光设计参数无效");
    let points = cfg.points(&rig.hull, p, size, stop)?;
    let stride = points.len().div_ceil(125000).max(1);
    let sources = spots(p);
    let summary = points
        .par_iter()
        .step_by(stride)
        .map(|&q| {
            if stop.load(Ordering::Relaxed) || rig.occupied(q) {
                return (0, 0);
            }
            let e: f32 = sources
                .iter()
                .map(|l| l.lux(rig, q, cfg.extinction, cfg.domain == 2))
                .sum();
            (usize::from(e >= cfg.lux && rig.count(q, 1) > 0), 1usize)
        })
        .reduce(|| (0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    cancelled(stop)?;
    Ok(summary)
}
pub fn calculate(
    hull: Arc<Bvh>,
    base: &Plan,
    size: Vec3,
    design: &Design,
    search: bool,
    stop: &Flag,
    status: &dyn Fn(String),
) -> Result<Pair> {
    ensure!(design.valid(), "补光设计参数无效");
    ensure!(
        !base.lamps.is_empty(),
        "请先添加补光灯，或从设备库生成初始灯组"
    );
    status("提取作业区并计算遮挡".into());
    let engine = Evaluation {
        cfg: design,
        stop,
        hull: hull.clone(),
        size,
    };
    let all = design.points(&hull, base, size, stop)?;
    let stride = all.len().div_ceil(125000).max(1);
    let wet: Vec<_> = all.into_iter().step_by(stride).collect();
    ensure!(!wet.is_empty(), "此区域没有水体，请检查范围和离底高度");
    let mut candidate = if search {
        engine.optimize(base, &wet, status)?
    } else {
        base.clone()
    };
    let s = base.scenario.settings;
    let a = Rig::new(hull.clone(), base, true, s.zoom);
    let b = Rig::new(hull.clone(), &candidate, true, s.zoom);
    let points: Vec<_> = wet
        .into_iter()
        .filter(|&q| !a.occupied(q) && !b.occupied(q))
        .collect();
    ensure!(!points.is_empty(), "此区域全部被机体或设备占用");
    status("复核原方案覆盖和照度".into());
    let (before, initial) = engine.detail(base, &points)?;
    let unchanged = base.lamps == candidate.lamps;
    status("复核新灯位的遮挡与覆盖".into());
    let (after, improved) = if unchanged {
        (before.clone(), initial.clone())
    } else {
        engine.detail(&candidate, &points)?
    };
    let note = if !search {
        "当前灯组估算完成"
    } else if unchanged {
        "未找到更好的调光或位姿"
    } else if before.target && !after.target {
        "新灯位会遮挡目标，请调整后再试"
    } else if after.joint() < before.joint() - 0.01 {
        "可见且达标比例下降，请权衡功耗和亮雾风险"
    } else {
        "已完成灯组与相机联合复核"
    };
    let step = points.len().div_ceil(45000).max(1);
    let map = points
        .iter()
        .enumerate()
        .step_by(step)
        .map(|(i, q)| {
            let (x, y) = if design.domain == 3 || design.domain == 4 {
                (q.y.atan2(q.x) / std::f32::consts::PI, -q.z)
            } else {
                (q.x, -q.y)
            };
            let val = |v: (f32, bool)| if v.1 { v.0 } else { -1. };
            [x, y, val(initial[i]), val(improved[i])]
        })
        .collect();
    candidate.scenario.illumination = Some(design.clone());
    Ok(Pair {
        base: base.clone(),
        candidate,
        before,
        after,
        config: design.clone(),
        map,
        stride,
        note: note.into(),
        unchanged,
    })
}
// Seed outward fixtures on the actual model. Probes approach each principal
// face from the water. Never replace installed fixtures implicitly.
pub fn seed(p: &mut Plan, body: Arc<Bvh>, size: Vec3, model: &Light, count: usize) -> usize {
    let mut created = 0;
    let gap = p.scenario.mounts.clearance_mm;
    let probe = size.length();
    let mut trials = vec![];
    for sign in [1., -1.] {
        for side in [1., -1.] {
            trials.push((
                Vec3::new(0., side * 0.31 * size.y, 0.08 * size.z),
                Vec3::X * sign,
            ));
        }
    }
    for i in [0.28, -0.28, 0., 0.42, -0.42, 0.145, -0.145] {
        for dir in [Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z] {
            trials.push((Vec3::new(i * size.x, 0., -0.08 * size.z), dir));
        }
    }
    for (from, dir) in trials {
        if created >= count || p.lamps.len() >= MAX_LAMP {
            break;
        }
        let Some((q, _)) = body.pick(from + dir * probe, -dir) else {
            continue;
        };
        let at = (q + dir * (model.length + 6.) * 0.001) * 1000.;
        let light = Lamp {
            id: crate::editor::lamp_id(p),
            label: "补光".into(),
            light: model.clone(),
            pose: Pose::new(
                at.x,
                at.y,
                at.z,
                dir.y.atan2(dir.x).to_degrees(),
                -dir.z.asin().to_degrees(),
            ),
            power: 0.65,
        };
        let h = Housing::lamp(&light);
        let rig = Rig::new(body.clone(), p, true, 1.);
        if !body.inside(h.end())
            && p.scenario.rules.exclusion(h, gap).is_none()
            && rig
                .bodies
                .iter()
                .all(|(_, b)| !p.scenario.rules.conflict(*b, h, gap))
        {
            p.lamps.push(light);
            created += 1;
        }
    }
    created
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_flux_distance_and_budget() -> Result<()> {
        let hull = Arc::new(Bvh::new(&crate::mesh::read_hull(STD_MODEL, None)?));
        let mut p = Plan::preset(false);
        let r = Rig::new(hull.clone(), &p, true, 1.);
        let s = Spot {
            at: Vec3::X * 2.,
            aim: Vec3::X,
            cd: 200.,
            cos: 0.7,
            slot: usize::MAX,
            dist_min: 0.02,
        };
        assert!((s.lux(&r, Vec3::X * 4., 0., false) - 50.).abs() < 0.001);
        assert!(s.lux(&r, Vec3::X * 4., 0.5, false) < 19.);
        assert_eq!(s.lux(&r, Vec3::X * 4., 0., true), 0.);
        assert_eq!(s.lux(&r, Vec3::Y * 2., 0., false), 0.);
        p.scenario.settings.pitch = 0.10;
        let cfg = Design {
            budget: 68.,
            travel: 50.,
            lock: vec![p.lamps[0].id.clone()],
            ..Default::default()
        };
        let result = calculate(
            hull.clone(),
            &p,
            Robot::default().scale(),
            &cfg,
            true,
            &Flag::default(),
            &|_| {},
        )?;
        assert!(result.after.watts <= 68.01 && result.after.n == result.before.n);
        assert_eq!(p.lamps[0], result.candidate.lamps[0]);
        p.lamps.clear();
        assert!(seed(&mut p, hull, Robot::default().scale(), &Light::default(), 8) >= 4);
        Ok(())
    }
}
