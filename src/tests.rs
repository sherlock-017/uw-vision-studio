use crate::{analysis::*, mesh::*, model::*, sim::*, spatial::*, store::*};
use std::sync::Arc;
fn geo() -> Arc<Bvh> {
    let mesh = read_hull(STD_MODEL, None).unwrap();
    assert!(mesh.size().distance(Robot::default().scale()) < 0.00001);
    Arc::new(Bvh::new(&mesh))
}
#[test]
fn report_reference() {
    let h = geo();
    for all in [false, true] {
        for full in [false, true] {
            let p = Plan::preset(all);
            let settings = Settings {
                full,
                ..Default::default()
            };
            let r = assess(
                h.clone(),
                &p,
                &settings,
                Robot::default().scale(),
                &Flag::default(),
                &|_| {},
            )
            .unwrap();
            println!(
                "all={all} assembly={full}, near {:?}  issues {:?}",
                r.near.counts, r.issues
            );
            for m in &r.maps[0..3] {
                println!(
                    "  {:?}  {} holes  {:.4} multi  {:.4} lit",
                    m.surface,
                    m.score.counts[0],
                    m.score.multi(),
                    m.score.lit_weight / m.score.total_weight
                );
            }
            assert_eq!(r.blind_points.len(), r.near.counts[0]);
            assert!(r.blind_points.iter().all(|p| h.within(*p, settings.outer)));
            if full {
                assert_eq!(r.near.samples, if all { 45576 } else { 45596 });
                assert_eq!(r.near.counts[0], if all { 1991 } else { 13506 });
                assert_eq!(r.maps[0].score.counts[0], 0);
                if all {
                    assert_eq!(r.maps[1].score.counts[0] + r.maps[2].score.counts[0], 0)
                }
            }
            if !full {
                assert_eq!(r.near.samples, if all { 45588 } else { 45600 });
                assert_eq!(r.near.counts[0], if all { 1772 } else { 13482 });
                let wall = &r.maps[0].score;
                assert_eq!(wall.samples, 205761);
                assert_eq!(wall.counts[0], 0);
                assert!((wall.multi() - if all { 0.9469 } else { 0.8088 }).abs() < 0.0003);
                assert!((r.near.blind() - if all { 0.03887 } else { 0.29566 }).abs() < 0.0006);
                if all {
                    assert_eq!(r.maps[1].score.counts[0] + r.maps[2].score.counts[0], 0)
                }
            }
        }
    }
}
#[test]
fn quality_is_local_to_the_workstation() -> anyhow::Result<()> {
    let a = Store::open_memory()?;
    let b = Store::open_memory()?;
    assert_eq!(a.preferred_quality(), None);
    a.save_quality(2)?;
    assert_eq!(a.preferred_quality(), Some(2));
    assert!(a.save_quality(crate::gpu::QUALITY.len()).is_err());
    assert_eq!(a.preferred_quality(), Some(2));
    assert_eq!(b.preferred_quality(), None);
    Ok(())
}
#[test]
fn persistence() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("arv-test-{}", std::process::id()));
    let mut store = Store::open(&dir)?;
    let mut w = Workspace::default();
    w.projects[0].current = 1;
    let robot = store.add_model(STD_MODEL.to_vec(), "测试 GLB".into())?;
    w.project_mut().robot = robot;
    store.save(&w)?;
    let loaded = store.load()?;
    assert_eq!(loaded, w);
    let path = dir.join("test.arv");
    store.export(w.project(), &path)?;
    let mut other = Store::open(&dir.join("second"))?;
    let out = other.import(&path)?;
    assert_eq!(out.plans, w.project().plans);
    assert_eq!(out.robot.bytes(&other.assets)?, STD_MODEL);
    csv(out.plan(), &dir.join("parts.csv"))?;
    assert_eq!(
        std::fs::read_to_string(dir.join("parts.csv"))?
            .lines()
            .count(),
        26
    );
    Ok(())
}
#[test]
fn projection_and_occlusion() {
    let cam = Plan::preset(false).units[1].optic(1.);
    assert!(cam.forward.abs_diff_eq(bevy_math::Vec3::X, 0.001));
    let h = geo();
    assert!(h.inside(bevy_math::vec3(0.5, 0., 0.)));
    assert!(!h.inside(cam.pos));
    assert!(!h.blocks(cam.pos, cam.pos + cam.forward));
    assert!(h.blocks(cam.pos, -cam.pos));
    assert_eq!(cam.project(cam.pos + cam.forward), Some([0.5, 0.5]));
    assert!(
        cam.project(cam.pos + cam.forward + cam.right * 3.)
            .is_none()
    );
}
#[test]
fn trace() {
    let mut sim = Simulation::new();
    sim.control().axis.x = 1.;
    sim.control().recording = true;
    for _ in 0..60 {
        sim.step(1. / 60., false);
    }
    let pos = sim.pose.pos;
    assert!((pos.x - 0.8).abs() < 0.001);
    sim.reset(Mode::Replay);
    for _ in 0..60 {
        sim.step(1. / 60., false);
    }
    assert_eq!(sim.pose.pos, pos);
}

