//! End-to-end stream checks on real decoded frames; the CLI writes no source URLs.
use crate::{
    decoder::*, gpu::*, mesh::read_hull, model::*, record::*, sim::*, store::Store, verify,
};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};
fn setup(dir: &Path, qid: usize) -> Result<(Project, Gpu, Store, View)> {
    fs::create_dir_all(dir)?;
    let p = crate::samples::reference()?;
    let hull = read_hull(STD_MODEL, Some(p.robot.scale()))?;
    let (_, d, q) = verify::device()?;
    let gpu = Gpu::new(d, q, &p, &hull, qid);
    Ok((
        p,
        gpu,
        Store::open_memory()?,
        View {
            stitch: Stitch::Bowl,
            ..Default::default()
        },
    ))
}
pub fn example(dir: &Path, q: usize, frames: usize) -> Result<()> {
    ensure!((1..=1800).contains(&frames), "示例帧数应在 1 到 1800 之间");
    let (p, mut g, store, view) = setup(dir, q)?;
    let rate = QUALITY[q].3;
    let mut rec = Recorder::new(dir, &store, &g, &p, rate, "仿真", None)?;
    for n in 0..frames {
        let pts = (n as u64 * 1000000 + rate as u64 / 2) / rate as u64;
        let t = pts as f32 * 1e-6;
        let pose = Vehicle::route(t);
        let ocean = Ocean::default();
        g.render(Inputs {
            project: &p,
            craft: pose,
            time: t,
            ocean,
            view: &view,
            output: Output::Monitor,
        });
        rec.drain()?;
        ensure!(
            rec.capture(&g, Row::new(pts, t, p.plan(), pose, ocean, &view))?,
            "样本生成丢帧"
        );
    }
    rec.finish()?;
    let mut play = Replay::open(&rec.dir.join(FILE))?;
    ensure!(
        play.rows.len() == frames && play.same_ids(p.plan()),
        "样本回放失败"
    );
    verify_archive(&mut play, &mut g, &p)?;
    fs::write(
        dir.join("take.txt"),
        rec.dir.file_name().unwrap().to_string_lossy().as_bytes(),
    )?;
    Ok(())
}
fn verify_archive(play: &mut Replay, g: &mut Gpu, p: &Project) -> Result<()> {
    play.playing = false;
    let row = play.row().clone();
    let mut view = row.view;
    view.signal_loss = row.mask;
    let input = Inputs {
        project: p,
        craft: row.pose,
        time: row.t_us as f32 * 1e-6,
        ocean: row.ocean,
        view: &view,
        output: Output::Monitor,
    };
    let active = g.render_video(input, play)?;
    ensure!(
        active
            .iter()
            .copied()
            .eq(row.camera_pts.iter().map(Option::is_some)),
        "原图有效位回放不一致"
    );
    let dir = play.path().parent().unwrap().to_owned();
    let actual = verify::read(&g.d, &g.q, &g.views.tex, 2)?;
    let expected =
        crate::video::load_image(&dir.join("fusion/00000000.png"), g.views.w, g.views.h)?;
    ensure!(actual == expected, "融合画面与原录制不同");
    let planes = read_sensors(g, active.len(), row.mask)?;
    for (i, bytes) in planes {
        let expected = crate::video::load_image(
            &dir.join(format!("sensor-{:02}/00000000.png", i + 1)),
            g.streams.w,
            g.streams.h,
        )?;
        ensure!(bytes == expected, "第 {} 路回读与原录制不同", i + 1);
    }
    let end = play.rows.last().unwrap().t_us;
    play.seek(end);
    let now = Instant::now();
    while play.pending() && now.elapsed() < Duration::from_secs(10) {
        play.advance(false);
        thread::sleep(Duration::from_millis(5));
    }
    ensure!(
        play.error.is_none() && !play.pending() && play.row().t_us == end,
        "跳转录像末帧失败"
    );
    Ok(())
}
pub struct CheckOptions {
    pub backend: usize,
    pub channels: usize,
    pub reconnect: bool,
    pub seconds: u32,
    pub tolerance_ms: u64,
}
pub fn check(dir: &Path, q: usize, input: &str, opts: CheckOptions) -> Result<()> {
    let CheckOptions {
        backend,
        channels,
        reconnect,
        seconds,
        tolerance_ms,
    } = opts;
    let (p, mut g, mut store, mut view) = setup(dir, q)?;
    let plan = p.plan();
    ensure!(
        channels >= 1 && channels <= plan.units.len(),
        "无效测试路数"
    );
    let mut bindings = Vec::new();
    for (i, unit) in plan.units.iter().enumerate() {
        let mut b = Binding {
            id: unit.id.clone(),
            addr: input.to_owned(),
            enabled: i < channels,
            ..Default::default()
        };
        if !b.live() {
            b.addr = std::path::absolute(input)?.to_string_lossy().to_string();
        }
        bindings.push(b);
    }
    ensure!(
        seconds == 0 || ((10..=600).contains(&seconds) && bindings[0].live()),
        "持续测试需要 RTSP 输入，时长为 10 至 600 秒"
    );
    let mut session = Session::open(plan, &bindings, q, backend, 120, 0, tolerance_ms)?;
    let mut steady =
        crate::field::Audit::new(bindings.iter().map(|b| b.enabled)).with_tolerance(tolerance_ms);
    let live = session.live;
    let mut rec = Recorder::new(
        dir,
        &store,
        &g,
        &p,
        10,
        if live { "RTSP" } else { "视频文件" },
        Some((session.input_mask(), tolerance_ms)),
    )?;
    let mut max_skew = 0;
    let mut frame_count = 0;
    let mut missing = false;
    let mut recovered = false;
    let start = Instant::now();
    let mut last = None;
    let mut actual = vec![];
    let until = Duration::from_secs(if seconds == 0 { 25 } else { seconds as u64 });
    while start.elapsed() < until {
        if !session.step(false) {
            if session.finished {
                break;
            }
            thread::sleep(Duration::from_millis(4));
            continue;
        }
        let pts = session.pts;
        let mask = session.mask();
        view.signal_loss = mask;
        let t = pts as f32 * 1e-6;
        let ocean = Ocean::default();
        let pose = Vehicle::default();
        let input = Inputs {
            project: &p,
            craft: pose,
            time: t,
            ocean,
            view: &view,
            output: Output::Monitor,
        };
        let active = g.render_video(input, &mut session)?;
        // Include every output group, including partial and empty groups.
        // Give the local test server's intentional dropout and restart six
        // seconds, then also report the interval after that fixed cutoff.
        if seconds != 0 && start.elapsed() >= Duration::from_secs(6) {
            steady.observe(
                pts,
                (0..plan.units.len()).map(|i| session.info(i).and_then(|s| s.pts)),
                start.elapsed().as_micros() as u64,
            );
        }
        if active.iter().filter(|&&a| a).count() != channels {
            if last.is_some() && !active[0] && !missing {
                let b = verify::read(&g.d, &g.q, &g.streams.tex, 0)?;
                ensure!(
                    b.as_chunks::<4>().0.iter().all(|v| v[..3] == [0, 0, 0]),
                    "断流时仍存在过期画面"
                );
                missing = true;
            }
            continue;
        }
        if reconnect && missing && session.info(0).is_some_and(|s| s.restarts > 0) {
            recovered = true;
        }
        ensure!(last.is_none_or(|v| v < pts), "输出时间未单调增加");
        last = Some(pts);
        let ts: Vec<_> = (0..plan.units.len())
            .map(|i| session.info(i).and_then(|s| s.pts))
            .collect();
        for &time in ts.iter().flatten() {
            max_skew = max_skew.max(time.abs_diff(pts));
        }
        ensure!(max_skew <= tolerance_ms * 1000, "输入同步失败");
        if frame_count == 0 {
            let b = verify::save(&g, &g.streams, 0, &dir.join("first.png"))?;
            ensure!(
                b.as_chunks::<4>()
                    .0
                    .iter()
                    .any(|v| v[0] > 32 || v[1] > 32 || v[2] > 32),
                "测试输入为全黑"
            );
            verify::save(&g, &g.views, 2, &dir.join("fused.png"))?;
        }
        frame_count += 1;
        if rec.frames < 6 {
            let mut row = Row::new(rec.frames as u64 * 100000, t, plan, pose, ocean, &view);
            row.position_us = pts;
            row.camera_pts = ts;
            rec.drain()?;
            ensure!(rec.capture(&g, row)?, "检查录制时丢帧");
        }
        if seconds == 0 && rec.frames >= 6 && (!reconnect || recovered) {
            break;
        }
    }
    for i in 0..channels {
        let s = session.info(i).context("未启用的测试机位")?;
        actual.push(serde_json::json!({"backend":s.backend,"received":s.count,"skipped":s.dropped,"restarts":s.restarts,"status":s.message}));
    }
    rec.finish()?;
    if seconds != 0 {
        let mut stats = serde_json::to_value(steady.summary(Some(&session), plan, q))?;
        stats["scope"]="测试第 6 秒以后。分组和时差仅统计该时间段，解码、跳过和重连计数为解码器自启动以来的累计值。".into();
        fs::write(
            dir.join("after-6s.json"),
            serde_json::to_vec_pretty(&stats)?,
        )?;
    }
    let audit = session.audit.summary(Some(&session), plan, q);
    audit.write(&dir.join("field.csv"))?;
    audit.write(&dir.join("field.json"))?;
    let mut stats = serde_json::json!({"inputs":actual,"frames":frame_count,"recorded":rec.frames,"max_skew_us":max_skew,"gap":missing,"recovered":recovered,"rtsp":live});
    fs::write(dir.join("media.json"), serde_json::to_vec_pretty(&stats)?)?;
    ensure!(rec.frames >= 6, "不足六组有效帧，请检查解码器或时钟");
    if reconnect {
        ensure!(missing && recovered, "未观测到断开并恢复");
    }
    if !live {
        session.restart(plan, 400_000)?;
        let start = Instant::now();
        while !session.step(false) && start.elapsed() < Duration::from_secs(8) {
            thread::sleep(Duration::from_millis(5));
        }
        ensure!(
            session.info(0).is_some_and(|s| s.pts == Some(400_000)),
            "文件定位测试失败"
        );
        stats["file_seek"] = true.into();
    }
    drop(session);
    let mut play = Replay::open(&rec.dir.join(FILE))?;
    let restored = store.import(&play.path())?;
    ensure!(play.same_ids(restored.plan()), "录制工程机位不匹配");
    let recorded = crate::field::Audit::replay(&play, restored.plan());
    ensure!(
        recorded.active_count() == channels && recorded.tolerance_ms() == tolerance_ms,
        "录像复测包含未接入的通道"
    );
    recorded
        .summary(None, restored.plan(), q)
        .write(&dir.join("recorded.json"))?;
    verify_archive(&mut play, &mut g, &restored)?;
    stats["pixel_exact"] = true.into();
    stats["seek_to_end"] = true.into();
    fs::write(dir.join("media.json"), serde_json::to_vec_pretty(&stats)?)?;
    Ok(())
}

