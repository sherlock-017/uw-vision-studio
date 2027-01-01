#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]
mod analysis;
mod analysis_ui;
mod app;
mod archive;
#[cfg(test)]
mod archive_tests;
mod archive_ui;
mod calibration;
mod catalog;
mod chrome;
mod compare;
mod decoder;
mod delta;
mod docx;
mod editor;
mod environment;
mod field;
mod gpu;
mod handbook;
mod home;
mod library;
mod light_ui;
mod lighting;
mod mechanics;
mod media_ui;
mod media_verify;
mod mesh;
mod model;
mod monitor;
mod plate;
mod precision;
mod profile;
mod quality;
mod record;
mod report;
mod risk;
mod risk_ui;
mod samples;
mod shots;
mod sim;
mod sim_compare;
mod solver;
mod spatial;
mod store;
#[cfg(test)]
mod tests;
mod theme;
mod trace;
mod verify;
mod video;
mod wizard;
mod word;
mod workbench;
mod workflow;

use std::{fs, path::PathBuf};
fn main() {
    let _ = std::panic::take_hook();
    std::panic::set_hook(Box::new(|e| {
        let _ = fs::create_dir_all(store::data_dir());
        let _ = fs::write(
            store::data_dir().join("crash.log"),
            format!("{e}\n{}", std::backtrace::Backtrace::force_capture()),
        );
        eprintln!("{e}");
    }));
    if let Err(e) = run() {
        let _ = fs::create_dir_all(store::data_dir());
        let _ = fs::write(store::data_dir().join("error.log"), format!("{e:#}"));
        if std::env::args().len() == 1 {
            rfd::MessageDialog::new()
                .set_title("UW Vision Studio")
                .set_description(format!("{e:#}"))
                .set_level(rfd::MessageLevel::Error)
                .show();
        }
        std::process::exit(1);
    }
}
fn project_given(args: &[String]) -> bool {
    args.iter().any(|s| {
        s == "--project" || s.to_lowercase().ends_with(".uwv") || s.to_lowercase().ends_with(".arv")
    })
}
fn run() -> anyhow::Result<()> {
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(1, 8);
    let _ = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build_global();
    let args: Vec<_> = std::env::args().collect();
    let opt = |key: &str| {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
    };
    let q = opt("--quality")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1)
        .min(3);
    let out = opt("--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("uw-results"));
    if args.iter().any(|s| s == "--check-players") {
        let input = opt("--input")
            .map(PathBuf::from)
            .or_else(media_ui::demo_directory)
            .ok_or_else(|| anyhow::anyhow!("未找到随包样例，请指定 --input"))?;
        return media_verify::verify_samples(
            &out,
            &input,
            opt("--backend").map_or(Ok(0), |v| v.parse())?,
            opt("--cycles").map_or(Ok(1), |v| v.parse())?,
            !args.iter().any(|s| s == "--offline-only"),
        );
    }
    if args.iter().any(|s| s == "--media-test") {
        return media_verify::check(
            &out,
            q,
            opt("--input")
                .map(String::as_str)
                .ok_or_else(|| anyhow::anyhow!("请设置视频文件或 RTSP 测试源 --input"))?,
            media_verify::CheckOptions {
                backend: opt("--backend").map_or(Ok(1), |v| v.parse())?,
                channels: opt("--channels").map_or(Ok(2), |v| v.parse())?,
                reconnect: args.iter().any(|s| s == "--reconnect"),
                seconds: opt("--seconds").map_or(Ok(0), |s| s.parse())?,
                tolerance_ms: opt("--sync-ms").map_or(Ok(20), |s| s.parse())?,
            },
        );
    }
    if args.iter().any(|s| s == "--camera-demo") {
        return media_verify::example(&out, q, opt("--frames").map_or(Ok(45), |v| v.parse())?);
    }
    if let Some(file) = opt("--calibrate") {
        let width = opt("--width")
            .ok_or_else(|| anyhow::anyhow!("请设置 --width"))?
            .parse()?;
        let height = opt("--height")
            .ok_or_else(|| anyhow::anyhow!("请设置 --height"))?
            .parse()?;
        let (c, stats) = calibration::from_csv(
            &store::read_limited(std::path::Path::new(file))?,
            width,
            height,
        )?;
        fs::create_dir_all(&out)?;
        return calibration::save(&out.join("intrinsics.json"), &c, Some(&stats));
    }
    if args.iter().any(|a| a == "--examples") {
        return samples::generate(&out);
    }
    if let Some(dir) = opt("--replay") {
        return video::replay(&PathBuf::from(dir), &out, opt("--mode").map(|s| s.as_str()));
    }
    if args.iter().any(|a| a == "--verify") {
        return verify::run(&out, q, 40);
    }
    if args.iter().any(|a| a == "--tour") {
        return shots::tour(&out, q);
    }
    if args
        .iter()
        .any(|a| a == "--screens" || a == "--interaction")
    {
        return shots::run(&out, q);
    }
    let testing = args.iter().any(|a| a == "--window-test");
    let project = opt("--project")
        .or_else(|| {
            args.get(1).filter(|s| {
                s.to_lowercase().ends_with(".arv") || s.to_lowercase().ends_with(".uwv")
            })
        })
        .map(PathBuf::from);
    let track = opt("--track").map(PathBuf::from);
    let index = opt("--plan")
        .and_then(|s| s.parse::<usize>().ok())
        .and_then(|n| n.checked_sub(1));
    if args.iter().any(|a| a == "--word") {
        anyhow::ensure!(
            opt("--plan").is_none() || index.is_some(),
            "--plan 编号从 1 开始"
        );
        return word::generate(&out, project.as_deref(), index, q);
    }
    if args.iter().any(|a| a == "--report") {
        return report::generate(&out, project.as_deref(), index, q);
    }
    let seconds = opt("--seconds")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(4)
        .clamp(2, 600);
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1460., 910.])
        .with_min_inner_size([880., 550.])
        .with_title("UW Vision Studio")
        .with_icon(egui::IconData {
            rgba: include_bytes!(concat!(env!("OUT_DIR"), "/uw.rgba")).to_vec(),
            width: 64,
            height: 64,
        });
    if testing {
        fs::create_dir_all(&out)?;
        if args.iter().any(|a| a == "--compact-window") {
            viewport = viewport.with_inner_size([940., 570.]);
        }
        viewport = viewport
            .with_active(false)
            .with_taskbar(false)
            .with_visible(false)
            .with_position([-7400., -7400.]);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    let quality = (testing || opt("--quality").is_some()).then_some(q);
    eframe::run_native(
        "UW Vision Studio",
        options,
        Box::new(move |cc| {
            let rs = cc
                .wgpu_render_state
                .clone()
                .ok_or("未检测到可用的图形设备")?;
            let dir = if testing {
                out.join("window-fixtures")
            } else {
                store::data_dir()
            };
            let mut studio = app::Studio::new(&cc.egui_ctx, rs, &dir, quality)?;
            if testing {
                studio.state = model::Workspace::default();
                studio.page = app::Page::Sim;
                studio.state.project_mut().current = 1;
                studio.changed_plan();
            }
            if let Some(path) = project
                && let Err(e) = studio.load_project(&path)
            {
                if testing {
                    return Err(e.into());
                }
                studio.warn(format!("无法导入工程 · {e:#}"));
            }
            if let Some(i) = index.filter(|i| *i < studio.state.project().plans.len()) {
                studio.state.project_mut().activate(i);
                studio.changed_plan();
                studio.align_analysis_scene();
            }
            if testing
                && track.is_none()
                && !args.iter().any(|a| a == "--meter" || a == "--audit-ui")
            {
                studio.sim.reset(sim::Mode::Route);
                studio.sim.control().playing = true;
            }
            if !testing && project_given(&args) {
                studio.switch(app::Page::Layout);
            }
            if let Some(path) = track {
                match studio.sim.load_track(&path) {
                    Ok(()) => studio.sim.control().playing = testing,
                    Err(e) if testing => return Err(e.into()),
                    Err(e) => studio.warn(format!("无法导入轨迹 · {e:#}")),
                }
            }
            if testing {
                if args.iter().any(|a| a == "--meter") {
                    studio.open_profile();
                    studio.profile.begin(seconds);
                }
                return Ok(Box::new(shots::DesktopTest::new(studio, out, seconds)));
            }
            Ok(Box::new(studio))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}