#[test]
fn native_solver() -> anyhow::Result<()> {
    use crate::solver::*;
    let p = Plan::preset(false);
    let robot = Robot::default();
    for target in [Surface::Wall, Surface::All] {
        let c = Constraints {
            cap: if target == Surface::Wall { 7 } else { 10 },
            fit: Fit::Half,
            target,
            model: Camera::wide(),
        };
        let s = Settings::default();
        let h = geo();
        let r = solve(h.clone(), &robot, &p, &s, &c, &Flag::default(), &|v| {
            println!("{v}")
        })?;
        println!(
            "{} candidates, {} points, min {} rows {:?}",
            r.candidates,
            r.tested,
            r.min,
            r.rows
                .iter()
                .map(|x| (x.plan.count(), x.near.blind()))
                .collect::<Vec<_>>()
        );
        assert!(!r.rows.is_empty());
        assert!(
            r.rows
                .windows(2)
                .all(|v| v[0].near.blind() > v[1].near.blind())
        );
        if target == Surface::Wall {
            let six = r
                .rows
                .iter()
                .find(|o| o.plan.count() == 6)
                .expect("6-camera option");
            assert!(six.near.blind() < 0.2963);
        }
        for row in &r.rows {
            assert!(row.plan.count() <= c.cap);
            let rr = Rig::new(h.clone(), &row.plan, true, 1.);
            assert!(row.plan.units.iter().any(|a| a.main && a.locked));
            for &t in target.list() {
                assert_eq!(
                    map(&rr, &s, robot.scale(), t, &Flag::default())?
                        .score
                        .counts[0],
                    0
                )
            }
        }
    }
    Ok(())
}

#[test]
fn joint_with_hardware_and_locks() -> anyhow::Result<()> {
    use crate::solver::*;
    let robot = Robot::default();
    let p = Plan::preset(true);
    let h = geo();
    let s = Settings {
        task: Surface::All,
        ..Default::default()
    };
    let mut c = Constraints {
        cap: 11,
        fit: Fit::Half,
        target: s.task,
        model: Camera::wide(),
    };
    let res = solve(h.clone(), &robot, &p, &s, &c, &Flag::default(), &|_| {})?;
    println!(
        "B: {} candidates / {} pts.  {:?}",
        res.candidates,
        res.tested,
        res.rows
            .iter()
            .map(|r| (r.plan.count(), r.near.blind()))
            .collect::<Vec<_>>()
    );
    assert!(!res.rows.is_empty());
    for opt in &res.rows {
        let rig = Rig::new(h.clone(), &opt.plan, true, 1.);
        assert!(rig.checks().is_empty());
        for &t in s.task.list() {
            assert_eq!(
                map(&rig, &s, robot.scale(), t, &Flag::default())?
                    .score
                    .counts[0],
                0
            );
        }
    }
    let mut locked = p.clone();
    locked.units[1].locked = true;
    locked.units[2].locked = true;
    c.cap = 1;
    assert!(
        solve(
            h.clone(),
            &robot,
            &locked,
            &s,
            &c,
            &Flag::default(),
            &|_| {}
        )
        .is_err()
    );
    let cancel = Flag::default();
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(solve(h, &robot, &p, &s, &c, &cancel, &|_| {}).is_err());
    Ok(())
}