/// Check all channels in the two bundled media sets, on this machine, with
/// normal demuxing, alignment and GPU fusion. No live device is involved.
pub fn verify_samples(
    out: &Path,
    source: &Path,
    backend: usize,
    cycles: u32,
    with_movies: bool,
) -> Result<()> {
    ensure!((1..=60).contains(&cycles), "连续测试次数范围为 1 至 60");
    let root = std::path::absolute(source)?;
    let (p, mut g, mut store, mut view) = setup(out, 0)?;
    let mut a = Replay::open(&root.join("take").join(FILE))?;
    a.playing = false;
    let project = store.import(&a.path())?;
    ensure!(
        project.plan() == p.plan()
            && project.robot == p.robot
            && a.same_ids(p.plan())
            && a.quality == 0
            && a.rows.len() == 30,
        "示例工程或录制信息不匹配"
    );
    let mut exact = 0;
    let mut differences = 0usize;
    let mut worst = 0u8;
    let mut total = 0usize;
    let mut source_hashes = std::collections::HashSet::new();
    for k in 0..a.rows.len() {
        if a.current != k {
            a.seek(a.rows[k].t_us);
            let begin = Instant::now();
            while a.pending() && begin.elapsed().as_secs() < 15 {
                a.advance(false);
                thread::sleep(Duration::from_millis(1));
            }
        }
        ensure!(a.current == k && a.error.is_none(), "第 {k} 组录像无法打开");
        let row = a.row().clone();
        let v = &row.view;
        ensure!(
            v.stitch != Stitch::Depth && row.mask == 0,
            "示例录像输入不完整"
        );
        let active = g.render_video(
            Inputs {
                project: &p,
                craft: row.pose,
                time: row.position_us as f32 * 1e-6,
                ocean: row.ocean,
                view: v,
                output: Output::Monitor,
            },
            &mut a,
        )?;
        ensure!(
            active.len() == 10 && active.iter().all(|s| *s),
            "第 {k} 组机位缺失"
        );
        let actual = verify::read(&g.d, &g.q, &g.views.tex, 2)?;
        let expected = crate::video::load_image(
            &root.join("take").join(format!("fusion/{k:08}.png")),
            g.views.w,
            g.views.h,
        )?;
        ensure!(expected.len() == actual.len(), "回放分辨率异常");
        exact += usize::from(actual == expected);
        total += actual.len();
        for (x, y) in actual.iter().zip(expected) {
            let err = x.abs_diff(y);
            differences += usize::from(err != 0);
            worst = worst.max(err);
        }
        if k == 0 {
            for (_, b) in read_sensors(&g, active.len(), row.mask)? {
                source_hashes.insert(crc32fast::hash(&b));
            }
        }
    }
    let audit = crate::field::Audit::replay(&a, p.plan()).summary(None, p.plan(), 0);
    audit.write(&out.join("recorded.csv"))?;
    audit.write(&out.join("recorded.json"))?;
    let mut result = serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"channels":source_hashes.len(),"recorded_groups":a.rows.len(),"identical_mosaics":exact,"max_byte_difference":worst,"different_bytes":differences,"total_bytes":total,"mp4_runs":[]});
    ensure!(source_hashes.len() == 10, "各机位画面重复");
    crate::archive::write_all(
        &out.join("players.json"),
        &serde_json::to_vec_pretty(&result)?,
    )?;
    if !with_movies {
        return Ok(());
    }
    drop(a);
    drop(g);
    let (p, mut g, _, _) = setup(out, 1)?;
    let bind = crate::media_ui::demo_bindings(&root, p.plan())?;
    for run in 1..=cycles {
        let mut session = Session::open(p.plan(), &bind, 1, backend, 120, 0, TOLERANCE / 1000)?;
        let mut n = 0usize;
        let started = Instant::now();
        let mut distinct = std::collections::HashSet::new();
        let mut mosaics = std::collections::HashSet::new();
        let mut complete = 0;
        while !session.finished {
            ensure!(started.elapsed().as_secs() < 90, "多路视频测试超时");
            if !session.step(false) {
                thread::sleep(Duration::from_millis(1));
                continue;
            }
            view.signal_loss = session.mask();
            let t = session.pts as f32 * 1e-6;
            let input = Inputs {
                project: &p,
                craft: Vehicle::route(t),
                time: t,
                ocean: Ocean::default(),
                view: &view,
                output: Output::Monitor,
            };
            let active = g.render_video(input, &mut session)?;
            if active.len() == 10 && active.iter().all(|s| *s) {
                complete += 1;
            }
            if n == 0 {
                for (_, b) in read_sensors(&g, active.len(), view.signal_loss)? {
                    distinct.insert(crc32fast::hash(&b));
                }
            }
            if n.is_multiple_of(25) || n == 124 {
                let image = verify::read(&g.d, &g.q, &g.views.tex, 2)?;
                mosaics.insert(crc32fast::hash(&image));
                if run == 1 && n == 0 {
                    verify::png(&out.join("movies.png"), g.views.w, g.views.h, &image)?;
                }
            }
            n += 1;
        }
        let info = session.audit.summary(Some(&session), p.plan(), 1);
        info.write(&out.join(format!("mp4-{run:02}.json")))?;
        info.write(&out.join(format!("mp4-{run:02}.csv")))?;
        let summary = serde_json::json!({"run":run,"groups":n,"complete":complete,"distinct_sources":distinct.len(),"distinct_mosaics":mosaics.len(),"elapsed_seconds":started.elapsed().as_secs_f32()});
        result["mp4_runs"].as_array_mut().unwrap().push(summary);
        crate::archive::write_all(
            &out.join("players.json"),
            &serde_json::to_vec_pretty(&result)?,
        )?;
        ensure!(
            n == 125 && complete == 125 && distinct.len() == 10 && mosaics.len() == 6,
            "示例视频存在缺帧、重复画面或时长异常，请查看复测表"
        );
    }
    Ok(())
}
