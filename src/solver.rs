//! Coverage search over a finite set of mounting poses.
//! First solve a relaxation on a subset of points. Verify every retained layout
//! with mutual occlusion on the full grid, adding counterexamples until stable.
use crate::{analysis::*, model::*, spatial::*};
use anyhow::{Result, bail, ensure};
use bevy_math::{Vec3, vec3};
use rayon::prelude::*;
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Fit {
    Half,
    Exposed,
    Flush,
}
impl Fit {
    pub fn inset_mm(self, length: f32) -> f32 {
        match self {
            Self::Exposed => -2.,
            Self::Half => length * 0.5,
            Self::Flush => (length - 5.).max(0.),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Constraints {
    pub cap: usize,
    pub fit: Fit,
    pub target: Surface,
    pub model: Camera,
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OptionRow {
    pub plan: Plan,
    pub near: Score,
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Proposals {
    pub rows: Vec<OptionRow>,
    pub candidates: usize,
    pub tested: usize,
    pub min: usize,
    pub message: String,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash, Debug, Ord, PartialOrd)]
struct Bits([u64; 5]);
impl Bits {
    fn insert(&mut self, i: usize) {
        self.0[i / 64] |= 1u64 << (i % 64)
    }
    fn has(self, i: usize) -> bool {
        self.0[i / 64] & (1u64 << (i % 64)) != 0
    }
    fn count(self) -> u32 {
        self.0.iter().map(|v| v.count_ones()).sum()
    }
    fn first(&mut self) -> Option<usize> {
        for (i, v) in self.0.iter_mut().enumerate() {
            if *v != 0 {
                let j = v.trailing_zeros();
                *v &= *v - 1;
                return Some(i * 64 + j as usize);
            }
        }
        None
    }
    fn and(mut self, r: Self) -> Self {
        for j in 0..5 {
            self.0[j] &= r.0[j]
        }
        self
    }
    fn or(mut self, r: Self) -> Self {
        for j in 0..5 {
            self.0[j] |= r.0[j]
        }
        self
    }
    fn without(mut self, r: Self) -> Self {
        for j in 0..5 {
            self.0[j] &= !r.0[j]
        }
        self
    }
    fn empty(self) -> bool {
        self.0 == [0; 5]
    }
}
struct Pool {
    base: Plan,
    units: Vec<Unit>,
    bounds: Vec<Housing>,
    eyes: Vec<Optical>,
    exclusions: Vec<Bits>,
    preferred: Bits,
    base_rig: Rig,
}
fn station_list(size: Vec3, mid: f32, top: f32) -> Vec<(Vec3, Vec3, [f32; 3], String)> {
    let mut slots = vec![];
    let half = size * 0.5;
    let mut add = |pt: Vec3, normal: Vec3, yaw, pitch, roll, s: &str| {
        slots.push((pt, normal, [yaw, pitch, roll], s.to_string()));
    };
    for sign in [1., -1.] {
        let end = if sign > 0. { "机首" } else { "机尾" };
        let side = if sign > 0. { "左舷" } else { "右舷" };
        let a = if sign > 0. { 0. } else { 180. };
        let front = Vec3::X * sign;
        let out = Vec3::Y * sign;
        for (pitch, roll) in [(0., 0.), (15., 0.), (0., 90.)] {
            add(vec3(half.x * sign, 0., mid), front, a, pitch, roll, end)
        }
        for y in [-0.32, 0.32] {
            for angle in [20., 45.] {
                add(
                    vec3(half.x * sign, half.y * y, mid),
                    front,
                    a + sign * y.signum() * angle,
                    0.,
                    0.,
                    end,
                );
            }
        }
        for x in [
            -0.8f32, -0.76, -0.66, -0.54, -0.36, 0.14, 0.36, 0.54, 0.66, 0.76, 0.8,
        ] {
            let p = vec3(x * half.x, half.y * sign, mid);
            for angle in [0., 30., -30., 50., -50.] {
                add(p, out, sign * (90. + x.signum() * angle), 0., 0., side)
            }
            for pitch in [-35., 35.] {
                add(p, out, 90. * sign, pitch, 0., side)
            }
            if x.abs() == 0.54 {
                add(p, out, 90. * sign, 15., 0., side)
            }
        }
        let normal = Vec3::Z * sign;
        let face = if sign > 0. { "顶部" } else { "腹部" };
        let z = if sign > 0. { top } else { -half.z };
        for x in [-0.55f32, 0., 0.55] {
            for roll in [0., 90.] {
                add(vec3(x * half.x, 0., z), normal, 0., -sign * 90., roll, face)
            }
            for s in [-1., 1.] {
                for pitch in [30., 55.] {
                    add(
                        vec3(x * half.x, s * half.y * 0.5, z),
                        normal,
                        s * 90.,
                        -sign * pitch,
                        0.,
                        face,
                    )
                }
                for pitch in [35., 60.] {
                    add(
                        vec3(x * half.x, s * half.y * 0.26, z),
                        normal,
                        if s > 0. { 0. } else { 180. },
                        -sign * pitch,
                        0.,
                        face,
                    )
                }
            }
        }
    }
    slots
}
fn pool(hull: Arc<Bvh>, robot: &Robot, p: &Plan, s: &Settings, c: &Constraints) -> Result<Pool> {
    let mut base = p.clone();
    base.units.retain(|u| u.main || u.locked);
    let base_rig = Rig::new(hull.clone(), &base, s.full, s.zoom);
    let physical = (!s.full).then(|| Rig::new(hull.clone(), &base, true, s.zoom));
    let installed = &physical.as_ref().unwrap_or(&base_rig).bodies;
    let mounts = p.scenario.mounts;
    let gap = mounts.clearance_mm;
    let rules = &p.scenario.rules;
    rules.check(s)?;
    if let Some(issue) = rules.mechanical(installed, gap).first() {
        bail!("固定设备存在安装限制 · {issue}")
    }
    ensure!(mounts.active() > 0, "至少选择一个可用的安装面");
    ensure!(base_rig.eyes.len() <= c.cap, "台数上限小于已锁定数量");
    if let Some(issue) = physical
        .as_ref()
        .unwrap_or(&base_rig)
        .check_gaps(gap)
        .first()
    {
        anyhow::bail!(
            "固定设备存在装配冲突 · {issue}。请调整主相机、灯位、锁定设备或预留净距后重试。"
        );
    }
    let mut units = vec![];
    let mut bounds = vec![];
    let mut eyes = vec![];
    let mut preferred = Bits::default();
    let size = robot.scale();
    let mid = if robot.asset.starts_with("ARV") {
        -size.z * 0.06 / if robot.asset == "ARV620" { 0.62 } else { 0.50 }
    } else {
        0.
    };
    let top = 0.5 * size.z + 2. * mid;
    let mut all = station_list(size, mid, top);
    // Additional roll alternatives on both sides.
    for a in [1., -1.] {
        for x in [-0.68, 0.68] {
            all.push((
                vec3(size.x * x * 0.5, size.y * a * 0.5, mid),
                Vec3::Y * a,
                [a * 90., 0., 90.],
                "舷侧".to_string(),
            ));
        }
    }
    let mut poses = vec![];
    if c.fit == Fit::Half && !mounts.fresh {
        for u in p
            .units
            .iter()
            .filter(|u| !u.locked && !u.main && u.enabled && u.camera == c.model)
        {
            let housing = Housing::unit(u);
            let dir = u.pose.dir();
            let mid = housing.a + dir * housing.length * 0.5;
            // Manually positioned units seed the half-embedded search only when the
            // midpoint is mounted on the shell. If a fixed light blocks the station,
            // try nearby transverse offsets and re-project every choice onto the mesh.
            if !hull.within(mid, 0.006) {
                continue;
            }
            if rules.exclusion(housing, gap).is_none()
                && installed
                    .iter()
                    .all(|(_, b)| !rules.conflict(*b, housing, gap))
            {
                poses.push((u.pose.clone(), u.label.clone(), true));
            } else {
                let optic = u.optic(s.zoom);
                'repair: for step in 1..=14 {
                    for axis in [optic.right, -optic.right, optic.up, -optic.up] {
                        let probe = mid + axis * (0.01 * step as f32) + dir * 0.04;
                        let Some((at, _)) = hull.pick(probe, -dir) else {
                            continue;
                        };
                        if probe.distance(at) > 0.08 {
                            continue;
                        }
                        let mut shifted = u.clone();
                        shifted.pose.xyz = ((at - dir * housing.length * 0.5) * 1000.)
                            .to_array()
                            .map(|x| (x * 10.).round() * 0.1);
                        let candidate = Housing::unit(&shifted);
                        if !hull.inside(candidate.end())
                            && rules.exclusion(candidate, gap).is_none()
                            && installed
                                .iter()
                                .all(|(_, b)| !rules.conflict(*b, candidate, gap))
                        {
                            poses.push((shifted.pose, format!("{}微调", u.label), true));
                            break 'repair;
                        }
                    }
                }
            }
        }
    }
    for (point, n, angles, label) in all {
        let probe = size.max_element() + 0.1;
        let from = point + n * probe;
        let dist = hull.distance(from, -n, probe * 2.);
        if dist >= probe * 2. {
            continue;
        }
        let mut pose = Pose {
            xyz: [0.; 3],
            angles,
        };
        let inset = c.fit.inset_mm(c.model.length) * 0.001;
        let rear = from - n * dist - pose.dir() * inset;
        pose.xyz = rear.to_array().map(|x| (x * 10000.).round() * 0.1);
        poses.push((pose, label, false))
    }
    for (pose, label, pref) in poses {
        let mut unit = Unit::new("", &label, pose);
        unit.camera = c.model.clone();
        let eye = unit.optic(s.zoom);
        let body = Housing::unit(&unit);
        if !mounts.faces[Mounts::face(&unit, robot, c.fit)]
            || hull.inside(eye.pos)
            || (unit.camera.optical_mm.is_some() && hull.inside(body.end()))
            || rules.exclusion(body, gap).is_some()
            || installed.iter().any(|(_, b)| rules.conflict(*b, body, gap))
        {
            continue;
        }
        if c.fit == Fit::Exposed {
            // Probe the base rim and the axis for collisions with the vessel.
            let hits = (0..12).any(|j| {
                let t = j as f32 * std::f32::consts::TAU / 12.;
                let p = body.a + body.radius * (eye.up * t.sin() + eye.right * t.cos());
                hull.inside(p) || hull.blocks(p, p + body.dir * body.length)
            });
            if hits || hull.inside(body.a) || hull.blocks(body.a, body.end()) {
                continue;
            }
        }
        if units.iter().any(|u: &Unit| {
            u.pose.angles == unit.pose.angles
                && u.pose.pos().distance_squared(unit.pose.pos()) < 1e-8
        }) {
            continue;
        }
        ensure!(units.len() < 320, "候选数量超出当前求解器容量");
        if pref {
            preferred.insert(units.len())
        }
        units.push(unit);
        bounds.push(body);
        eyes.push(eye);
    }
    let mut exclusions = vec![Bits::default(); units.len()];
    for (i, a) in bounds.iter().enumerate() {
        for (j, b) in bounds.iter().enumerate() {
            if rules.conflict(*a, *b, gap) {
                exclusions[i].insert(j)
            }
        }
    }
    Ok(Pool {
        base,
        units,
        bounds,
        eyes,
        exclusions,
        preferred,
        base_rig,
    })
}
impl Pool {
    fn template(&self, ids: &[usize]) -> Plan {
        let mut p = self.base.clone();
        for &k in ids {
            let mut u = self.units[k].clone();
            u.id = p.uid();
            p.units.push(u)
        }
        p.units.sort_by_key(|c| c.main);
        p.name = "联合优化".into();
        p
    }
    fn can_see(&self, j: usize, p: Vec3) -> bool {
        let c = self.eyes[j];
        c.project(p).is_some() && self.base_rig.blocker(c.pos, p, usize::MAX).is_none()
    }
    fn constraint(&self, p: Vec3) -> (Bits, bool) {
        let mut bits = Bits::default();
        for j in 0..self.units.len() {
            if self.can_see(j, p) {
                bits.insert(j)
            }
        }
        (bits, self.base_rig.count(p, 1) > 0)
    }
    fn covers(&self, ids: &[usize], p: Vec3, mask: Bits, fixed: bool) -> bool {
        let clear = |a: Vec3, skip: usize| {
            ids.iter()
                .all(|&j| j == skip || !self.bounds[j].blocks(a, p))
        };
        ids.iter()
            .any(|&i| mask.has(i) && clear(self.eyes[i].pos, i))
            || fixed
                && self.base_rig.eyes.iter().any(|(e, id)| {
                    e.project(p).is_some()
                        && self.base_rig.blocker(e.pos, p, *id).is_none()
                        && clear(e.pos, usize::MAX)
                })
    }
}
struct Search<'a> {
    pool: &'a Pool,
    rows: Vec<Bits>,
    checks: &'a [(Vec3, Bits, bool)],
    stop: &'a Flag,
    until: Instant,
    nodes: u64,
}
impl Search<'_> {
    fn find(
        &mut self,
        picked: Bits,
        mut free: Bits,
        ids: &mut Vec<usize>,
        left: usize,
    ) -> Result<bool> {
        self.nodes += 1;
        if self.nodes % 128 == 0 {
            cancelled(self.stop)?;
            ensure!(
                Instant::now() < self.until,
                "搜索时间已到，未证明最少台数。可缩小候选范围或调整目标。"
            )
        }
        let mut pivot = Bits::default();
        let mut few = 321;
        let mut pending = vec![];
        let mut disjoint = Bits::default();
        let mut need = 0;
        for &row in &self.rows {
            if !row.and(picked).empty() {
                continue;
            }
            let mask = row.and(free);
            if mask.empty() || left == 0 {
                return Ok(false);
            }
            if mask.and(disjoint).empty() {
                need += 1;
                if need > left {
                    return Ok(false);
                }
                disjoint = disjoint.or(mask)
            }
            if mask.count() < few {
                few = mask.count();
                pivot = mask;
            }
            pending.push(mask);
        }
        if pivot.empty() {
            for &(p, mask, fixed) in self.checks {
                if !self.pool.covers(ids, p, mask, fixed) {
                    pivot = mask.and(free);
                    if pivot.empty() || left == 0 {
                        return Ok(false);
                    }
                    break;
                }
            }
            if pivot.empty() {
                return Ok(true);
            }
        }
        let mut order = vec![];
        while let Some(i) = pivot.first() {
            let gain = pending.iter().filter(|m| m.has(i)).count();
            order.push((!self.pool.preferred.has(i), std::cmp::Reverse(gain), i));
        }
        order.sort_unstable();
        for (_, _, i) in order {
            let mut b = Bits::default();
            b.insert(i);
            free = free.without(b);
            ids.push(i);
            if self.find(
                picked.or(b),
                free.without(self.pool.exclusions[i]),
                ids,
                left - 1,
            )? {
                return Ok(true);
            }
            ids.pop();
        }
        Ok(false)
    }
}
fn surface_points(s: &Settings, size: Vec3, scale: usize) -> Vec<Vec3> {
    let mut points = vec![];
    for t in s.task.list() {
        for j in 0..=scale {
            for i in 0..=scale * 2 {
                points.push(t.point(
                    i as f32 / (2 * scale) as f32,
                    j as f32 / scale as f32,
                    s,
                    size,
                ))
            }
        }
    }
    points
}
fn gaps(r: &Rig, targets: &[Vec3], n: usize, stop: &Flag) -> Vec<Vec3> {
    if n == 1 {
        return targets
            .par_iter()
            .copied()
            .find_any(|&p| !stop.load(Ordering::Relaxed) && r.count(p, 1) == 0)
            .into_iter()
            .collect();
    }
    targets
        .par_iter()
        .copied()
        .filter(|&p| !stop.load(Ordering::Relaxed) && r.count(p, 1) == 0)
        .collect::<Vec<_>>()
        .into_iter()
        .take(n)
        .collect()
}
fn add_check(
    pool: &Pool,
    checks: &mut Vec<(Vec3, Bits, bool)>,
    set: &[Vec3],
    stop: &Flag,
) -> Result<()> {
    let add: Vec<_> = set
        .par_iter()
        .map(|&p| {
            if stop.load(Ordering::Relaxed) {
                return (p, Bits::default(), false);
            }
            let (b, fixed) = pool.constraint(p);
            (p, b, fixed)
        })
        .collect();
    cancelled(stop)?;
    if let Some((q, _, _)) = add.iter().find(|(_, b, f)| !*f && b.empty()) {
        bail!(
            "候选集中有目标点不可见：({:.0}, {:.0}, {:.0}) mm。请换镜头、调整目标或安装方式。",
            q.x * 1000.,
            q.y * 1000.,
            q.z * 1000.
        )
    }
    checks.extend(add);
    Ok(())
}

pub fn solve(
    hull: Arc<Bvh>,
    robot: &Robot,
    plan: &Plan,
    s: &Settings,
    c: &Constraints,
    stop: &Flag,
    progress: &dyn Fn(String),
) -> Result<Proposals> {
    progress("生成安装位姿与设备包络".into());
    let pool = pool(hull.clone(), robot, plan, s, c)?;
    let base_count = pool.base.count();
    let max = c
        .cap
        .saturating_sub(base_count)
        .min(MAX_CAM.saturating_sub(pool.base.units.len()))
        .min(pool.units.len());
    let mut free = Bits::default();
    for i in 0..pool.units.len() {
        free.insert(i)
    }
    let mut checks = vec![];
    let mut cfg = *s;
    cfg.task = c.target;
    let size = robot.scale();
    let near = grid(&hull, &cfg, size, stop)?;
    let rules = &plan.scenario.rules;
    let domain = crate::risk::Domain::new(&hull, s, &near, rules, stop)?;
    let mut targets = if c.target == Surface::Near {
        near.iter()
            .copied()
            .filter(|p| !pool.base_rig.occupied(*p))
            .collect()
    } else {
        surface_points(&cfg, size, 320)
    };
    ensure!(!targets.is_empty(), "没有有效的目标点");
    progress(format!("{} 个候选 · 计算投影与遮挡", pool.units.len()));
    if c.target == Surface::Near {
        for (i, h) in pool.bounds.iter().enumerate() {
            if targets.iter().any(|p| h.contains(*p)) {
                let mut b = Bits::default();
                b.insert(i);
                free = free.without(b);
            }
        }
        ensure!(
            !free.empty() || base_count > 0,
            "没有不占用目标水体的可选机位，可尝试内嵌安装。"
        );
        let sampled: Vec<_> = targets
            .iter()
            .copied()
            .step_by((targets.len() / 3000).max(1))
            .collect();
        add_check(&pool, &mut checks, &sampled, stop)?;
    } else {
        add_check(&pool, &mut checks, &surface_points(&cfg, size, 32), stop)?
    }
    if let Some(zone) = &domain.zone {
        let wet: Vec<_> = zone
            .iter()
            .copied()
            .filter(|p| !pool.base_rig.occupied(*p))
            .collect();
        ensure!(
            !wet.is_empty(),
            "作业区内没有可用水体，请调整位置、大小或离底高度"
        );
        if rules.zone_max == Some(0.) {
            progress(format!("将作业区 {} 个水体点加入硬约束", wet.len()));
            for (i, h) in pool.bounds.iter().enumerate() {
                cancelled(stop)?;
                if wet.iter().any(|p| h.contains(*p)) {
                    let mut b = Bits::default();
                    b.insert(i);
                    free = free.without(b);
                }
            }
            let sampled: Vec<_> = wet
                .iter()
                .copied()
                .step_by(wet.len().div_ceil(2000))
                .collect();
            add_check(&pool, &mut checks, &sampled, stop)?;
            targets.extend(wet);
        }
    }
    let until = Instant::now() + Duration::from_secs(18);
    let mut lo = 0;
    let mut ids = vec![];
    for round in 1..=32 {
        cancelled(stop)?;
        let mut unique = checks
            .iter()
            .filter_map(|&(_, m, fixed)| (!fixed).then_some(m))
            .collect::<Vec<_>>();
        unique.sort_unstable();
        unique.dedup();
        unique.sort_by_key(|a| a.count());
        let mut rows = vec![];
        for m in unique {
            if !rows.iter().any(|&r| m.and(r) == r) {
                rows.push(m)
            }
        }
        let mut search = Search {
            pool: &pool,
            rows,
            checks: &checks,
            stop,
            until,
            nodes: 0,
        };
        let mut found = false;
        let previous_lower_bound = lo;
        for k in previous_lower_bound..=max {
            progress(format!(
                "第 {round} 轮 · 尝试 {} 台，{} 个候选",
                k + base_count,
                pool.units.len()
            ));
            ids.clear();
            if search.find(Bits::default(), free, &mut ids, k)? {
                lo = k;
                found = true;
                break;
            }
        }
        ensure!(
            found,
            "当前候选集合与安装约束下，{} 台以内未找到覆盖所需目标的方案",
            base_count + max
        );
        let p = pool.template(&ids);
        let rig = Rig::new(hull.clone(), &p, s.full, s.zoom);
        progress(format!(
            "{} 台 · 复核 {} 个目标点",
            p.count(),
            targets.len()
        ));
        let holes = gaps(&rig, &targets, 96, stop);
        cancelled(stop)?;
        if holes.is_empty() {
            break;
        }
        ensure!(
            round < 32 && Instant::now() < until,
            "尚未完成全网格复核，请调整搜索条件"
        );
        add_check(&pool, &mut checks, &holes, stop)?;
    }
    let candidate = pool.template(&ids);
    let near_score = score_near(
        &Rig::new(hull.clone(), &candidate, s.full, s.zoom),
        &near,
        false,
    );
    let mut rows = vec![OptionRow {
        plan: candidate,
        near: near_score,
    }];
    let min = rows[0].plan.count();
    let tweak = Refine {
        pool: &pool,
        s,
        near: &near,
        targets: &targets,
        coarse: surface_points(&cfg, size, 20),
        free,
        stop,
    };
    if c.target != Surface::Near {
        progress(format!("{min} 台 · 对比同台数的候选位姿"));
        tweak.swap(&mut ids, &mut rows[0], 2)?;
    }
    let weighted = plan.scenario.weighted();
    if weighted {
        let rig = tweak.rig(&rows[0].plan);
        domain.enrich(&rig, &near, s, &mut rows[0].near, None, stop)?;
        tweak.polish(&mut ids, &mut rows[0], &domain)?;
    }
    let mut message = String::new();
    // Refine from the certified minimum. Keep at most one improving result per count.
    let max_extra = if c.target == Surface::Near && !weighted {
        0
    } else {
        max.saturating_sub(ids.len())
    };
    for _ in 0..max_extra {
        cancelled(stop)?;
        let row = rows.last().unwrap();
        if row.near.counts[0] == 0 && !weighted {
            break;
        }
        let r = Rig::new(hull.clone(), &row.plan, s.full, s.zoom);
        let holes: Vec<_> = if weighted {
            tweak.weights(&r, &domain)
        } else {
            near.par_iter()
                .copied()
                .filter(|p| !r.occupied(*p) && r.count(*p, 1) == 0)
                .map(|p| (p, 1usize))
                .collect()
        };
        if holes.is_empty() {
            break;
        }
        let mut can = free;
        for &k in &ids {
            can = can.without(pool.exclusions[k]);
        }
        let mut todo = vec![];
        while let Some(i) = can.first() {
            todo.push(i)
        }
        progress(format!("比较 {} 台的近场增益", row.plan.count() + 1));
        let shortlist: Vec<_> = todo
            .into_par_iter()
            .map(|i| {
                let score = holes
                    .iter()
                    .step_by(holes.len().div_ceil(3500).max(1))
                    .filter(|&&(pt, _)| {
                        pool.can_see(i, pt)
                            && ids
                                .iter()
                                .all(|&j| !pool.bounds[j].blocks(pool.eyes[i].pos, pt))
                    })
                    .map(|&(_, weight)| weight)
                    .sum::<usize>();
                (std::cmp::Reverse(score), i)
            })
            .collect();
        let mut ranked = shortlist;
        ranked.sort_unstable();
        let mut best = None;
        let mut rate = row.near.blind();
        let mut top = None;
        for (score, k) in ranked.into_iter().take(6) {
            if score.0 == 0 {
                break;
            }
            cancelled(stop)?;
            ids.push(k);
            let p = pool.template(&ids);
            ids.pop();
            let rig = Rig::new(hull.clone(), &p, s.full, s.zoom);
            if weighted {
                if !gaps(&rig, &targets, 1, stop).is_empty() {
                    continue;
                }
                let mut near_score = Score::default();
                domain.enrich(&rig, &near, s, &mut near_score, None, stop)?;
                let merit = plan.scenario.merit(&p, &near_score);
                if top.is_none_or(|m| merit < m) {
                    top = Some(merit);
                    best = Some((
                        k,
                        OptionRow {
                            plan: p,
                            near: near_score,
                        },
                    ));
                }
                continue;
            }
            let near_score = score_near(&rig, &near, false);
            if near_score.blind() < rate && gaps(&rig, &targets, 1, stop).is_empty() {
                rate = near_score.blind();
                best = Some((
                    k,
                    OptionRow {
                        plan: p,
                        near: near_score,
                    },
                ));
            }
        }
        if let Some((k, mut r)) = best {
            ids.push(k);
            progress(format!("{} 台 · 复核换位后的视场与盲区", r.plan.count()));
            if weighted {
                tweak.polish(&mut ids, &mut r, &domain)?
            } else {
                tweak.swap(&mut ids, &mut r, 2)?
            }
            rows.push(r)
        } else {
            message = "未找到能继续降低盲区并通过复核的增补位姿。".into();
            break;
        }
    }
    cancelled(stop)?;
    // Ranking swaps only needs geometric visibility. Store complete metrics for
    // finalists so that opening a proposal and reading its report agree.
    progress("核对候选的贴壳、作业区、补光及断流".into());
    for row in &mut rows {
        cancelled(stop)?;
        let rig = Rig::new(hull.clone(), &row.plan, s.full, s.zoom);
        if row.near.risk.is_none() {
            domain.enrich(&rig, &near, s, &mut row.near, None, stop)?;
        }
    }
    cancelled(stop)?;
    Ok(Proposals {
        rows,
        candidates: pool.units.len(),
        tested: targets.len(),
        min,
        message,
    })
}

// Local refinement only ranks swaps using subsamples. Before a swap can
// replace the preceding result it must improve the complete near-field score
// and pass every target point, with all mutual occlusions recomputed.
struct Refine<'a> {
    pool: &'a Pool,
    s: &'a Settings,
    near: &'a [Vec3],
    targets: &'a [Vec3],
    coarse: Vec<Vec3>,
    free: Bits,
    stop: &'a Flag,
}
impl Refine<'_> {
    fn rig(&self, plan: &Plan) -> Rig {
        Rig::new(
            self.pool.base_rig.hull.clone(),
            plan,
            self.s.full,
            self.s.zoom,
        )
    }
    fn swap(&self, ids: &mut [usize], row: &mut OptionRow, rounds: usize) -> Result<()> {
        let pool = self.pool;
        // An already valid manual plan can be a stronger seed than the previous
        // minimum with one camera appended. Use it only if mechanically admissible.
        if pool.preferred.and(self.free) == pool.preferred
            && pool.preferred.count() as usize == ids.len()
        {
            let mut pick = pool.preferred;
            let mut preferred = vec![];
            while let Some(i) = pick.first() {
                preferred.push(i);
            }
            if preferred
                .iter()
                .enumerate()
                .all(|(j, k)| preferred[..j].iter().all(|i| !pool.exclusions[*i].has(*k)))
            {
                let p = pool.template(&preferred);
                let r = self.rig(&p);
                let score = score_near(&r, self.near, false);
                if score.blind() < row.near.blind()
                    && gaps(&r, self.targets, 1, self.stop).is_empty()
                {
                    *row = OptionRow {
                        plan: p,
                        near: score,
                    };
                    ids.copy_from_slice(&preferred);
                }
            }
        }
        for _ in 0..rounds {
            cancelled(self.stop)?;
            let ranked: Vec<_> = (0..ids.len())
                .into_par_iter()
                .flat_map_iter(|j| {
                    let mut keep = ids.to_vec();
                    let old = keep.remove(j);
                    let mut choices = self.free;
                    for &k in &keep {
                        choices = choices.without(pool.exclusions[k]);
                    }
                    let rig = self.rig(&pool.template(&keep));
                    let missing = self
                        .coarse
                        .iter()
                        .copied()
                        .filter(|&p| rig.count(p, 1) == 0)
                        .collect::<Vec<_>>();
                    let stride = self.near.len().div_ceil(3059).max(1);
                    let holes = self
                        .near
                        .iter()
                        .step_by(stride)
                        .copied()
                        .filter(|&p| !rig.occupied(p) && rig.count(p, 1) == 0)
                        .collect::<Vec<_>>();
                    let sees = |i: usize, p: Vec3| {
                        let c = pool.eyes[i];
                        c.project(p).is_some() && rig.blocker(c.pos, p, usize::MAX).is_none()
                    };
                    let score = |i| holes.iter().filter(|&&p| sees(i, p)).count();
                    let before = score(old);
                    let mut shortlist = vec![];
                    while let Some(i) = choices.first() {
                        if self.stop.load(Ordering::Relaxed) {
                            break;
                        }
                        if i == old || !missing.iter().all(|&p| sees(i, p)) {
                            continue;
                        }
                        let after = score(i);
                        if after > before {
                            shortlist.push((std::cmp::Reverse(after - before), j, i));
                        }
                    }
                    shortlist.sort_unstable();
                    shortlist.truncate(3);
                    shortlist
                })
                .collect();
            let mut sorted = ranked;
            sorted.sort_unstable();
            let mut winner = None;
            for (_, j, i) in sorted.into_iter().take(8) {
                cancelled(self.stop)?;
                let mut attempt = ids.to_vec();
                attempt[j] = i;
                let p = pool.template(&attempt);
                let rig = self.rig(&p);
                if self.coarse.iter().any(|&pt| rig.count(pt, 1) == 0) {
                    continue;
                }
                let near = score_near(&rig, self.near, false);
                if near.blind() < row.near.blind()
                    && gaps(&rig, self.targets, 1, self.stop).is_empty()
                {
                    *row = OptionRow { plan: p, near };
                    winner = Some((j, i));
                }
            }
            if let Some((j, i)) = winner {
                ids[j] = i;
            } else {
                break;
            }
        }
        cancelled(self.stop)
    }
}

