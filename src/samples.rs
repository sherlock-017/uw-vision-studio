//! Generate the two reviewable studies with the desktop solver. The example
//! project retains both reference rigs, every verified row and the chosen preview.
use crate::{analysis::*, model::*, sim::*, solver::*, spatial::Bvh, store};
use anyhow::{Result, ensure};
use std::{fs, path::Path, sync::Arc};
/// Built from --examples. It is entirely self-contained, including the
/// verified proposals, and doesn't require writing a project on first run.
pub fn reference() -> Result<Project> {
    let raw = include_bytes!("../assets/initial.uwv");
    ensure!(
        &raw[0..4] == b"UWV1"
            && u64::from_le_bytes(raw[4..12].try_into()?) as usize == raw.len() - 12,
        "示例工程无效"
    );
    let p: Project = serde_json::from_slice(&raw[12..])?;
    p.validate()?;
    Ok(p)
}
pub fn generate(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    let mut p = Project::new("ARV 2500 · 环视布局示例".into(), Robot::default());
    let mesh = crate::mesh::read_hull(STD_MODEL, Some(p.robot.scale()))?;
    let hull = Arc::new(Bvh::new(&mesh));
    let mut summaries = vec![];
    let mut rows = vec![];
    let stop = Flag::default();
    for (i, task, prefix) in [(0, Surface::Wall, "A"), (1, Surface::All, "B")] {
        let lens = Camera::wide();
        let cfg = Scenario {
            settings: Settings {
                task,
                ..Default::default()
            },
            camera: lens.name.clone(),
            lens: Some(lens.clone()),
            cap: 12,
            ..Default::default()
        };
        p.plans[i].scenario = cfg.clone();
        let base = &p.plans[i];
        let c = Constraints {
            target: task,
            cap: cfg.cap,
            model: lens,
            fit: cfg.fit,
        };
        let assess_plan = |plan: &Plan| {
            assess(
                hull.clone(),
                plan,
                &cfg.settings,
                p.robot.scale(),
                &stop,
                &|_| {},
            )
        };
        let report = assess_plan(base)?;
        let results = solve(
            hull.clone(),
            &p.robot,
            base,
            &cfg.settings,
            &c,
            &stop,
            &|_| {},
        )?;
        let study = Study::from_result(&p.robot, base, &report, results);
        let idx = study.recommended(&cfg);
        let checked = study.best(&cfg);
        let st = &study.output;
        ensure!(checked.is_some(), "示例未达要求");
        let rec = idx.map_or(base, |k| &st.rows[k].plan);
        let descriptors = std::iter::once((base, &report.near, true))
            .chain(st.rows.iter().map(|r| (&r.plan, &r.near, false)));
        for (plan, score, original) in descriptors {
            let detail = assess_plan(plan)?;
            ensure!(detail.passes(task), "示例复核未通过");
            ensure!(original || detail.issues.is_empty(), "候选出现硬件冲突");
            ensure!(*score == detail.near, "近场复核与搜索不一致");
            let name = if original {
                format!("{prefix}-reference.csv")
            } else {
                format!("{prefix}-{:02}.csv", plan.count())
            };
            store::csv(plan, &dir.join(&name))?;
            rows.push(serde_json::json!({
                "group":prefix,"file":name,"name":plan.name,"original":original,"recommended":plan==rec,
                "surround_cameras":plan.count(),"main_cameras":plan.units.iter().filter(|u|u.main).count(),
                "lamps":plan.lamps.len(),"near":detail.near,"near_blind_pct":detail.near.blind()*100.,
                "issues":detail.issues,"maps":detail.maps.iter().map(|m|(&m.surface,&m.score)).collect::<Vec<_>>()
            }));
        }
        summaries.push(serde_json::json!({
            "group":prefix,"task":task,"constraints":cfg,"candidates":st.candidates,"tested":st.tested,
            "min":st.min,"recommended":rec.count(),"reason":st.message
        }));
        if i == 0 {
            p.preview = idx;
        } else if let Some(n) = idx {
            p.viewed.insert(i, n);
        }
        p.studies.insert(i, Arc::new(study));
    }
    p.activate(1);
    let mut db = store::Store::open_memory()?;
    p.validate()?;
    let asset = dir.join("ARV-2500.uwv");
    db.export(&p, &asset)?;
    ensure!(db.import(&asset)? == p, "示例重新导入失败");
    fs::write(
        dir.join("results.json"),
        serde_json::to_vec_pretty(&serde_json::json!({"solver":summaries,"layouts":rows}))?,
    )?;
    let mut sim = Simulation::new();
    sim.control().trace = (0..=48 * 60)
        .map(|i| Vehicle::route(i as f32 / 60.))
        .collect();
    sim.save_track(&dir.join("inspection-48s.json"))?;
    Ok(())
}
