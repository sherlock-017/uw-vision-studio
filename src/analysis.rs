use crate::{model::*, spatial::*};
use anyhow::{Result, ensure};
use bevy_math::{Vec3, vec3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Surface {
    Wall,
    Floor,
    Sphere,
    All,
    Near,
    Horizontal,
    Longitudinal,
}
impl Surface {
    pub fn name(self) -> &'static str {
        match self {
            Self::Wall => "水平柱面",
            Self::Floor => "海底面",
            Self::Sphere => "球面",
            Self::All => "三面联合",
            Self::Near => "近场体积",
            Self::Horizontal => "水平剖面",
            Self::Longitudinal => "纵向剖面",
        }
    }
    pub fn list(self) -> &'static [Surface] {
        match self {
            Self::All => &[Self::Wall, Self::Floor, Self::Sphere],
            Self::Wall => &[Self::Wall],
            Self::Floor => &[Self::Floor],
            Self::Sphere => &[Self::Sphere],
            _ => &[],
        }
    }
    pub fn cut(self) -> bool {
        matches!(self, Self::Horizontal | Self::Longitudinal)
    }
    pub fn point(self, u: f32, v: f32, s: &Settings, size: Vec3) -> Vec3 {
        let a = (0.5 - u) * std::f32::consts::TAU;
        let t = (0.5 - v) * std::f32::consts::PI;
        let x = (u - 0.5) * (size.x + (2. * s.outer).max(1.8));
        match self {
            Self::Wall => vec3(s.radius * a.cos(), s.radius * a.sin(), (0.5 - v) * s.band),
            Self::Sphere => vec3(
                s.radius * t.cos() * a.cos(),
                s.radius * t.cos() * a.sin(),
                s.radius * t.sin(),
            ),
            Self::Floor => vec3((u - 0.5) * 6., (0.5 - v) * 3., -s.altitude),
            Self::Horizontal => vec3(
                x,
                (0.5 - v) * (size.y + (2. * s.outer).max(1.5)),
                s.cut_z / 1000.,
            ),
            Self::Longitudinal => vec3(
                x,
                s.cut_y / 1000.,
                (0.5 - v) * (size.z + (2. * s.outer).max(1.8)),
            ),
            _ => Vec3::ZERO,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub task: Surface,
    pub radius: f32,
    pub band: f32,
    pub altitude: f32,
    pub outer: f32,
    pub pitch: f32,
    pub full: bool,
    pub cut_z: f32,
    pub cut_y: f32,
    pub zoom: f32,
    pub lamp_on: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            task: Surface::Wall,
            radius: 2.,
            band: 1.,
            altitude: 1.,
            outer: 0.5,
            pitch: 0.05,
            full: true,
            cut_z: -60.,
            cut_y: 0.,
            zoom: 1.,
            lamp_on: true,
        }
    }
}
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Score {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk: Option<Box<crate::risk::Risk>>,
    pub counts: [usize; 4],
    pub samples: usize,
    pub illumination: usize,
    pub first: Option<[f32; 3]>,
    pub total_weight: f64,
    pub visible_weight: f64,
    pub multi_weight: f64,
    pub lit_weight: f64,
    pub both_weight: f64,
}
impl Score {
    pub fn record(&mut self, n: usize, lit: bool, weight: f64, p: Vec3) {
        self.counts[n.min(3)] += 1;
        self.samples += 1;
        self.total_weight += weight;
        if n == 0 && self.first.is_none() {
            self.first = Some(p.to_array());
        }
        if n > 0 {
            self.visible_weight += weight
        }
        if n > 1 {
            self.multi_weight += weight
        }
        if lit {
            self.illumination += 1;
            self.lit_weight += weight;
            if n > 0 {
                self.both_weight += weight
            }
        }
    }
    pub fn coverage(&self) -> f64 {
        self.visible_weight / self.total_weight.max(1e-20)
    }
    pub fn multi(&self) -> f64 {
        self.multi_weight / self.total_weight.max(1e-20)
    }
    pub fn blind(&self) -> f64 {
        self.counts[0] as f64 / self.samples.max(1) as f64
    }
}
#[derive(Default, Clone, Copy, Debug, Serialize)]
pub struct Contribution {
    pub visible: usize,
    pub exclusive: usize,
    pub visible_weight: f64,
    pub exclusive_weight: f64,
}
fn record_eyes(eyes: &mut [Contribution], mut mask: u32, weight: f64) {
    let only = mask.is_power_of_two();
    while mask != 0 {
        let i = mask.trailing_zeros() as usize;
        let stat = &mut eyes[i];
        stat.visible += 1;
        stat.visible_weight += weight;
        if only {
            stat.exclusive += 1;
            stat.exclusive_weight += weight;
        }
        mask &= mask - 1;
    }
}
pub struct Map {
    pub surface: Surface,
    pub w: usize,
    pub h: usize,
    pub pixels: Vec<u8>,
    pub visibility: Vec<u32>,
    pub eyes: Vec<Contribution>,
    pub score: Score,
}
#[derive(Default, Clone, Serialize)]
pub struct LampContribution {
    pub reached: usize,
    pub also_visible: usize,
    pub exclusive: usize,
    pub by_eye: Vec<usize>,
    #[serde(skip)]
    pub exclusive_points: Vec<Vec3>,
}
impl LampContribution {
    pub fn most_overlap(&self) -> Option<usize> {
        self.by_eye
            .iter()
            .enumerate()
            .filter(|(_, n)| **n > 0)
            .max_by_key(|(_, n)| **n)
            .map(|(k, _)| k)
    }
}
pub struct Report {
    pub near_lamps: Vec<LampContribution>,
    /// Static visibility masks for the water samples. A lost input changes
    /// observation, never the solid geometry or the denominator.
    pub(crate) near_masks: Vec<u32>,
    /// Unlike the compact masks, these cells retain the grid index of occupied
    /// hardware. Two plans can therefore be compared at identical world points.
    pub volume: Volume,
    pub maps: Vec<Map>,
    pub near: Score,
    pub near_eyes: Vec<Contribution>,
    pub blind_points: Vec<Vec3>,
    pub solo_points: Vec<Vec<Vec3>>,
    pub issues: Vec<String>,
    pub rig: Rig,
}
impl Report {
    pub fn lost_near(&self, plan: &crate::model::Plan, signal_loss: u32) -> usize {
        let mut lost = 0u32;
        for (eye, (slot, _)) in plan
            .units
            .iter()
            .enumerate()
            .filter(|(_, u)| u.enabled && !u.main)
            .enumerate()
        {
            if (signal_loss & (1u32 << slot)) != 0 {
                lost |= 1u32 << eye;
            }
        }
        if lost == 0 {
            return 0;
        }
        self.near_masks
            .iter()
            .filter(|&&mask| mask != 0 && mask & !lost == 0)
            .count()
    }
    pub fn passes(&self, task: Surface) -> bool {
        if task == Surface::Near {
            return self.near.samples > 0 && self.near.counts[0] == 0;
        }
        !task.list().is_empty()
            && task.list().iter().all(|t| {
                self.maps
                    .iter()
                    .any(|m| m.surface == *t && m.score.samples > 0 && m.score.counts[0] == 0)
            })
    }
}
pub type Flag = Arc<AtomicBool>;
pub fn cancelled(flag: &Flag) -> Result<()> {
    ensure!(!flag.load(Ordering::Relaxed), "已取消计算");
    Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lattice {
    pub dims: [usize; 3],
    pub step: Vec3,
    pub start: Vec3,
}

impl Lattice {
    pub fn new(size: Vec3, s: &Settings) -> Result<Self> {
        let len = size + Vec3::splat(s.outer * 2.);
        let dims = (len / s.pitch - Vec3::splat(1e-4)).ceil().max(Vec3::ONE);
        ensure!(
            dims.x * dims.y * dims.z <= 1_500_000.,
            "近场超过 150 万格，请增大步长或缩小范围"
        );
        let step = len / dims;
        let start = (step - len) * 0.5;
        Ok(Self {
            dims: dims.to_array().map(|d| d as usize),
            step,
            start,
        })
    }
    pub fn area(self) -> usize {
        self.dims[0] * self.dims[1]
    }
    pub fn point(self, i: usize) -> Vec3 {
        let [nx, ny, _] = self.dims;
        self.start
            + self.step
                * vec3(
                    (i % nx) as f32,
                    (ny - 1 - (i / nx) % ny) as f32,
                    (i / self.area()) as f32,
                )
    }
    pub fn index(self, q: Vec3) -> usize {
        let [nx, ny, _] = self.dims;
        let [ix, iy, iz] = ((q - self.start) / self.step)
            .round()
            .to_array()
            .map(|v| v as usize);
        (iz * ny + (ny - 1 - iy)) * nx + ix
    }
}
pub struct Volume {
    pub grid: Lattice,
    /// One byte per cell, using the same flags as Map. Bottom layer first,
    /// each layer runs from port to starboard and stern to bow.
    pub cells: Vec<u8>,
}
impl Volume {
    fn new(grid: Lattice) -> Self {
        Self {
            grid,
            cells: vec![6; grid.area() * grid.dims[2]],
        }
    }
}

pub fn grid(hull: &Bvh, s: &Settings, size: Vec3, stop: &Flag) -> Result<Vec<Vec3>> {
    let Lattice {
        dims: [nx, ny, nz],
        step,
        start,
    } = Lattice::new(size, s)?;
    let points: Vec<Vec3> = (0..nz)
        .into_par_iter()
        .flat_map_iter(|iz| {
            let mut pts = vec![];
            let z = start.z + step.z * iz as f32;
            if z >= -s.altitude && !stop.load(Ordering::Relaxed) {
                for ix in 0..nx {
                    for iy in 0..ny {
                        let p = vec3(
                            start.x + step.x * ix as f32,
                            start.y + step.y * iy as f32,
                            z,
                        );
                        if !hull.inside(p) && hull.within(p, s.outer) {
                            pts.push(p);
                        }
                    }
                }
            }
            pts
        })
        .collect();
    cancelled(stop)?;
    ensure!(!points.is_empty(), "未找到可评价的近场体素");
    Ok(points)
}
pub fn score_near(r: &Rig, points: &[Vec3], lights: bool) -> Score {
    near_detail(r, points, lights, None)
}

struct NearReview {
    volume: Volume,
    masks: Vec<u32>,
    blind: Vec<Vec3>,
    eyes: Vec<Contribution>,
    solo: Vec<Vec<Vec3>>,
    lamps: Vec<LampContribution>,
}
impl NearReview {
    fn record(&mut self, point: Vec3, mask: u32, mut lights: u32) {
        self.masks.push(mask);
        record_eyes(&mut self.eyes, mask, 1.);
        if mask == 0 {
            self.blind.push(point);
        }
        if mask.is_power_of_two() {
            self.solo[mask.trailing_zeros() as usize].push(point);
        }
        let one_light = lights.is_power_of_two();
        while lights != 0 {
            let idx = lights.trailing_zeros() as usize;
            let lamp = &mut self.lamps[idx];
            lamp.reached += 1;
            if one_light {
                lamp.exclusive += 1;
                lamp.exclusive_points.push(point);
            }
            if mask != 0 {
                lamp.also_visible += 1;
                let mut remaining = mask;
                while remaining != 0 {
                    lamp.by_eye[remaining.trailing_zeros() as usize] += 1;
                    remaining &= remaining - 1;
                }
            }
            lights &= lights - 1;
        }
    }
}
fn near_detail(
    r: &Rig,
    points: &[Vec3],
    lights: bool,
    mut detail: Option<&mut NearReview>,
) -> Score {
    let detailed = detail.is_some();
    let items: Vec<_> = points
        .par_iter()
        .map(|&p| {
            if r.occupied(p) {
                return (255, 0, 0);
            }
            if detailed {
                let mask = r.visible_eyes(p);
                let lit = if lights { r.light_mask(p) } else { 0 };
                (mask.count_ones().min(3) as u8, mask, lit)
            } else {
                (r.count(p, 3) as u8, 0, u32::from(lights && r.lit(p)))
            }
        })
        .collect();
    let mut score = Score::default();
    for (i, (n, mask, lit)) in items.into_iter().enumerate() {
        if let Some(d) = detail.as_deref_mut() {
            let j = d.volume.grid.index(points[i]);
            d.volume.cells[j] = if n == 255 {
                4
            } else {
                n + if lit != 0 { 8 } else { 0 }
            };
            if n != 255 {
                d.record(points[i], mask, lit);
            }
        }
        if n != 255 {
            score.record(n as usize, lit != 0, 1., points[i]);
        }
    }
    score
}
pub fn map(r: &Rig, s: &Settings, size: Vec3, surface: Surface, stop: &Flag) -> Result<Map> {
    let (w, h) = if surface.cut() {
        (400, 214)
    } else {
        (641, 321)
    };
    let point = |i: usize| {
        surface.point(
            (i % w) as f32 / (w - 1) as f32,
            (i / w) as f32 / (h - 1) as f32,
            s,
            size,
        )
    };
    let (pixels, visibility): (Vec<u8>, Vec<u32>) = (0..w * h)
        .into_par_iter()
        .map(|i| {
            if stop.load(Ordering::Relaxed) {
                return (5, 0);
            }
            let p = point(i);
            if surface.cut() {
                if p.z < -s.altitude {
                    return (5, 0);
                }
                if r.occupied(p) || r.hull.inside(p) {
                    return (4, 0);
                }
            }
            let mask = r.visible_eyes(p);
            (
                (mask.count_ones().min(3) as u8) + if s.lamp_on && r.lit(p) { 8 } else { 0 },
                mask,
            )
        })
        .unzip();
    let mut eyes = vec![Contribution::default(); r.eyes.len()];
    cancelled(stop)?;
    let mut score = Score::default();
    for (i, v) in pixels.iter().copied().enumerate() {
        if (v & 7) > 3 {
            continue;
        }
        let weight = if surface == Surface::Sphere {
            (std::f64::consts::PI * (i / w) as f64 / (h - 1) as f64).sin()
        } else {
            1.
        };
        record_eyes(&mut eyes, visibility[i], weight);
        score.record((v & 7) as usize, v >= 8, weight, point(i));
    }
    Ok(Map {
        surface,
        w,
        h,
        pixels,
        eyes,
        visibility,
        score,
    })
}
pub(crate) fn installation_issues(rig: &Rig, p: &Plan, s: &Settings) -> Vec<String> {
    let spacing = p.scenario.mounts.clearance_mm;
    let physical = (!s.full).then(|| Rig::new(rig.hull.clone(), p, true, s.zoom));
    let housing = physical.as_ref().unwrap_or(rig);
    let mut issues = if spacing == 0. {
        housing.checks()
    } else {
        housing.check_gaps(spacing)
    };
    issues.extend(p.scenario.rules.mechanical(&housing.bodies, spacing));
    for u in p
        .units
        .iter()
        .filter(|u| u.enabled && !u.main && (!u.locked || u.anchor.is_some()))
    {
        let fit = u.anchor.unwrap_or(p.scenario.fit);
        let contact = crate::model::Mounts::contact_mm(u, fit) * 0.001;
        if !housing.hull.within(contact, 0.006) {
            issues.push(format!(
                "{} {}接触点偏离壳面超过 6 mm",
                u.id,
                crate::workflow::fit_label(fit)
            ));
        }
    }
    issues
}
pub fn assess(
    h: Arc<Bvh>,
    p: &Plan,
    s: &Settings,
    size: Vec3,
    stop: &Flag,
    progress: &dyn Fn(String),
) -> Result<Report> {
    let rig = Rig::new(h, p, s.full, s.zoom);
    let issues = installation_issues(&rig, p, s);
    let mut maps = vec![];
    for t in [
        Surface::Wall,
        Surface::Sphere,
        Surface::Floor,
        Surface::Horizontal,
        Surface::Longitudinal,
    ] {
        progress(format!("检查{}与灯光可达性", t.name()));
        maps.push(map(&rig, s, size, t, stop)?);
    }
    progress("测量距壳体积".into());
    let samples = grid(&rig.hull, s, size, stop)?;
    let mut evidence = NearReview {
        volume: Volume::new(Lattice::new(size, s)?),
        masks: Vec::with_capacity(samples.len()),
        blind: vec![],
        eyes: vec![Contribution::default(); rig.eyes.len()],
        solo: vec![vec![]; rig.eyes.len()],
        lamps: vec![
            LampContribution {
                by_eye: vec![0; rig.eyes.len()],
                ..Default::default()
            };
            p.lamps.len()
        ],
    };
    let mut near = near_detail(&rig, &samples, s.lamp_on, Some(&mut evidence));
    progress("统计各距壳层、作业区和单路故障".into());
    let domain = crate::risk::Domain::new(&rig.hull, s, &samples, &p.scenario.rules, stop)?;
    domain.enrich(
        &rig,
        &samples,
        s,
        &mut near,
        Some((&evidence.masks, &evidence.volume)),
        stop,
    )?;
    let NearReview {
        volume,
        masks: near_masks,
        blind: blind_points,
        eyes: near_eyes,
        solo: solo_points,
        lamps: near_lamps,
    } = evidence;
    ensure!(near.samples > 0, "近场点均被设备占据");
    Ok(Report {
        volume,
        maps,
        near,
        near_eyes,
        near_lamps,
        near_masks,
        blind_points,
        solo_points,
        issues,
        rig,
    })
}