// When the operator requests reliability, multiple rays have engineering value.
// Rank swaps on water samples with the removed camera absent. A swap cannot
// replace a verified layout until every hard target and every score is recomputed.
impl Refine<'_> {
    fn weights(&self, rig: &Rig, area: &crate::risk::Domain) -> Vec<(Vec3, usize)> {
        let cfg = &self.pool.base.scenario;
        let rules = &cfg.rules;
        let reliability = cfg.goal >= 3 || rules.dual_min.is_some() || rules.worst_max.is_some();
        let mut points = vec![];
        let inc = self.near.len().div_ceil(1951).max(1);
        for i in (0..self.near.len()).step_by(inc) {
            let q = self.near[i];
            if rig.occupied(q) {
                continue;
            }
            let n = rig.count(q, 2);
            if n == 0 {
                let inner = if area.layer[i] == 0 {
                    if rules.inner_max.is_some() { 20 } else { 6 }
                } else {
                    0
                };
                let lit =
                    if self.s.lamp_on && (rules.light_min.is_some() || cfg.goal >= 3) && rig.lit(q)
                    {
                        if rules.light_min.is_some() { 12 } else { 1 }
                    } else {
                        0
                    };
                points.push((q, 10 + inner + lit));
            } else if n == 1 && reliability {
                points.push((
                    q,
                    if cfg.goal == 4 || rules.worst_max.is_some() {
                        10
                    } else {
                        5
                    },
                ));
            }
        }
        if let Some(z) = &area.zone {
            for &q in z.iter().step_by(z.len().div_ceil(977).max(1)) {
                if !rig.occupied(q) && rig.count(q, 1) == 0 {
                    points.push((q, if rules.zone_max.is_some() { 35 } else { 12 }));
                }
            }
        }
        points
    }
    fn polish(
        &self,
        ids: &mut [usize],
        row: &mut OptionRow,
        area: &crate::risk::Domain,
    ) -> Result<()> {
        let pool = self.pool;
        let cfg = &pool.base.scenario;
        let swaps: Vec<_> = (0..ids.len())
            .into_par_iter()
            .flat_map_iter(|j| {
                let mut remaining = ids.to_vec();
                let old = remaining.remove(j);
                let rig = self.rig(&pool.template(&remaining));
                let missing: Vec<_> = self
                    .coarse
                    .iter()
                    .copied()
                    .filter(|&pt| rig.count(pt, 1) == 0)
                    .collect();
                let mut free = self.free;
                for k in remaining {
                    free = free.without(pool.exclusions[k]);
                }
                let unmet = self.weights(&rig, area);
                let clear = |i: usize, p: Vec3| {
                    let c = pool.eyes[i];
                    c.project(p).is_some() && rig.blocker(c.pos, p, usize::MAX).is_none()
                };
                let worth = |i| {
                    unmet
                        .iter()
                        .filter_map(|&(p, w)| clear(i, p).then_some(w))
                        .sum::<usize>()
                };
                let prior = worth(old);
                let mut options = vec![];
                while let Some(k) = free.first() {
                    if self.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if k == old || !missing.iter().all(|&pt| clear(k, pt)) {
                        continue;
                    }
                    let val = worth(k);
                    if val > prior {
                        options.push((std::cmp::Reverse(val - prior), j, k))
                    }
                }
                options.sort_unstable();
                options.truncate(2);
                options
            })
            .collect();
        let mut ranked = swaps;
        ranked.sort_unstable();
        let mut winner = None;
        for (_, j, k) in ranked.into_iter().take(5) {
            cancelled(self.stop)?;
            let mut next = ids.to_vec();
            next[j] = k;
            let p = pool.template(&next);
            let rig = self.rig(&p);
            if self.coarse.iter().any(|&pt| rig.count(pt, 1) == 0)
                || !gaps(&rig, self.targets, 1, self.stop).is_empty()
            {
                continue;
            }
            let mut near = Score::default();
            area.enrich(&rig, self.near, self.s, &mut near, None, self.stop)?;
            if cfg.merit(&p, &near) < cfg.merit(&row.plan, &row.near) {
                *row = OptionRow { plan: p, near };
                winner = Some((j, k));
            }
        }
        if let Some((j, k)) = winner {
            ids[j] = k;
        }
        cancelled(self.stop)
    }
}