#[test]
fn exported_trace_and_seek() -> anyhow::Result<()> {
    let mut a = Simulation::new();
    a.reset(Mode::Route);
    a.seek(13.);
    a.record();
    for _ in 0..120 {
        a.step(1. / 60., false);
    }
    a.record();
    let dir = std::env::temp_dir().join(format!("arv-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("record.json");
    a.save_track(&path)?;
    let mut b = Simulation::new();
    b.load_track(&path)?;
    assert!(!b.clock().playing);
    assert_eq!(b.pose.pos, Vehicle::route(13.).pos);
    b.seek(2.);
    assert_eq!(b.pose.pos, a.pose.pos);
    b.seek(0.5);
    assert_eq!(b.pose.pos, a.clock().trace[30].pos);
    Ok(())
}
#[test]
fn frame_contract() {
    use crate::video::*;
    let c = Plan::preset(false).units.remove(0);
    let req = Request {
        unit: &c,
        layer: 0,
        pts_us: 123000,
        width: 3,
        height: 2,
    };
    let mut data = ColorFrame {
        rgba: &[255; 24],
        width: 3,
        height: 2,
        pts_us: 123000,
        id: &c.id,
    };
    assert!(data.matches(&req));
    data.pts_us = 101000;
    assert!(!data.matches(&req));
    data.pts_us = 123000;
    data.id = "broken";
    assert!(!data.matches(&req));
    data.id = &c.id;
    data.rgba = &[0; 20];
    assert!(!data.matches(&req));
}
#[test]
fn mesh_pick() {
    let h = geo();
    let eye = bevy_math::vec3(0.5, -2., -0.06);
    let (hit, n) = h.pick(eye, bevy_math::Vec3::Y).unwrap();
    assert!((hit.y + 0.4).abs() < 0.01);
    assert!(n.y < -0.95);
    assert!(h.pick(eye, -bevy_math::Vec3::Y).is_none());
}

#[test]
fn calibrated_round_trip() -> anyhow::Result<()> {
    let mut c = Plan::preset(true).units.remove(2);
    let mut cal = Calibration {
        width: 3840,
        height: 2160,
        fx: 1600.,
        fy: 1580.,
        cx: 1950.,
        cy: 1040.,
        k: [0.03, 0.001, 0., 0.],
    };
    cal.validate(3840, 2160)?;
    c.camera.calibration = Some(cal.clone());
    let eye = c.optic(1.);
    for x in [-0.95, -0.7, 0., 0.2, 0.97] {
        for y in [-0.9, -0.5, 0., 0.3, 0.9] {
            let ray = eye.edge(x, y);
            let [a, b] = eye.project(eye.pos + ray * 1.5).expect("valid ray");
            assert!((a - 0.5 - 0.5 * x).abs() < 0.00001 && (b - 0.5 + 0.5 * y).abs() < 0.00001);
        }
    }
    assert!(cal.validate(1920, 1080).is_err());
    cal.k[0] = -1.;
    assert!(cal.validate(3840, 2160).is_err());
    Ok(())
}

#[test]
fn projection_center_does_not_shorten_camera() -> anyhow::Result<()> {
    let mut w = Workspace::default();
    let p = w.plan_mut();
    let old = p.units[1].clone();
    let original = old.optic(1.);
    let render = equipment(p);
    assert!(original.pos.distance(old.window_center()) < 1e-6);
    p.units[1].camera.optical_mm = Some(125.);
    let measured = &p.units[1];
    let shift = original.pos - measured.optic(1.).pos;
    assert!(shift.distance(original.forward * 0.030) < 1e-6);
    assert_eq!(old.window_center(), measured.window_center());
    assert_eq!(Housing::unit(&old).end(), Housing::unit(measured).end());
    let new_render = equipment(p);
    assert_eq!(render.v.len(), new_render.v.len());
    assert!(render.v.iter().zip(&new_render.v).all(|(a, b)| a.p == b.p));
    w.validate()?;
    let mut memory = Store::open_memory()?;
    memory.save(&w)?;
    assert_eq!(memory.load()?, w);
    w.plan_mut().units[1].camera.optical_mm = Some(190.);
    assert!(w.validate().is_err());
    Ok(())
}

#[test]
fn empty_section_does_not_claim_coverage() {
    let mut sc = Score::default();
    assert_eq!(crate::analysis_ui::coverage_label(&sc), "—");
    sc.record(1, false, 1., bevy_math::Vec3::X);
    assert_eq!(crate::analysis_ui::coverage_label(&sc), "100%");
    sc.record(0, false, 0., bevy_math::Vec3::Y);
    assert_ne!(crate::analysis_ui::coverage_label(&sc), "100%");
}

#[test]
fn fresh_design() -> anyhow::Result<()> {
    use crate::{app::Page, solver::*, workflow::*};
    let st = Workspace::default();
    let mut setup = Setup::new(&st, Purpose::Project, Page::Project, Orbit::new(0., 0., 4.));
    setup.step = 2;
    for target in [Surface::All, Surface::Wall] {
        setup.scenario.settings.task = target;
        let base = setup.plan(st.plan());
        assert_eq!(base.count(), 0);
        assert_eq!(base.units.len(), 1);
        let constraints = Constraints {
            cap: setup.scenario.cap,
            fit: Fit::Half,
            target,
            model: setup.lens.clone(),
        };
        let mut results = solve(
            geo(),
            &setup.robot,
            &base,
            &base.scenario.settings,
            &constraints,
            &Flag::default(),
            &|_| {},
        )?;
        for r in &mut results.rows {
            r.plan.scenario = base.scenario.clone();
        }
        let mut pr = Project::single("初次设计".into(), setup.robot.clone(), base.clone());
        let near = Score {
            samples: 1,
            counts: [1, 0, 0, 0],
            ..Default::default()
        };
        let study = Study {
            source: base.clone(),
            base_near: near,
            base_pass: false,
            output: results,
        };
        println!(
            "Fresh {target:?} rows {:?} pick {:?}",
            study
                .output
                .rows
                .iter()
                .map(|r| (r.plan.count(), r.near.blind()))
                .collect::<Vec<_>>(),
            study.best(&base.scenario)
        );
        assert!(!study.output.rows.is_empty());
        let choose = study.best(&base.scenario).unwrap_or(0);
        let selected = study.output.rows[choose].plan.clone();
        pr.studies.insert(0, Arc::new(study));
        pr.preview = Some(choose);
        pr.validate()?;
        assert_eq!(pr.plan(), &selected);
        let mut store = Store::open_memory()?;
        let root = std::env::temp_dir().join(format!("uw-design-{}", std::process::id()));
        std::fs::create_dir_all(&root)?;
        let path = root.join("新建方案.uwv");
        store.export(&pr, &path)?;
        let mut loaded = store.import(&path)?;
        assert_eq!(loaded.plan(), &selected);
        loaded.accept()?;
        assert_eq!(loaded.plans.len(), 2);
        assert_eq!(loaded.plans[0], base);
        assert_eq!(loaded.plan().units, selected.units);
        loaded.activate(0);
        assert_eq!(loaded.selection(), Some(choose));
        assert_eq!(loaded.plan(), &selected);
        assert!(loaded.study().is_some());
        loaded.plan_mut().scenario.tolerance = 11.5;
        loaded.drop_stale();
        assert!(loaded.study().is_some());
        loaded.plan_mut().units[0].pose.xyz[1] += 1.;
        loaded.drop_stale();
        assert!(loaded.study().is_none());
    }
    Ok(())
}
#[test]
fn import_legacy_once() -> anyhow::Result<()> {
    let base = std::env::temp_dir().join(format!(
        "uw-migrate-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let mut old = Store::open(&base.join("old"))?;
    let mut data = Workspace::default();
    data.project_mut().robot = old.add_model(STD_MODEL.to_vec(), "试验机体".into())?;
    old.save(&data)?;
    let mut current = Store::open(&base.join("new"))?;
    let source = base.join("old/studio.sqlite3");
    assert!(current.migrate_previous(&source)?);
    assert_eq!(current.load()?, data);
    assert_eq!(data.project().robot.bytes(&current.assets)?, STD_MODEL);
    data.project_mut().name = "原文件仍保留".into();
    old.save(&data)?;
    assert!(!current.migrate_previous(&source)?);
    assert_ne!(current.load()?.project().name, old.load()?.project().name);
    Ok(())
}
#[test]
fn fixed_dark_theme_in_light_windows() {
    let ctx = egui::Context::default();
    crate::theme::setup(&ctx);
    for pref in [egui::Theme::Light, egui::Theme::Dark, egui::Theme::Light] {
        let raw = egui::RawInput {
            system_theme: Some(pref),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            let style = ctx.style();
            assert!(style.visuals.dark_mode);
            assert_eq!(style.visuals.widgets.inactive.bg_fill, crate::theme::RAISED);
            assert_eq!(style.visuals.extreme_bg_color, crate::theme::BG);
        });
    }
}

#[test]
fn lens_contributions_match_full_maps() -> anyhow::Result<()> {
    let mut p = Plan::preset(true);
    let muted = p.units[1].id.clone();
    p.units[1].enabled = false;
    let report = assess(
        geo(),
        &p,
        &Settings::default(),
        Robot::default().scale(),
        &Flag::default(),
        &|_| {},
    )?;
    assert_eq!(report.rig.eyes.len(), p.count());
    assert_eq!(report.rig.eye_index("M01"), None);
    assert_eq!(report.rig.eye_index(&muted), None);
    assert_eq!(report.rig.eye_index(&p.units[2].id), Some(1));
    assert!(report.rig.bodies.iter().any(|b| b.0 == muted));
    for m in &report.maps {
        assert_eq!(m.eyes.len(), p.count());
        assert_eq!(
            m.eyes.iter().map(|stat| stat.exclusive).sum::<usize>(),
            m.score.counts[1]
        );
        let solo_weight = m.eyes.iter().map(|s| s.exclusive_weight).sum::<f64>();
        assert!((solo_weight - (m.score.visible_weight - m.score.multi_weight)).abs() < 1e-5);
        for (&color, &mask) in m.pixels.iter().zip(&m.visibility) {
            let n = color & 7;
            if n <= 3 {
                assert_eq!(n, mask.count_ones().min(3) as u8);
            } else {
                assert_eq!(mask, 0);
            }
        }
        for (k, contribution) in m.eyes.iter().enumerate() {
            let bit = 1_u32 << k;
            assert_eq!(
                m.visibility.iter().filter(|v| **v & bit != 0).count(),
                contribution.visible
            );
            assert_eq!(
                m.visibility.iter().filter(|v| **v == bit).count(),
                contribution.exclusive
            );
        }
    }
    assert_eq!(
        report.near_eyes.iter().map(|s| s.exclusive).sum::<usize>(),
        report.near.counts[1]
    );
    assert_eq!(report.blind_points.len(), report.near.counts[0]);
    assert_eq!(report.lost_near(&p, 1 << 2), report.near_eyes[1].exclusive);
    assert_eq!(report.lost_near(&p, 1 << 1), 0);
    assert_eq!(
        report.lost_near(&p, 1 << p.units.iter().position(|u| u.main).unwrap()),
        0
    );
    assert_eq!(
        report.lost_near(&p, u32::MAX),
        report.near.samples - report.near.counts[0]
    );
    let lost = report.lost_near(&p, 5);
    let mut reduced = p.clone();
    reduced.units[0].enabled = false;
    reduced.units[2].enabled = false;
    let reduced = assess(
        geo(),
        &reduced,
        &Settings::default(),
        Robot::default().scale(),
        &Flag::default(),
        &|_| {},
    )?;
    assert_eq!(reduced.near.samples, report.near.samples);
    assert_eq!(reduced.near.counts[0], report.near.counts[0] + lost);
    for (idx, pts) in report.solo_points.iter().enumerate() {
        assert_eq!(pts.len(), report.near_eyes[idx].exclusive);
        assert!(
            pts.iter()
                .all(|&p| report.rig.visible_eyes(p) == (1_u32 << idx))
        );
    }
    Ok(())
}

#[test]
fn last_lens_of_32_is_counted() {
    let mut p = Plan::preset(false);
    p.lamps.clear();
    p.units = (0..32)
        .map(|k| {
            let pose = if k == 31 {
                Pose::new(1300., 0., 0., 0., 0.)
            } else {
                Pose::new(-1300., k as f32 * 130., 0., 180., 0.)
            };
            Unit::new(&format!("C{k}"), "通道", pose)
        })
        .collect();
    let r = Rig::new(geo(), &p, true, 1.);
    let q = bevy_math::Vec3::new(3., 0., 0.);
    assert_eq!(r.visible_eyes(q), 1_u32 << 31);
    assert_eq!(r.count(q, 32), 1);
}

#[test]
fn restrict_mount_faces_and_require_clearance() -> anyhow::Result<()> {
    use crate::solver::*;
    let h = geo();
    let robot = Robot::default();
    let mut p = Plan::preset(false);
    p.units.retain(|u| u.main);
    let s = Settings {
        task: Surface::Wall,
        full: false,
        ..Default::default()
    };
    let c = Constraints {
        target: s.task,
        fit: Fit::Half,
        model: Camera::wide(),
        cap: 8,
    };
    let stop = Flag::default();
    p.scenario.mounts.faces = [false; 6];
    assert!(solve(h.clone(), &robot, &p, &s, &c, &stop, &|_| {}).is_err());
    p.scenario.mounts.faces = [true, true, true, true, false, false];
    p.scenario.mounts.clearance_mm = 3.;
    let res = solve(h.clone(), &robot, &p, &s, &c, &stop, &|_| {})?;
    assert!(!res.rows.is_empty());
    for row in res.rows {
        for u in row.plan.units.iter().filter(|u| !u.main) {
            assert!(Mounts::face(u, &robot, c.fit) < 4);
        }
        let physical = Rig::new(h.clone(), &row.plan, true, 1.);
        assert!(physical.check_gaps(3.).is_empty());
        let report = assess(h.clone(), &row.plan, &s, robot.scale(), &stop, &|_| {})?;
        assert_eq!(row.near, report.near);
    }
    Ok(())
}

#[test]
fn lighting_participation_uses_active_units_and_real_occlusion() -> anyhow::Result<()> {
    let mut p = Plan::preset(true);
    p.units[1].enabled = false;
    p.lamps[0].power = 0.;
    let h = geo();
    let cfg = Settings::default();
    let stop = Flag::default();
    let report = assess(
        h.clone(),
        &p,
        &cfg,
        Robot::default().scale(),
        &stop,
        &|_| {},
    )?;
    let rig = &report.rig;
    let samples = grid(&h, &cfg, Robot::default().scale(), &stop)?;
    let mut lit = 0;
    let mut only = 0;
    for q in samples.into_iter().filter(|q| !rig.occupied(*q)) {
        let mask = rig.light_mask(q);
        assert_eq!(mask != 0, rig.lit(q));
        assert_eq!(mask & 1, 0);
        lit += usize::from(mask != 0);
        only += usize::from(mask.is_power_of_two());
    }
    assert_eq!(report.near.illumination, lit);
    assert!(lit > 0 && only > 0);
    assert_eq!(report.near_lamps.len(), p.lamps.len());
    assert_eq!(report.near_lamps[0].reached, 0);
    assert_eq!(
        report.near_lamps.iter().map(|l| l.exclusive).sum::<usize>(),
        only
    );
    for (i, l) in report.near_lamps.iter().enumerate() {
        assert_eq!(l.by_eye.len(), p.count());
        assert_eq!(l.exclusive_points.len(), l.exclusive);
        assert!(
            l.exclusive_points
                .iter()
                .all(|&q| rig.light_mask(q) == 1_u32 << i)
        );
        assert!(l.also_visible <= l.reached);
        assert_eq!(l.most_overlap().is_some(), l.also_visible > 0);
        if let Some(k) = l.most_overlap() {
            assert_eq!(l.by_eye[k], *l.by_eye.iter().max().unwrap());
        }
    }
    Ok(())
}

#[test]
fn reviewed_example_preserves_proposals_when_reopening_and_removing() -> anyhow::Result<()> {
    let mut p = crate::samples::reference()?;
    assert_eq!(p.current, 1);
    assert_eq!(p.plan().count(), 9);
    assert_eq!(p.study().unwrap().output.min, 8);
    assert_eq!(p.viewed_row(0).unwrap().plan.count(), 8);
    let reviewed = p.plan().clone();
    p.accept()?;
    assert_eq!(p.plans.len(), 3);
    assert_eq!(p.viewed_row(1).unwrap().plan, reviewed);
    p.remove(0);
    assert_eq!(p.viewed_row(0).unwrap().plan, reviewed);
    p.remove(1);
    assert_eq!(p.plan(), &reviewed);
    p.validate()?;
    let mut source = p.base().clone();
    source.units[0].pose.xyz[1] += 2.;
    assert!(!p.study().unwrap().matches(&source));
    Ok(())
}

#[test]
fn matching_candidates_uses_geometry_with_nonunique_labels() {
    let mut p = Plan::preset(false);
    let target = p.units[4].clone();
    for u in &mut p.units {
        u.label = target.label.clone();
    }
    assert_eq!(crate::workflow::corresponding(&target, &p), Some(4));
    p.units.swap(2, 4);
    assert_eq!(crate::workflow::corresponding(&target, &p), Some(2));
    p.units.retain(|c| c.main);
    assert_eq!(crate::workflow::corresponding(&target, &p), None);
}

#[test]
fn fixed_conflicts_cannot_generate_a_recommendation() {
    use crate::solver::*;
    let mut p = Plan::preset(true);
    p.lamps[0].pose = p.lamps[1].pose.clone();
    let target = Surface::All;
    let c = Constraints {
        target,
        cap: 10,
        fit: Fit::Half,
        model: Camera::wide(),
    };
    let err = solve(
        geo(),
        &Robot::default(),
        &p,
        &p.scenario.settings,
        &c,
        &Flag::default(),
        &|_| {},
    )
    .unwrap_err();
    assert!(err.to_string().contains("固定设备"));
}

#[test]
fn actual_mesh_drag_follows_all_three_anchor_types() {
    use crate::solver::Fit;
    let robot = Robot::default();
    let h = geo();
    let eye = bevy_math::Vec3::new(0.1, 1.65, -0.015);
    let (at, _) = h.pick(eye, -bevy_math::Vec3::Y).unwrap();
    for fit in [Fit::Half, Fit::Exposed, Fit::Flush] {
        let mut c = Unit::new("C01", "左舷", Pose::new(0., 0., 0., 90., 0.));
        c.pose.xyz = (at * 1000. - c.pose.dir() * fit.inset_mm(c.camera.length)).to_array();
        for _ in 0..20 {
            let movement = bevy_math::Vec3::new(26., 2., -2.);
            c.pose.xyz = crate::editor::slide_on_hull(&h, &robot, &c, fit, movement, eye).unwrap();
            assert!(h.within(Mounts::contact_mm(&c, fit) * 0.001, 0.0002));
        }
        assert!(c.pose.xyz[0] > 560.);
        assert!(
            crate::editor::slide_on_hull(&h, &robot, &c, fit, bevy_math::Vec3::X * 4000., eye)
                .is_none()
        );
    }
}

#[test]
fn common_water_and_change_inspection() -> anyhow::Result<()> {
    use crate::delta::*;
    let h = geo();
    let project = crate::samples::reference()?;
    let rows = &project.study().unwrap().output.rows;
    let cfg = project.base().scenario.settings;
    let size = project.robot.scale();
    let evaluate = |k: usize| {
        assess(
            h.clone(),
            &rows[k].plan,
            &cfg,
            size,
            &Flag::default(),
            &|_| {},
        )
    };
    let a = evaluate(0)?;
    let b = evaluate(1)?;
    assert_eq!([rows[0].plan.count(), rows[1].plan.count()], [8, 9]);
    let f = Field::new([&a, &b], Surface::Near, Measure::Seen, size, cfg);
    let mut common = 0usize;
    let mut gains = 0usize;
    let mut losses = 0usize;
    let mut distinct = 0usize;
    let cells = grid(&h, &cfg, size, &Flag::default())?;
    for q in cells {
        let index = a.volume.grid.index(q);
        assert!(f.point(index).distance(q) < 0.0000001);
        let occupied = [a.rig.occupied(q), b.rig.occupied(q)];
        let code = [&a, &b].map(|r| {
            if r.rig.occupied(q) {
                return 4;
            }
            r.rig.count(q, 3) as u8 + u8::from(r.rig.lit(q)) * 8
        });
        assert_eq!(f.pair(index), code);
        if occupied.iter().any(|&x| x) {
            distinct += usize::from(occupied[0] != occupied[1]);
            assert_eq!(f.change(index), Change::Excluded);
        } else {
            common += 1;
            gains += usize::from(code[0] & 3 == 0 && code[1] & 3 != 0);
            losses += usize::from(code[0] & 3 != 0 && code[1] & 3 == 0);
        }
    }
    let sum = Distribution::compute(&f);
    assert!(gains > losses && losses > 0 && distinct > 0);
    assert_eq!(
        (
            sum.total.total(),
            sum.total.gains,
            sum.total.losses,
            sum.total.distinct
        ),
        (common, gains, losses, distinct)
    );
    assert_eq!(a.near.samples + b.near.samples, common * 2 + distinct);
    for surface in SURFACES {
        for m in Measure::ALL {
            let fw = Field::new([&a, &b], surface, m, size, cfg);
            let bw = Field::new([&b, &a], surface, m, size, cfg);
            let s = Distribution::compute(&fw);
            let t = Distribution::compute(&bw);
            assert_eq!(s.total.gains, t.total.losses);
            assert_eq!(s.total.losses, t.total.gains);
            assert_eq!(s.total.total(), t.total.total());
            let z = fw.nearest_z(-0.06);
            for (tag, n) in [
                (Change::Gain, s.total.gains),
                (Change::Loss, s.total.losses),
            ] {
                let probe = s.representative(&fw, tag, z);
                assert_eq!(probe.is_some(), n > 0);
                if let Some(i) = probe {
                    assert_eq!(fw.change(i), tag);
                    for (k, r) in fw.reps.iter().enumerate() {
                        let q = fw.point(i);
                        assert_eq!(
                            fw.pair(i)[k] & 3,
                            r.rig.visible_eyes(q).count_ones().min(3) as u8
                        );
                        assert_eq!(fw.pair(i)[k] & 8 != 0, r.rig.light_mask(q) != 0);
                    }
                }
            }
            if surface == Surface::Near {
                println!("B8 -> B9 {m:?}: {:?}, common {}", s.total, s.total.total());
            }
        }
    }
    Ok(())
}

#[test]
fn masks_layers_and_faults_are_consistent() -> anyhow::Result<()> {
    let p = Plan::preset(true);
    let s = Settings::default();
    let r = assess(
        geo(),
        &p,
        &s,
        Robot::default().scale(),
        &Flag::default(),
        &|_| {},
    )?;
    let a = r.near.risk.as_ref().unwrap();
    assert!(a.valid(&r.near, &p));
    assert_eq!(a.outage.len(), 10);
    assert_eq!(
        a.layers.iter().map(|b| b.joint).sum::<usize>(),
        r.near.both_weight as usize
    );
    for (i, row) in a.outage.iter().enumerate() {
        assert_eq!(row.lost, r.near_eyes[i].exclusive);
        assert_eq!(row.seen, r.near_eyes[i].visible);
        for j in 0..a.outage.len() {
            if i == j {
                continue;
            }
            let two = (1u32 << i) | (1u32 << j);
            assert_eq!(
                a.pairs[i * a.outage.len() + j],
                r.near_masks.iter().filter(|&&b| b & two == two).count()
            );
        }
    }
    let mut cfg = Scenario {
        goal: 4,
        tolerance: 100.,
        ..Default::default()
    };
    cfg.rules.worst_max = Some(0.);
    assert!(cfg.rejection(&p, &r.near).unwrap().contains("单路"));
    cfg.rules.worst_max = Some(a.outage_pct(&r.near));
    assert_eq!(cfg.rejection(&p, &r.near), None);
    let mut bad = a.clone();
    bad.pairs.pop();
    assert!(!bad.valid(&r.near, &p));
    Ok(())
}
#[test]
fn explicit_work_volume_requires_water_and_full_check() -> anyhow::Result<()> {
    use crate::{risk::Region, solver::*};
    let h = geo();
    let robot = Robot::default();
    let mut p = Plan::preset(false);
    let s = Settings {
        task: Surface::Wall,
        pitch: 0.1,
        ..Default::default()
    };
    let c = Constraints {
        cap: 7,
        fit: Fit::Half,
        target: s.task,
        model: Camera::wide(),
    };
    let run = |p: &Plan| solve(h.clone(), &robot, p, &s, &c, &Flag::default(), &|_| {});
    let mut z = Region {
        center: [0., 0., -1500.],
        size: [200., 200., 200.],
    };
    p.scenario.rules.zone = Some(z);
    p.scenario.rules.zone_max = Some(0.);
    assert!(run(&p).unwrap_err().to_string().contains("作业区"));
    z.center = [-1800., 0., -60.];
    p.scenario.rules.zone = Some(z);
    let result = run(&p)?;
    assert_eq!(result.tested, 321 * 641 + 8);
    for cand in result.rows {
        let b = cand.near.risk.as_ref().unwrap().zone.as_ref().unwrap();
        assert_eq!((b.n, b.blind), (8, 0));
    }
    Ok(())
}
