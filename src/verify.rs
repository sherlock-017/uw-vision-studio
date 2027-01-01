use crate::{gpu::*, mesh::*, model::*, sim::*};
use anyhow::{Result, ensure};
use std::{fs, path::Path, time::Instant};
use wgpu::*;

pub fn device() -> Result<(Adapter, Device, Queue)> {
    let instance = Instance::new(&InstanceDescriptor::from_env_or_default());
    let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
        power_preference: PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let (d, q) = pollster::block_on(adapter.request_device(&DeviceDescriptor::default()))?;
    Ok((adapter, d, q))
}
pub fn read(d: &Device, q: &Queue, tex: &Texture, layer: u32) -> Result<Vec<u8>> {
    read_region(
        d,
        q,
        tex,
        Origin3d {
            x: 0,
            y: 0,
            z: layer,
        },
        tex.width(),
        tex.height(),
    )
}
pub fn png(p: &Path, w: u32, h: u32, bytes: &[u8]) -> Result<()> {
    let mut enc = png::Encoder::new(std::io::BufWriter::new(fs::File::create(p)?), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut dst = enc.write_header()?;
    dst.write_image_data(bytes)?;
    Ok(())
}
pub fn save(g: &Gpu, im: &Images, i: usize, p: &Path) -> Result<Vec<u8>> {
    let mut pixels = read(&g.d, &g.q, &im.tex, i as u32)?;
    for px in pixels.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    png(p, im.w, im.h, &pixels)?;
    Ok(pixels)
}
pub fn run(dir: &Path, qid: usize, iterations: usize) -> Result<()> {
    fs::create_dir_all(dir)?;
    let (a, d, q) = device()?;
    let mut report = format!("{} {:?}\n", a.get_info().name, a.get_info().backend);
    let hull = read_hull(STD_MODEL, None)?;
    let mut p = Project::new("GPU test".into(), Robot::default());
    p.current = 1;
    let mut g = Gpu::new(d, q, &p, &hull, qid);
    let mut view = View {
        stitch: Stitch::Bowl,
        ..View::default()
    };
    let render = |g: &mut Gpu, p: &Project, v: &View, t: f32, output| {
        g.render(Inputs {
            project: p,
            craft: Vehicle::route(t),
            time: t,
            ocean: Ocean::default(),
            view: v,
            output,
        })
    };
    render(&mut g, &p, &view, 0., Output::Layout);
    save(&g, &g.cad, 0, &dir.join("layout.png"))?;
    render(&mut g, &p, &view, 0., Output::Monitor);
    let world = save(&g, &g.views, 0, &dir.join("scene.png"))?;
    let fused = save(&g, &g.views, 2, &dir.join("bowl.png"))?;
    ensure!(
        g.trace([0.5, 0.5])? == Origin::Vehicle,
        "body was attributed to a camera"
    );
    if qid == 1 {
        let path = crate::video::snapshot(
            &dir.join("capture"),
            &crate::store::Store::open_memory()?,
            &g,
            Inputs {
                project: &p,
                craft: Vehicle::route(0.),
                time: 0.,
                ocean: Ocean::default(),
                view: &view,
                output: Output::Monitor,
            },
        )?
        .join()
        .map_err(|_| anyhow::anyhow!("snapshot worker stopped"))??;
        let replay_dir = dir.join("replay");
        crate::video::replay(&path, &replay_dir, None)?;
        ensure!(
            fs::read(dir.join("bowl.png"))? == fs::read(replay_dir.join("reprojected.png"))?,
            "re-fusion differed from original"
        );
        report += "Recorded RGBA8 frames re-fused identically (same GPU)\n";
    }
    for (i, c) in p.plan().units.iter().enumerate() {
        save(&g, &g.streams, i, &dir.join(format!("{}.png", c.id)))?;
    }
    let mut draft = view.clone();
    draft.selected = None;
    draft.mark = true;
    render(&mut g, &p, &draft, 0., Output::Design);
    let batches = g.sensor_batches;
    draft.selected = Some(2);
    draft.editor.az += 0.43;
    render(&mut g, &p, &draft, 0., Output::Design);
    ensure!(
        g.sensor_batches == batches && read(&g.d, &g.q, &g.views.tex, 2)? == fused,
        "moving the assembly view changed the underwater images"
    );
    render(&mut g, &p, &draft, 0.45, Output::Design);
    ensure!(
        g.sensor_batches > batches && read(&g.d, &g.q, &g.views.tex, 2)? != fused,
        "time change failed to invalidate the preview"
    );
    report += "Frozen camera batch reused for installation orbit, refreshed on time change\n";
    view.signal_loss = 1 << 2;
    render(&mut g, &p, &view, 0., Output::Monitor);
    let drop = save(&g, &g.views, 2, &dir.join("no_front.png"))?;
    let diff = drop
        .as_chunks::<4>()
        .0
        .iter()
        .zip(fused.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count();
    ensure!(diff > 100, "disabling C03 didn't affect fusion");
    ensure!(
        world == save(&g, &g.views, 0, &dir.join("no_front_scene.png"))?,
        "the control view changed on frame drop"
    );
    report += &format!("C03 dropout: {diff} fused pixels changed, control identical\n");
    if qid == 1 {
        let path = crate::video::snapshot(
            &dir.join("capture-offline"),
            &crate::store::Store::open_memory()?,
            &g,
            Inputs {
                project: &p,
                craft: Vehicle::route(0.),
                time: 0.,
                ocean: Ocean::default(),
                view: &view,
                output: Output::Monitor,
            },
        )?
        .join()
        .map_err(|_| anyhow::anyhow!("outage capture failed"))??;
        ensure!(
            !path.join("sensor-03.png").exists() && p.plan().units[2].enabled,
            "temporary signal loss changed hardware"
        );
        let replay_dir = dir.join("replay-offline");
        crate::video::replay(&path, &replay_dir, None)?;
        ensure!(
            fs::read(dir.join("no_front.png"))? == fs::read(replay_dir.join("reprojected.png"))?,
            "outage replay differed from live simulation"
        );
    }
    view.signal_loss = 0;
    render(&mut g, &p, &view, 0., Output::Monitor);
    ensure!(
        read(&g.d, &g.q, &g.views.tex, 2)? == fused,
        "image did not recover after restoring signal"
    );
    report += "Loss-only replay and restoration matched live output\n";
    view.stitch = Stitch::Depth;
    render(&mut g, &p, &view, 0., Output::Monitor);
    let rgbd = save(&g, &g.views, 2, &dir.join("depth.png"))?;
    ensure!(
        matches!(g.trace([0.65, 0.68])?, Origin::Sources(..)),
        "RGB-D provenance missing"
    );
    ensure!(
        g.trace([0.5, 0.5])? == Origin::Vehicle,
        "RGB-D overlay reported as input"
    );
    p.plan_mut().units[2].enabled = false;
    render(&mut g, &p, &view, 0., Output::Monitor);
    let removed = save(&g, &g.views, 2, &dir.join("depth_no_front.png"))?;
    let dnum = removed
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rgbd.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count();
    ensure!(
        dnum > 100,
        "front input had no influence on depth reconstruction"
    );
    report += &format!("Depth dropout: {dnum} pixels changed\n");
    p.plan_mut().units[2].enabled = true;
    view.stitch = Stitch::Ring;
    render(&mut g, &p, &view, 0., Output::Monitor);
    let panorama = save(&g, &g.views, 2, &dir.join("panorama.png"))?;
    let mut matched = 0;
    let mut dual = 0;
    for step in 0..24 {
        let uv = [step as f32 / 24., 0.52];
        let Origin::Sources(a, b) = g.trace(uv)? else {
            continue;
        };
        ensure!(
            b.is_none_or(|n| n.slot != a.slot && n.share <= a.share && n.share + a.share <= 101),
            "invalid contribution weights"
        );
        let [u, v] = [0, 1].map(|i| {
            let n = [g.views.w, g.views.h][i] as f32;
            ((uv[i] * n).floor() + 0.5) / n
        });
        let angle = (0.5 - u) * std::f32::consts::TAU;
        let q = bevy_math::vec3(angle.cos(), angle.sin(), (0.5 - v) * 1.23) * view.radius;
        for src in [Some(a), b].into_iter().flatten() {
            let cam = &p.plan().units[src.slot];
            let pos = cam
                .optic(1.)
                .project(q)
                .ok_or_else(|| anyhow::anyhow!("source {} outside frustum", cam.id))?;
            ensure!(
                (0..2).all(|i| (pos[i] - src.uv[i]).abs() < 0.00065),
                "CPU vs GPU UV mismatch at {step} for {}: {:?} vs {:?}",
                cam.id,
                pos,
                src.uv
            );
            matched += 1;
        }
        if b.is_some() {
            dual += 1
        }
    }
    ensure!(matched >= 24 && dual > 0, "no overlap found in ring");
    ensure!(
        panorama == read(&g.d, &g.q, &g.views.tex, 2)?,
        "tracing altered the output"
    );
    report += &format!(
        "Source inspection: {matched} CPU/GPU projections matched, {dual} dual-source samples, original texture unchanged\n"
    );
    let (stats, _) = crate::quality::evaluate(
        &g.contributors(view.sources)?,
        g.views.w,
        g.views.h,
        view.blend,
    )?;
    ensure!(
        stats.multiple > 0 && stats.multiple <= stats.valid && stats.valid <= stats.domain,
        "invalid overlap measurements"
    );
    report += &format!(
        "Overlap {} pixels, high difference {}, non-body pixels {}\n",
        stats.multiple, stats.high, stats.domain
    );
    let mut muted = p.clone();
    for u in &mut muted.plan_mut().units {
        u.enabled = u.main;
    }
    render(&mut g, &muted, &view, 0., Output::Monitor);
    ensure!(
        g.trace([0.5, 0.5])? == Origin::NoFeed,
        "main camera entered surround view"
    );
    p.plan_mut().units[2].camera.equidistant = true;
    render(&mut g, &p, &view, 0., Output::Monitor);
    save(&g, &g.streams, 2, &dir.join("C03_equidistant.png"))?;
    p.plan_mut().units[2].camera.equidistant = false;
    let lens = &mut p.plan_mut().units[2].camera;
    lens.calibration = Some(Calibration {
        width: lens.width,
        height: lens.height,
        fx: 1600.,
        fy: 1580.,
        cx: 1950.,
        cy: 1040.,
        k: [0.03, 0.001, 0., 0.],
    });
    render(&mut g, &p, &view, 0., Output::Monitor);
    let calibration = save(&g, &g.streams, 2, &dir.join("C03_calibrated.png"))?;
    ensure!(
        calibration
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[1] > 45)
            .count()
            > calibration.len() / 16,
        "calibrated lens output is unexpectedly dark"
    );
    p.plan_mut().units[2].camera.calibration = None;
    p.plan_mut().units[2].camera.port = Some(crate::calibration::Port {
        air: [145., 90.],
        ratio: 1.333,
    });
    view.blend.mode = 1;
    view.blend.water = true;
    render(&mut g, &p, &view, 0., Output::Monitor);
    let refracted = save(&g, &g.streams, 2, &dir.join("C03_port.png"))?;
    ensure!(
        refracted != calibration
            && refracted
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[1] > 25)
                .count()
                > refracted.len() / 16,
        "unexpected refracted view"
    );
    p.plan_mut().units[2].camera.port = None;
    view.blend = Default::default();
    view.stitch = Stitch::Bowl;
    for i in [1, 0] {
        p.current = i;
        let mut times = vec![];
        for j in 0..iterations + 4 {
            let t = Instant::now();
            render(&mut g, &p, &view, j as f32 / 30., Output::Monitor);
            g.d.poll(PollType::wait_indefinitely())?;
            if j >= 4 {
                times.push(t.elapsed().as_secs_f64() * 1000.)
            }
        }
        times.sort_by(f64::total_cmp);
        report += &format!(
            "{} surround + main, {}x{} proxy, n={} frames, headless p50 {:.2} ms, p95 {:.2} ms, mean {:.2} fps\n",
            p.plan().count(),
            g.streams.w,
            g.streams.h,
            iterations,
            times[iterations / 2],
            times[iterations * 95 / 100],
            1000. * iterations as f64 / times.iter().sum::<f64>()
        );
        save(&g, &g.views, 2, &dir.join(format!("output{i}.png")))?;
    }
    if qid == 1 {
        // Exercise the final texture slot using a radial test rig. This is
        // a resource/dispatch check, not a suggested mechanical installation.
        p.plan_mut().units = (0..MAX_CAM)
            .map(|j| {
                let a = std::f32::consts::TAU * (j + 1) as f32 / MAX_CAM as f32;
                Unit::new(
                    &format!("T{j:02}"),
                    "测试",
                    Pose::new(1600. * a.cos(), 1600. * a.sin(), 0., a.to_degrees(), 0.),
                )
            })
            .collect();
        let mut load = Gpu::new(g.d.clone(), g.q.clone(), &p, &hull, 0);
        view.stitch = Stitch::Ring;
        render(&mut load, &p, &view, 0., Output::Monitor);
        let mut sent = 0;
        for layer in 0..MAX_CAM {
            let probe = read_region(
                &load.d,
                &load.q,
                &load.streams.tex,
                Origin3d {
                    x: 192,
                    y: 108,
                    z: layer as u32,
                },
                1,
                1,
            )?;
            if probe[0..3] != [0, 0, 0] {
                sent += 1;
            }
        }
        ensure!(sent == MAX_CAM, "missing test texture at the channel limit");
        for u in &mut p.plan_mut().units[..MAX_CAM - 1] {
            u.enabled = false;
        }
        render(&mut load, &p, &view, 0., Output::Monitor);
        ensure!(
            matches!(load.trace([0.5,0.5])?,Origin::Sources(c,None) if c.slot==MAX_CAM-1&&c.share==100),
            "last texture slot did not contribute"
        );
        report += &format!(
            "Capacity smoke test: {sent} active 384x216 textures, last input correctly isolated\n"
        );
    }
    println!("{report}");
    fs::write(dir.join("benchmark.txt"), report)?;
    Ok(())
}
