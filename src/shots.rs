//! Offscreen rendering of the production UI. Does not interact with the user's desktop.
use crate::{app::*, verify};
use anyhow::{Context as _, ensure};
use eframe::egui_wgpu::{RenderState, ScreenDescriptor};
use egui::{Context, Pos2, RawInput, Rect, vec2};
use std::path::Path;
use wgpu::*;
pub fn run(dir: &Path, q: usize) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let ins = Instance::new(&InstanceDescriptor::from_env_or_default());
    let rs = pollster::block_on(RenderState::create(
        &Default::default(),
        &ins,
        None,
        Default::default(),
    ))?;
    let ctx = Context::default();
    let mut app = Studio::new(&ctx, rs.clone(), &dir.join("fixtures"), Some(q))?;
    app.state = crate::model::Workspace::default();
    app.sim.control().playing = false;
    if std::env::args().any(|a| a == "--interaction") {
        return exercise(&ctx, &mut app, dir);
    }
    for name in [
        "home",
        "handbook",
        "handbook-small",
        "system-small",
        "wizard1",
        "wizard2",
        "wizard3",
        "faces",
        "setup-small",
        "sim",
        "ten",
        "media",
        "media-small",
        "recording",
        "input-status",
        "seams",
        "seams-small",
        "origin",
        "profile",
        "wall",
        "layout",
        "edit",
        "edit-small",
        "light-edit",
        "precision",
        "section-small",
        "batch",
        "lighting",
        "lighting-small",
        "analysis",
        "single",
        "probe",
        "sample-video",
        "cloud",
        "proposal",
        "review",
        "review-small",
        "risk",
        "risk-small",
        "faults",
        "overlap",
        "choices",
        "sensitivity",
        "blind-overlay",
        "solo-overlay",
        "lamp-overlay",
        "target-overlay",
        "pair",
        "wipe",
        "outage",
        "outage-pair",
        "table",
        "compare",
        "delta",
        "delta-small",
        "delta-split",
        "trace",
        "trace-small",
        "trace-blocked",
        "library",
        "robot",
        "lamp",
        "main-lens",
        "camera-small",
        "projects",
        "small",
        "env",
        "compact-layout",
        "compact-analysis",
        "compact-library",
        "compact-projects",
        "history",
        "history-small",
        "bound-inputs",
        "file-video",
        "file-small",
        "file-status",
        "file-status-small",
        "file-wall",
    ] {
        if (name == "bound-inputs" || name.starts_with("file-"))
            && !std::env::args().any(|s| s == "--with-media")
        {
            continue;
        }
        match name {
            "history" => {
                app.add_project(crate::samples::reference()?);
                app.store.create_mark(&app.state, "全方向覆盖 · 布局评审")?;
                app.open_vault();
            }
            "bound-inputs" => {
                app.vault = None;
                app.add_project(crate::samples::reference()?);
                app.switch(Page::Sim);
                app.load_demo_media()?;
            }
            "file-video" => {
                app.connect_media()?;
                let now = std::time::Instant::now();
                while app.media.session.as_ref().is_some_and(|s| s.pts < 520_000) {
                    app.media_tick(&ctx);
                    std::thread::sleep(std::time::Duration::from_millis(8));
                    ensure!(now.elapsed().as_secs() < 20, "example files stopped");
                }
                app.media.pause();
                ensure!(
                    app.view.signal_loss == 0,
                    "example streams have no active frames"
                );
                app.dirty = true;
            }
            "file-status" | "file-status-small" => app.open_media(1),
            "file-wall" => {
                app.media.open = false;
                app.wall = true;
            }
            "lamp-overlay" => {
                app.editor = EditType::Light(0);
                app.flow.layer = crate::workflow::Layer::Solo;
                app.dirty = true;
            }
            "risk" | "risk-small" | "faults" | "overlap" | "choices" | "sensitivity" => {
                app.flow.review = Some(crate::risk_ui::Review::open(match name {
                    "faults" => 1,
                    "overlap" => 2,
                    "choices" => 3,
                    "sensitivity" => 4,
                    _ => 0,
                }));
            }
            "blind-overlay" | "solo-overlay" | "target-overlay" => {
                app.flow.review = None;
                if name == "target-overlay" {
                    app.show_unit(0);
                }
                use crate::workflow::Layer;
                app.flow.layer = match name {
                    "blind-overlay" => Layer::Blind,
                    "solo-overlay" => Layer::Solo,
                    _ => Layer::Task,
                };
                app.view.editor = crate::sim::Orbit::new(
                    -56.,
                    26.,
                    if name == "target-overlay" { 8.1 } else { 4.65 },
                );
                app.dirty = true;
            }
            "home" => {
                app.state.projects[0] = crate::samples::reference()?;
                app.changed_plan();
                app.save_data(false);
            }
            "handbook" => app.help = true,
            "system-small" => {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("guide-selected"), 4usize))
            }
            "wizard1" => {
                app.help = false;
                app.state = Default::default();
                app.changed_plan();
                app.wizard(crate::workflow::Purpose::Project);
            }
            "wizard2" | "wizard3" | "setup-small" => {
                let w = app.flow.setup.as_mut().unwrap();
                w.step = if name == "wizard2" { 1 } else { 2 };
                w.faces = false;
                w.scenario.mounts = Default::default();
                app.view.editor = crate::wizard::setup_orbit(w);
                app.dirty = true;
            }
            "faces" => {
                let w = app.flow.setup.as_mut().unwrap();
                w.faces = true;
                w.scenario.mounts.faces[4] = false;
                app.view.editor = crate::wizard::setup_orbit(w);
                app.dirty = true;
            }
            "sim" => {
                app.leave_wizard();
                app.switch(Page::Sim);
            }
            "ten" => {
                app.state.project_mut().current = 1;
                app.changed_plan();
            }
            "media" => app.open_media(0),
            "recording" => app.open_media(2),
            "input-status" => app.open_media(1),
            "seams" => {
                app.media.open = false;
                app.quality_start(&ctx);
                anyhow::ensure!(app.seams.is_some(), "quality capture failed");
            }
            "origin" => {
                app.seams = None;
                let mut found = false;
                for point in [
                    [0.65, 0.68],
                    [0.54, 0.65],
                    [0.6, 0.31],
                    [0.35, 0.7],
                    [0.69, 0.6],
                    [0.74, 0.64],
                    [0.6, 0.8],
                    [0.5, 0.8],
                ] {
                    app.inspect_source(point);
                    if let Some((_, crate::gpu::Origin::Sources(_, Some(b)))) = app.source_pin
                        && b.share >= 15
                    {
                        found = true;
                        break;
                    }
                }
                if !found {
                    app.inspect_source([0.65, 0.68]);
                }
            }
            "profile" => {
                app.open_profile();
                let path = dir.join("profile.json");
                if path.is_file() {
                    app.profile.import(&path)?;
                }
            }
            "wall" => {
                app.profile.open = false;
                app.leftcam = None;
                app.wall = true;
            }
            "layout" => {
                app.switch(Page::Layout);
                app.analysis.start(&app.state, app.hull.clone(), false);
                while app.analysis.busy() {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    app.analysis.receive(&ctx);
                }
            }
            "edit" => {
                app.flow.editing = true;
                app.fovs = 1;
            }
            "precision" => app.precision_start(),
            "section-small" => app.precision_test(1),
            "batch" => app.precision_test(2),
            "lighting" => {
                app.precision = None;
                let mut light = crate::light_ui::Lighting::open(&app);
                light.launch(&app, true);
                let wait = std::time::Instant::now();
                while !light.ready() && wait.elapsed().as_secs() < 100 {
                    light.poll();
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                anyhow::ensure!(light.validated(), "light solver or lamp QA failed");
                app.lighting = Some(light);
            }
            "review" | "review-small" => {
                app.lighting = None;
                app.precision = None;
                app.switch(Page::Layout);
                app.fovs = 0;
                std::thread::sleep(std::time::Duration::from_millis(230));
                app.analysis_tick(&ctx);
                while app.analysis.busy() {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    app.analysis.receive(&ctx);
                }
            }
            "pair" => {
                app.switch(Page::Sim);
                app.pair_start();
            }
            "wipe" => {
                app.flow.frame_pair.as_mut().unwrap().wipe = true;
            }
            "outage" => {
                app.flow.frame_pair = None;
                app.view.signal_loss = (1 << 1) | (1 << 4);
                app.wall = false;
                app.leftcam = None;
                app.dirty = true;
            }
            "outage-pair" => app.pair_start(),
            "table" => {
                app.switch(Page::Analyze);
                app.flow.table = true;
            }
            "analysis" | "proposal" => {
                app.flow.editing = false;
                app.editor = EditType::Unit(0);
                app.switch(Page::Analyze);
                app.analysis.settings.task = crate::analysis::Surface::All;
                app.analysis.mode = if name == "analysis" {
                    crate::analysis::Surface::Horizontal
                } else {
                    crate::analysis::Surface::Sphere
                };
                app.analysis.cap = 12;
                app.analysis
                    .start(&app.state, app.hull.clone(), name == "proposal");
                let now = std::time::Instant::now();
                while app.analysis.busy() && now.elapsed().as_secs() < 35 {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    app.analysis.receive(&ctx);
                }
            }
            "single" => app.analysis.single = Some(7),
            "probe" => {
                app.analysis.single = None;
                app.analysis.diagnostic = Some(bevy_math::vec3(-0.8, -0.8, -0.06));
            }
            "sample-video" => {
                app.expand_stream(Some(7));
                app.flow.probe = Some((7, bevy_math::vec3(-0.8, -0.8, -0.06)));
            }
            "cloud" => {
                app.review_view(Page::Analyze);
                app.analysis.diagnostic = None;
                app.analysis.mode = crate::analysis::Surface::Near;
            }
            "compare" => {
                app.flow.table = false;
                app.analysis.mode = crate::analysis::Surface::Horizontal;
                app.analysis.show_compare = Some(None);
            }
            "delta" => {
                app.analysis.mode = crate::analysis::Surface::Near;
                app.analysis.show_compare = Some(None);
            }
            "delta-split" => {
                if let Some(cmp) = app.analysis.comparison.as_mut() {
                    cmp.side_by_side();
                }
            }
            "trace" => {
                let slot = app
                    .state
                    .plan()
                    .units
                    .iter()
                    .position(|u| u.id == "C09")
                    .unwrap();
                app.trace_device(
                    EditType::Unit(slot),
                    bevy_math::vec3(-1.275, -0.625, -0.075),
                );
            }
            "trace-blocked" => {
                let slot = app
                    .state
                    .plan()
                    .units
                    .iter()
                    .position(|u| u.id == "C07")
                    .unwrap();
                app.trace_device(
                    EditType::Unit(slot),
                    bevy_math::vec3(-1.275, -0.625, -0.075),
                );
            }
            "library" => app.catalog(1),
            "robot" => app.catalog(0),
            "lamp" => app.catalog(2),
            "main-lens" => {
                app.catalog(1);
                app.choose_draft(1, Some(1));
            }
            "camera-small" => app.choose_draft(1, Some(0)),
            "light-edit" => {
                app.editor = EditType::Light(0);
                app.dirty = true;
            }
            "projects" => app.switch(Page::Project),
            "small" => {
                app.wall = false;
                app.switch(Page::Sim)
            }
            "env" => app.params = true,
            "compact-layout" => app.switch(Page::Layout),
            "compact-analysis" => app.switch(Page::Analyze),
            "compact-library" => app.switch(Page::Devices),
            "compact-projects" => app.switch(Page::Project),
            _ => {}
        }
        let (w, h) = if name.ends_with("small") || name.starts_with("compact-") {
            (1070, 690)
        } else {
            (1440, 900)
        };
        let tex = rs.device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: rs.target_format,
            usage: TextureUsages::COPY_SRC | TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let comparing = matches!(name, "compare" | "delta");
        for turn in 0..if comparing { 6 } else { 5 } {
            if comparing && turn == 1 {
                std::thread::sleep(std::time::Duration::from_millis(750));
            }
            let sim_time = ctx.input(|i| i.time) + 0.12;
            draw_ui(&ctx, &mut app, &rs, &tex, sim_time, vec![]);
        }
        let mut bytes = verify::read(&rs.device, &rs.queue, &tex, 0)?;
        if matches!(
            rs.target_format,
            TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb
        ) {
            for px in bytes.as_chunks_mut::<4>().0 {
                px.swap(0, 2)
            }
        }
        verify::png(&dir.join(format!("ui-{name}.png")), w, h, &bytes)?;
    }
    app.vault = None;
    app.finish_media();
    if std::env::var_os("UW_UI_ONLY").is_some() {
        return Ok(());
    }
    exercise(&ctx, &mut app, dir)
}

// Drive the same widgets used in the native window. No changes to the user's
// working database. Injected RawInput is scoped to this in-memory egui context.

thread_local! {
    static TARGETS: std::cell::RefCell<Option<std::collections::HashMap<egui::Id,Rect>>> = const { std::cell::RefCell::new(None) };
}
/// During --interaction record visible UI hit boxes, in logical coordinates.
/// The driver replays real pointer and keyboard input without relying on labels or window scale.
#[inline]
pub fn track(id: impl std::hash::Hash, r: Rect) {
    TARGETS.with(|targets| {
        if let Some(map) = targets.borrow_mut().as_mut()
            && r.is_positive()
        {
            map.insert(egui::Id::new(id), r);
        }
    });
}
fn target(id: impl std::hash::Hash + std::fmt::Debug) -> anyhow::Result<Rect> {
    TARGETS
        .with(|t| {
            t.borrow()
                .as_ref()
                .and_then(|m| m.get(&egui::Id::new(&id)).copied())
        })
        .ok_or_else(|| anyhow::anyhow!("no visible widget {id:?}"))
}
fn exercise(ctx: &Context, app: &mut Studio, dir: &Path) -> anyhow::Result<()> {
    use crate::{analysis::Surface, model::*, sim::*};
    use egui::{Event, Key, Modifiers, PointerButton};
    use std::{
        io::Write,
        time::{Duration, Instant},
    };
    let mut log = std::fs::File::create(dir.join("interaction.txt"))?;
    app.state = Workspace::default();
    app.flow = Default::default();
    app.history.undo.clear();
    app.history.redo.clear();
    app.category = 0;
    app.draft = Default::default();
    app.view = Default::default();
    app.profile = Default::default();
    app.wall = false;
    app.sim.reset(Mode::Pilot);
    app.sim.control().playing = false;
    app.switch(Page::Project);
    app.changed_plan();
    TARGETS.with(|t| *t.borrow_mut() = Some(Default::default()));
    let mut now = ctx.input(|i| i.time);
    let mut width = 1440.;
    let mut height = 900.;
    let mut frame = |app: &mut Studio, events: Vec<Event>, w, h| {
        now += 0.055;
        TARGETS.with(|t| t.borrow_mut().as_mut().unwrap().clear());
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))),
                time: Some(now),
                events,
                system_theme: Some(egui::Theme::Light),
                ..Default::default()
            },
            |ctx| app.show(ctx),
        );
    };
    let pointer = |pos: Pos2, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    macro_rules! send {($($event:expr),*)=>{frame(app,vec![$($event),*],width,height)};}
    macro_rules! click_at {
        ($pt:expr) => {{
            let pos = $pt;
            send!(Event::PointerMoved(pos));
            send!(pointer(pos, true));
            send!(pointer(pos, false));
            send!();
            send!();
        }};
    }
    macro_rules! click {
        ($key:expr) => {{
            let key = $key;
            let rect = target(&key)?;
            click_at!(rect.center());
        }};
    }
    macro_rules! drag {
        ($id:expr,$dx:expr,$dy:expr) => {{
            let a = target($id)?.center();
            let b = a + vec2($dx, $dy);
            send!(Event::PointerMoved(a));
            send!(pointer(a, true));
            send!(Event::PointerMoved(a.lerp(b, 0.6)));
            send!(Event::PointerMoved(b));
            send!(pointer(b, false));
            send!();
        }};
    }
    macro_rules! press {
        ($k:expr) => {{
            for pressed in [true, false] {
                send!(Event::Key {
                    key: $k,
                    physical_key: Some($k),
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE
                });
            }
            send!();
            send!();
        }};
    }
    macro_rules! check {
        ($cond:expr,$desc:literal) => {{
            ensure!(
                $cond,
                "{} · {:?} / {} · {} · {:?} / {:?} / {:?}",
                $desc,
                app.page,
                app.state.plan().name,
                app.analysis.progress,
                app.editor,
                app.focus,
                app.flow.probe
            );
            writeln!(log, "OK  {}", $desc)?;
        }};
    }
    macro_rules! ready {
        () => {{
            let before = Instant::now();
            while app.analysis.busy()
                || app.analysis.report(&app.state).is_none()
                || app.flow.request_review
                || app.flow.request_search
            {
                ensure!(
                    before.elapsed().as_secs() < 60,
                    "no assessment · {:?} · {}",
                    app.page,
                    app.analysis.progress
                );
                std::thread::sleep(Duration::from_millis(24));
                send!();
            }
            send!();
            send!();
        }};
    }
    send!();
    send!();
    check!(
        ctx.theme() == egui::Theme::Dark,
        "dark widgets under light Windows theme"
    );
    let initial = app.state.clone();
    press!(Key::F1);
    check!(app.help, "open offline handbook");
    click!(("guide-section", 2usize));
    check!(
        ctx.data_mut(|d| d.get_temp::<usize>(egui::Id::new("guide-selected"))) == Some(2),
        "navigate to video instructions"
    );
    click!(("guide-section", 4usize));
    click!("guide-close");
    check!(
        !app.help && app.state == initial,
        "inspect system without modifying the workspace"
    );
    check!(
        target("project-word").is_ok(),
        "export project report from the project center"
    );
    click!("new-project");
    check!(
        app.page == Page::Setup && app.flow.setup.as_ref().unwrap().step == 0,
        "create project without changing workspace"
    );
    click!(("robot", 1usize));
    check!(
        app.flow.setup.as_ref().unwrap().robot == initial.library.robots[1],
        "pick a different hull from the library"
    );
    click!(("robot", 0usize));
    click!("next");
    check!(
        app.flow.setup.as_ref().unwrap().step == 1 && app.state == initial,
        "wizard keeps unsaved edits local"
    );
    click!("catalog-setup");
    check!(
        app.page == Page::Devices && app.flow.setup.is_some(),
        "device library during setup"
    );
    click!(("device-types", 1usize));
    click!(("template", 1usize, 0usize));
    click!("apply");
    check!(
        app.page == Page::Setup
            && app.flow.setup.as_ref().unwrap().lens == initial.library.cameras[0],
        "apply a camera and return to the same step"
    );
    click!("next");
    click!(("mission", 0usize));
    check!(
        app.flow.setup.as_ref().unwrap().scenario.settings.task == Surface::Wall,
        "horizontal coverage preset"
    );
    click!(("mission", 1usize));
    check!(
        app.flow.setup.as_ref().unwrap().scenario.settings.task == Surface::All,
        "all-direction target"
    );
    click!(("setup-3d", 1usize));
    click!(("wizard-area", 4usize));
    check!(
        !app.flow.setup.as_ref().unwrap().scenario.mounts.faces[4],
        "exclude top face in 3D"
    );
    click!(("face-selection", 4usize));
    check!(
        app.flow.setup.as_ref().unwrap().scenario.mounts.active() == 6,
        "restore top face using constraints"
    );
    click!("solve");
    check!(
        app.page == Page::Layout
            && app.state.projects.len() == initial.projects.len() + 1
            && app.state.project().base().count() == 0,
        "solve fresh project without camera seed"
    );
    ready!();
    let before_tier = app.state.clone();
    let chosen_quality = app.quality;
    let trial_quality = if chosen_quality == 0 { 1 } else { 0 };
    click!("quality-menu");
    click!(("use-quality", trial_quality));
    check!(
        app.state == before_tier
            && app.quality == trial_quality
            && app.gpu.quality == trial_quality
            && app.store.preferred_quality() == Some(trial_quality),
        "change preview quality and remember locally without invalidating proposals"
    );
    click!(("workspace", 1usize));
    click!("quality-menu");
    click!(("use-quality", chosen_quality));
    check!(
        app.quality == chosen_quality
            && app.gpu.quality == chosen_quality
            && app.store.preferred_quality() == Some(chosen_quality),
        "the simulation and mounting view share one quality preference"
    );
    click!(("workspace", 0usize));
    let best = app
        .state
        .project()
        .selection()
        .ok_or_else(|| anyhow::anyhow!("no proposal · {}", app.analysis.progress))?;
    let count = app.state.plan().count();
    check!(
        app.state
            .project()
            .study()
            .unwrap()
            .best(&app.state.project().base().scenario)
            == Some(best)
            && count > 8,
        "auto select recommended proposal beyond eight cameras"
    );
    check!(
        matches!(app.editor,EditType::Unit(i) if !app.state.plan().units[i].main),
        "initial selection is a surround camera"
    );
    let near = app.analysis.report(&app.state).unwrap().near.clone();
    check!(
        near == app.state.project().study().unwrap().output.rows[best].near,
        "selected metrics match search"
    );
    click!(("choice", 1usize));
    ready!();
    check!(
        app.state.project().selection() == Some(0) && app.state.plan().count() <= count,
        "inspect lowest-count candidate in place"
    );
    click!("recommended");
    check!(
        !app.analysis.busy() && app.analysis.report(&app.state).is_some(),
        "restore a prior candidate with no recomputation"
    );
    ready!();
    check!(
        app.state.project().selection() == Some(best)
            && app.analysis.report(&app.state).unwrap().near == near,
        "inspect recommended candidate again"
    );
    click!(("review-kind", 1usize));
    check!(
        matches!(app.editor, EditType::Light(0)),
        "select lamp information without adopting candidate"
    );
    click!("next-light");
    click!("light-solo");
    check!(
        app.flow.layer == crate::workflow::Layer::Solo && matches!(app.editor, EditType::Light(1)),
        "show unique lighting volume"
    );
    click!("light-solo");
    click!(("choice", 1usize));
    ready!();
    check!(
        matches!(app.editor, EditType::Light(1)),
        "keep a selected light when inspecting a different candidate"
    );
    click!(("choice", best + 1));
    ready!();
    click!("lamp-map");
    check!(
        app.page == Page::Analyze && app.analysis.filter == 1,
        "jump to light beam coverage"
    );
    click!(("workspace", 0usize));
    click!(("review-kind", 0usize));
    check!(
        matches!(app.editor, EditType::Unit(_)) && app.analysis.filter == 0,
        "return from light viewer to camera coverage"
    );
    let before = app.editor.clone();
    let batches = app.gpu.sensor_batches;
    click!("next-cam");
    check!(before != app.editor, "cycle through camera mounts");
    check!(
        app.gpu.sensor_batches == batches,
        "reuse paused streams on inspection without another multi-camera render"
    );
    let EditType::Unit(slot) = app.editor else {
        anyhow::bail!("no camera selected")
    };
    let id = app.state.plan().units[slot].id.clone();
    click!(("mount", id.as_str()));
    check!(app.editor == EditType::Unit(slot), "select label on robot");
    press!(Key::B);
    check!(
        app.flow.layer == crate::workflow::Layer::Blind,
        "keyboard overlay"
    );
    press!(Key::B);
    click!(("cad-layer", 1usize));
    check!(
        app.flow.layer == crate::workflow::Layer::Blind,
        "show near blind points on layout"
    );
    click!("cad-point");
    send!();
    send!();
    send!();
    check!(
        app.analysis.diagnostic.is_some(),
        "inspect a blind point selected on the hull overlay"
    );
    let k = ("point-open", 1usize, 1usize);
    // Wait for dialog layout to settle before pressing. At 1× and 2× scales
    // the press and release should stay over the same row.
    let mut previous = target(k)?;
    for _ in 0..5 {
        send!();
        let now = target(k)?;
        if previous == now {
            break;
        }
        previous = now;
    }
    click!(k);
    check!(
        app.page == Page::Sim && app.flow.probe.is_some_and(|(k, _)| k == 1),
        "jump from point diagnostics to the raw frame"
    );
    click!(("jump-mount", 1usize));
    check!(
        app.page == Page::Layout && app.editor == EditType::Unit(1),
        "return to the diagnosed camera"
    );
    if app.flow.layer != crate::workflow::Layer::Blind {
        click!(("cad-layer", 1usize));
    }
    click!("cad-point");
    send!();
    send!();
    send!();
    click!("view-section");
    ready!();
    check!(
        app.page == Page::Analyze
            && app.analysis.mode == Surface::Horizontal
            && app.analysis.pinned.is_some(),
        "open the exact cross section from the 3D point"
    );
    let check_point = app.analysis.pinned;
    let section = app.analysis.settings.cut_z;
    click!(("workspace", 0usize));
    click!(("choice", 1usize));
    ready!();
    click!("recommended");
    ready!();
    check!(
        app.analysis.pinned == check_point && app.analysis.settings.cut_z == section,
        "keep the exact sample and custom slice across candidates"
    );
    click!(("cad-layer", 0usize));
    click!(("cam-action", 1i32));
    click!(("mount", id.as_str()));
    let old_az = app.view.editor.az;
    click!(("cad-layer", 2usize));
    check!(
        app.flow.layer == crate::workflow::Layer::Solo,
        "show areas exclusive to selected camera"
    );
    click!(("cad-layer", 3usize));
    check!(
        app.flow.layer == crate::workflow::Layer::Task,
        "overlay target surfaces"
    );
    click!(("cad-layer", 0usize));
    check!(
        app.view.editor.az == old_az,
        "restore previous view after geometry check"
    );
    click!("play-live");
    check!(app.sim.clock().playing, "animate the preview strip");
    click!("play-live");
    click!(("inline-preview", 1i32));
    check!(
        app.page == Page::Sim && app.leftcam == Some(slot),
        "open the selected raw feed from layout"
    );
    let reviewed = app.state.clone();
    click!(("signal", slot));
    check!(
        app.view.signal_loss == 1u32 << slot && app.state == reviewed,
        "simulate a lost video on a read-only candidate"
    );
    click!("loss-compare");
    check!(
        app.flow
            .frame_pair
            .as_ref()
            .is_some_and(|pair| &pair.plan == app.state.plan()),
        "compare frozen output against healthy signals of the same candidate"
    );
    click!("leave-pair");
    click!("restore-feeds");
    check!(
        app.view.signal_loss == 0 && app.state == reviewed,
        "restore all feeds without touching the candidate or search"
    );
    click!(("signal", slot));
    click!(("jump-mount", slot));
    check!(
        app.view.signal_loss == 0,
        "return to installation clears the signal test"
    );
    check!(
        app.page == Page::Layout && app.editor == EditType::Unit(slot),
        "return from video to its exact mount"
    );
    click!("match-altitude");
    check!(
        app.sim.pose.pos.z == app.state.plan().scenario.settings.altitude
            && app.view.radius == app.state.plan().scenario.settings.radius
            && !app.sim.clock().playing,
        "restore analysis altitude and radius"
    );
    click!(("workspace", 1usize));
    click!("compare-sim");
    check!(
        app.flow.frame_pair.is_some() && !app.sim.clock().playing,
        "freeze a synchronized comparison"
    );
    click!(("difference-mode", 1usize));
    check!(
        app.flow.frame_pair.as_ref().unwrap().wipe,
        "wipe comparison"
    );
    click!("leave-pair");
    check!(
        app.flow.frame_pair.is_none() && app.state.project().selection() == Some(best),
        "exit comparison without changing proposal"
    );
    click!(("mode", 2usize));
    check!(app.view.stitch == Stitch::Flat, "ground mosaic");
    click!(("mode", 3usize));
    check!(app.view.stitch == Stitch::Ring, "cylindrical panorama");
    click!(("mode", 0usize));
    check!(app.view.stitch == Stitch::Depth, "depth fusion");
    click!("media");
    check!(app.media.open, "open input configuration");
    click!(("media-tab", 1usize));
    check!(app.media.tab == 1, "inspect clock and channel status");
    click!(("media-tab", 2usize));
    check!(app.media.tab == 2, "view lossless recording options");
    click!("media-close");
    check!(!app.media.open, "close media");
    click!("seam-review");
    check!(
        app.seams.is_some() && !app.sim.clock().playing,
        "freeze a monitor frame and inspect contributors"
    );
    click!("auto-gain");
    send!();
    send!();
    check!(
        app.view
            .blend
            .gains
            .iter()
            .flatten()
            .all(|v| (0.65..=1.6).contains(v)),
        "clamp and recheck color gains"
    );
    click!(("seam-tab", 2usize));
    click!("seam-close");
    check!(app.seams.is_none(), "resume after checking registration");
    let az = app.view.scene.az;
    drag!("scene orbit", 45., 12.);
    check!(
        (app.view.scene.az - az).abs() > 0.05,
        "rotate underwater scene by dragging"
    );
    click!(("workspace", 0usize));
    click!("precision");
    check!(
        app.precision.is_some(),
        "open synchronized installation views"
    );
    click!(("precision-mode", 2usize));
    click!(("precision-layout", 2usize));
    click!(("precision-layout", 0usize));
    click!("tool-lights");
    check!(
        app.lighting.is_some(),
        "inspect light group from installation views"
    );
    click!("light-close");
    check!(
        app.lighting.is_none() && app.precision.is_some(),
        "return from illumination review"
    );
    click!("tool-back");
    check!(app.precision.is_none(), "return from installation views");
    click!("review-risk");
    check!(
        app.flow.review.is_some(),
        "inspect risk diagnostics without leaving layout"
    );
    click!(("risk-tab", 1usize));
    click!(("risk-tab", 2usize));
    click!(("risk-tab", 3usize));
    click!("risk-close");
    check!(app.flow.review.is_none(), "close risk dialog");
    click!("go-near");
    check!(
        app.page == Page::Analyze && app.analysis.mode == Surface::Near,
        "open the near-field blind spots from the summary"
    );
    click!("details");
    check!(app.page == Page::Layout, "return from details");
    let start_compare = app.state.clone();
    macro_rules! compare_ready {
        () => {{
            let started = Instant::now();
            while target(("cmp-layout", 0usize)).is_err() {
                ensure!(
                    started.elapsed() < Duration::from_secs(18),
                    "comparison not ready"
                );
                std::thread::sleep(Duration::from_millis(18));
                send!();
            }
            send!();
            send!();
        }};
    }
    click!("compare");
    compare_ready!();
    check!(
        target(("cmp-jump", 0usize)).is_ok(),
        "compare the same voxel coordinates and locate new coverage"
    );
    click!(("cmp-jump", 0usize));
    click!(("cmp-layout", 1usize));
    check!(
        target(("cmp-image", 1usize)).is_ok(),
        "show corresponding positions in two plans"
    );
    click!("cmp-up");
    click!(("cmp-measure", 1usize));
    click!(("cmp-surface", 1usize));
    click!(("cmp-measure", 2usize));
    click!(("cmp-surface", 4usize));
    click!(("cmp-measure", 3usize));
    click!(("cmp-layout", 0usize));
    check!(
        target(("cmp-image", 0usize)).is_ok() && app.state == start_compare,
        "change measures and backdrops without changing the project"
    );
    click!("cmp-video");
    check!(
        app.page == Page::Sim
            && app
                .flow
                .frame_pair
                .as_ref()
                .is_some_and(|p| p.plan.count() + 1 == app.state.plan().count())
            && app.state == start_compare,
        "inspect the exact same two plans in frozen video"
    );
    click!("pair-layout");
    click!("compare");
    compare_ready!();
    click!(("cmp-jump", 0usize));
    click!("cmp-diagnose");
    check!(
        app.analysis.diagnostic.is_some() && app.analysis.comparison.is_none(),
        "open current rig diagnostics from a changed location"
    );
    press!(Key::Escape);
    click!("compare");
    compare_ready!();
    click!(("cmp-jump", 0usize));
    click!(("cmp-raw", 1usize));
    check!(
        app.page == Page::Sim && app.flow.probe.is_some() && app.state == start_compare,
        "trace a newly covered point to the responsible camera image"
    );
    let eye = app.leftcam.unwrap();
    let point = app.flow.probe.unwrap().1;
    click!(("jump-mount", eye));
    check!(
        app.page == Page::Layout && app.flow.trace.is_some_and(|pin| pin.q == point),
        "preserve the original 3D point and show a sight line"
    );
    click!("trace-diagnose");
    check!(
        app.analysis.diagnostic == Some(point),
        "trace toolbar opens the selected 3D point"
    );
    press!(Key::Escape);
    check!(
        app.flow.trace.is_some() && app.analysis.diagnostic.is_none(),
        "closing point diagnostic preserves its trace"
    );
    click!("trace-raw");
    check!(
        app.page == Page::Sim && app.flow.probe == Some((eye, point)),
        "open raw view at the same normalized design location"
    );
    click!(("jump-mount", eye));
    click!("trace-close");
    check!(
        app.flow.trace.is_none() && app.page == Page::Layout,
        "dismiss only the spatial pin"
    );
    click!("compare");
    compare_ready!();
    click!("cmp-view");
    check!(
        app.page == Page::Layout
            && app.state.project().selection() == Some(best - 1)
            && app.state.project().plans.len() == start_compare.project().plans.len(),
        "view the reference in 3D without adoption"
    );
    ready!();
    click!("recommended");
    ready!();
    check!(
        app.state == start_compare,
        "restore recommended after comparison"
    );
    click!("isolate");
    check!(
        app.page == Page::Analyze && app.analysis.single.is_some(),
        "inspect the contribution of the selected camera"
    );
    click!("compare");
    send!();
    check!(
        app.analysis.comparison.is_some(),
        "open coverage comparison"
    );
    press!(Key::Escape);
    check!(
        app.analysis.comparison.is_none(),
        "dismiss comparison without a layout change"
    );
    click!("data");
    check!(
        (0..6usize).all(|i| target(("export-choice", i)).is_ok()),
        "offer both Word scopes, HTML, coordinates, assessment and complete project"
    );
    press!(Key::Escape);
    click!("places");
    check!(
        app.flow.table && app.page == Page::Analyze,
        "inspect mount coordinates"
    );
    click!(("install", 1usize));
    check!(
        app.editor == EditType::Unit(1) && app.page == Page::Layout,
        "return from coordinates to 3D"
    );
    let path = dir.join("test-project.uwv");
    app.store.export(app.state.project(), &path)?;
    let restored = app.store.import(&path)?;
    check!(
        restored == *app.state.project(),
        "project export and restore including studies and selection"
    );
    click!("accept");
    check!(
        app.state.project().plans.len() == 2
            && app.state.project().selection().is_none()
            && app.state.project().viewed_row(0).is_some(),
        "adopt as editable while preserving original results"
    );
    ready!();
    click!("move");
    check!(app.flow.editing, "edit camera poses");
    click!(("select", false, 1usize));
    let original = app.state.plan().units[1].clone();
    let anchor_fit = app.state.plan().scenario.fit;
    click!("precision");
    click!(("precision-layout", 2usize));
    drag!(("adjust", 0usize, original.id.as_str()), -16., 12.);
    check!(
        app.state.plan().units[1].pose.xyz != original.pose.xyz
            && app.state.plan().units[1].pose.xyz[2] == original.pose.xyz[2],
        "drag on XY plane preserves height"
    );
    click!(("history", 0i32));
    check!(
        app.precision.is_some() && app.state.plan().units[1] == original,
        "undo with four synchronized views still open"
    );
    click!(("precision-mode", 4usize));
    drag!(("ortho", 0usize), 62., 45.);
    check!(
        app.state.plan().scenario.rules.forbidden.len() == 1,
        "draw keep-out box"
    );
    click!(("history", 0i32));
    check!(
        app.state.plan().scenario.rules.forbidden.is_empty(),
        "undo drawing the exclusion"
    );
    click!("tool-back");
    drag!(("split", 0usize), 22., 0.);
    check!(
        app.splits[0] > 0. && app.store.splits()[0] == app.splits[0],
        "persist workstation pane widths"
    );
    app.splits[0] = 0.;
    app.store.set_split(0, 0.)?;
    send!();
    send!();
    drag!(("mount", original.id.as_str()), 6., -4.);
    let changed = &app.state.plan().units[1];
    check!(
        changed.pose.xyz != original.pose.xyz
            && changed.pose.angles == original.pose.angles
            && app
                .picker
                .as_ref()
                .unwrap()
                .within(Mounts::contact_mm(changed, anchor_fit) * 0.001, 0.0002),
        "drag along the shell with a fixed optical axis"
    );
    click!(("history", 0i32));
    check!(
        app.state.plan().units[1] == original,
        "one undo restores a multi-frame drag"
    );
    click!("pick position");
    check!(app.snap.is_some(), "enable surface placement");
    let before = app.state.plan().units[1].clone();
    click!("canvas");
    check!(
        app.state.plan().units[1] != before,
        "place a sensor on the actual mesh"
    );
    click!(("history", 0i32));
    check!(
        app.state.plan().units[1] == before && app.flow.editing,
        "undo the last position without leaving edit mode"
    );
    click!(("history", 1i32));
    ready!();
    check!(
        app.state.plan().units[1] != before
            && app
                .flow
                .edit_start
                .as_ref()
                .is_some_and(|s| s.plan.units[1] == before && s.near.is_some()),
        "redo with a baseline for this edit session"
    );
    click!(("workspace", 1usize));
    click!("compare-sim");
    check!(
        app.flow
            .frame_pair
            .as_ref()
            .is_some_and(|p| p.plan.units[1] == before),
        "compare a manual edit to the previous mounts"
    );
    click!("pair-layout");
    click!("restore-edit");
    ready!();
    check!(
        app.state.plan().units[1] == before && app.flow.editing,
        "restore the entire edit session"
    );
    click!("new-component");
    check!(
        app.state.plan().units.len() == count + 2,
        "add an extra mount for manual fitting"
    );
    click!("restore-edit");
    ready!();
    check!(
        app.state.plan().units.len() == count + 1
            && !matches!(app.editor,EditType::Unit(i) if i>count),
        "restore after selecting a newly added mount"
    );
    click!("done");
    ready!();
    check!(
        !app.flow.editing && app.analysis.report(&app.state).unwrap().near == near,
        "refresh original assessment after undo"
    );

    click!("catalog");
    click!(("device-types", 1usize));
    click!(("template", 1usize, 0usize));
    click!("optical");
    click!("save-template");
    check!(
        app.state.library.cameras[0].optical_mm.is_some()
            && app.state.plan().units[1].camera.optical_mm.is_none(),
        "edit a reusable template without changing installed lenses"
    );
    click!("update");
    check!(
        app.state.plan().units[1].camera.optical_mm.is_some()
            && app.state.project().viewed_row(0).unwrap().plan.units[1]
                .camera
                .optical_mm
                .is_none(),
        "apply batch edit only to current layout"
    );
    click!(("history", 0i32));
    check!(
        app.state.plan().units[1].camera.optical_mm.is_none(),
        "undo batch update"
    );
    click!(("history", 0i32));
    check!(
        app.state.library.cameras[0].optical_mm.is_none(),
        "undo device template update"
    );
    click!("optical");
    click!("leave-lib");
    check!(
        app.ask.is_some() && app.page == Page::Devices && app.model_pending(),
        "leaving the library protects unsaved parameters"
    );
    click!("draft-cancel");
    check!(
        app.ask.is_none() && app.page == Page::Devices && app.model_pending(),
        "cancel keeps the device draft"
    );
    click!(("device-types", 2usize));
    click!("draft-discard");
    check!(
        app.category == 2 && app.state.library.cameras[0].optical_mm.is_none(),
        "discard changes before selecting another type"
    );
    click!(("device-types", 1usize));
    click!("optical");
    click!("leave-lib");
    click!("draft-accept");
    check!(
        app.page == Page::Layout
            && app.state.library.cameras[0].optical_mm.is_some()
            && app.state.plan().units[1].camera.optical_mm.is_none(),
        "save and return without changing installed cameras"
    );
    click!(("history", 0i32));
    check!(
        app.state.library.cameras[0].optical_mm.is_none(),
        "undo the save-and-return action"
    );
    click!("catalog");
    click!(("device-types", 2usize));
    check!(app.category == 2, "switch to lamp catalog");
    click!("leave-lib");
    check!(app.page == Page::Layout, "return to the previous workspace");
    click!(("workspace", 1usize));
    click!("wall");
    check!(app.wall, "open the video wall");
    click!(("enable", 1usize));
    check!(
        !app.view.receiving(1) && app.state.plan().units[1].enabled,
        "mute one signal without changing the installed unit"
    );
    click!(("enable", 2usize));
    check!(app.view.signal_loss == 6, "mute multiple feeds together");
    click!(("enable", 1usize));
    check!(
        app.view.receiving(1) && !app.view.receiving(2),
        "restore only one feed"
    );
    click!("restore-feeds");
    check!(app.view.signal_loss == 0, "restore all from the wall");
    click!(("tile", 1usize));
    check!(app.focus == Some(Focus::Camera(1)), "expand one wall feed");
    click!("exit");
    click!("split");
    check!(!app.wall && app.focus.is_none(), "return to split view");
    click!("route");
    check!(
        app.sim.clock().mode == Mode::Route && app.sim.clock().playing,
        "run inspection path"
    );
    click!("play");
    check!(!app.sim.clock().playing, "pause playback");
    click!("step");
    check!(!app.sim.clock().playing, "single-step without resuming");
    click!("manual");
    check!(app.sim.clock().mode == Mode::Pilot, "manual piloting");
    press!(Key::Space);
    check!(!app.sim.clock().playing, "spacebar control");
    press!(Key::W);
    check!(app.sim.clock().playing, "motion key resumes manual pilot");
    press!(Key::Space);
    click!("profile");
    check!(app.profile.open, "open performance measurement view");
    click!(("quality-setting", 0usize));
    click!("start-trial");
    check!(app.profile.active.is_some(), "start a low-resolution trial");
    click!("stop-trial");
    check!(app.profile.active.is_none(), "cancel trial");
    click!("exit-meter");
    check!(
        !app.profile.open && app.page == Page::Sim,
        "restore live simulation"
    );
    click!("home");
    check!(app.page == Page::Project, "return to project manager");
    width = 1070.;
    height = 690.;
    send!();
    send!();
    send!();
    click!(("open-plan", 0usize));
    ready!();
    check!(
        app.page == Page::Layout && app.state.project().selection() == Some(best),
        "restore viewed candidate on a compact screen"
    );
    click!("edit-task");
    check!(
        app.page == Page::Setup && app.flow.setup.as_ref().unwrap().step == 2,
        "edit analysis options in place"
    );
    click!(("face-selection", 3usize));
    press!(Key::Escape);
    check!(
        app.page == Page::Layout
            && app.state.project().selection() == Some(best)
            && app.state.plan().scenario.mounts.faces[3],
        "dismiss constraint changes without losing work"
    );
    click!("coordinates");
    check!(
        app.page == Page::Analyze && app.flow.table,
        "compact layout table"
    );
    click!(("workspace", 0usize));
    click!(("inline-preview", 2i32));
    check!(
        app.page == Page::Sim && app.focus == Some(Focus::Fuse),
        "compact fusion preview in one click"
    );
    press!(Key::Escape);
    click!("home");
    click!("new-design");
    check!(
        app.page == Page::Setup && app.flow.setup.as_ref().unwrap().step == 1,
        "new plan reuses current hull"
    );
    click!("next");
    click!(("mission", 0usize));
    click!("manual");
    check!(
        app.page == Page::Layout
            && app.flow.editing
            && app.state.plan().scenario.settings.task == Surface::Wall,
        "manual layout path for a new design"
    );
    click!("save");
    check!(
        app.state == app.history.saved && app.state.project().viewed_row(0).is_some(),
        "manual save includes other results"
    );
    click!("home");
    click!("example");
    ready!();
    check!(
        app.state.plan().count() == 9 && app.state.project().study().unwrap().output.min == 8,
        "open reviewed example"
    );
    if std::env::args().any(|s| s == "--with-take") {
        let oldview = app.view.stitch;
        let old_quality = app.quality;
        click!(("workspace", 1usize));
        click!("record-media");
        check!(app.media.open && app.media.tab == 2, "open the take player");
        click!("play-take");
        ensure!(app.media.problem.is_empty(), "{}", app.media.problem);
        send!();
        check!(
            app.media
                .archive
                .as_ref()
                .is_some_and(|a| a.rows.len() == 30 && a.quality == 0)
                && app.view.stitch != Stitch::Depth,
            "open the ten-channel offline take without an external decoder"
        );
        app.media.pause();
        app.media.archive.as_mut().unwrap().seek(1_000_000);
        let begin = Instant::now();
        while app.media.archive.as_ref().is_some_and(|a| a.pending()) {
            send!();
            ensure!(begin.elapsed().as_secs() < 6, "offline seek timeout");
            std::thread::sleep(Duration::from_millis(5));
        }
        check!(
            app.media.archive.as_ref().unwrap().current == 15 && app.view.signal_loss == 0,
            "seek to a synchronized group at one second"
        );
        click!("media");
        click!(("media-tab", 1usize));
        check!(
            target("field-export").is_ok(),
            "offer the whole take timing audit"
        );
        let audit = app
            .media
            .audit()
            .context("missing recording clock audit")?
            .summary(None, app.state.plan(), app.quality);
        audit.write(&dir.join("take-clock.csv"))?;
        let value = serde_json::to_value(audit)?;
        check!(
            value["groups"] == 30
                && value["complete_groups"] == 30
                && value["channels"].as_array().unwrap().len() == 10,
            "verify recorded group counts and camera clock statistics"
        );
        click!("media-close");
        click!("disconnect");
        check!(
            !app.media.external() && app.quality == old_quality && app.view.stitch == oldview,
            "restore original renderer after playback"
        );
        click!(("workspace", 0usize));
        ready!();
    }
    if std::env::args().any(|s| s == "--with-media") {
        let saved_stitch = app.view.stitch;
        click!(("workspace", 1usize));
        click!("media");
        click!("media-demo");
        ensure!(app.media.problem.is_empty(), "{}", app.media.problem);
        click!("connect");
        ensure!(app.media.problem.is_empty(), "{}", app.media.problem);
        check!(
            app.media.external() && app.view.stitch != Stitch::Depth,
            "ten recorded camera feeds enter color-only fusion"
        );
        let start = Instant::now();
        while app.media.session.as_ref().is_some_and(|s| s.pts < 160_000) {
            std::thread::sleep(Duration::from_millis(12));
            send!();
            ensure!(start.elapsed().as_secs() < 12, "video decode timed out");
        }
        click!("play-media");
        check!(
            app.view.signal_loss == 0 && !app.media.playing(),
            "pause on synchronized frames"
        );
        click!("media");
        click!(("media-tab", 1usize));
        check!(target("field-export").is_ok(), "show input timing audit");
        let aud = app.media.audit().context("missing clock audit")?.summary(
            app.media.session.as_ref(),
            app.state.plan(),
            app.quality,
        );
        aud.write(&dir.join("sample-clock.json"))?;
        let data = serde_json::to_value(aud)?;
        check!(
            data["groups"] == data["complete_groups"]
                && data["spread_max_ms"] == 0.0
                && !data.to_string().contains(".mp4"),
            "verify ten-channel synchronization and private field report"
        );
        click!("media-close");
        let pts = app.media.session.as_ref().unwrap().pts;
        click!("next-media");
        check!(
            app.media.session.as_ref().unwrap().pts > pts,
            "advance to the next frame"
        );
        click!(("mode", 3usize));
        check!(
            app.view.stitch == Stitch::Ring,
            "reproject MP4 frames to cylinder"
        );
        click!("seam-review");
        check!(app.seams.is_some(), "inspect color-only image pairs");
        click!("seam-close");
        app.capture_dir = Some(dir.join("sample-capture"));
        app.dirty = true;
        send!();
        let photo = app
            .writer
            .take()
            .expect("snapshot task")
            .join()
            .expect("snapshot thread")?;
        let raw = std::fs::read_to_string(photo.join("frame.json"))?;
        let entry: serde_json::Value = serde_json::from_str(&raw)?;
        check!(
            !photo.join("scene.png").exists()
                && photo.join("fusion.png").exists()
                && entry["channels"][0]["pts_us"] == entry["pts_us"]
                && !raw.contains(".mp4"),
            "export video timestamps without an empty scene or input URLs"
        );
        app.begin_record(&dir.join("record-check"))?;
        let take = app.media.record.as_ref().unwrap().dir.clone();
        let start = Instant::now();
        while app.media.record.as_ref().is_some_and(|r| r.frames < 4) {
            std::thread::sleep(Duration::from_millis(12));
            send!();
            ensure!(start.elapsed().as_secs() < 10, "recording timed out");
        }
        click!("record-media");
        check!(
            app.media.record.is_none() && take.join("index.jsonl").is_file(),
            "stop recording and commit index"
        );
        // An incomplete trailing row is not a committed frame.
        let mut index = std::fs::OpenOptions::new()
            .append(true)
            .open(take.join("index.jsonl"))?;
        index.write_all(b"{")?;
        drop(index);
        app.open_take(&take.join(crate::record::FILE))?;
        send!();
        send!();
        check!(
            app.media
                .archive
                .as_ref()
                .is_some_and(|a| a.rows.len() >= 4),
            "read back the local take from the workspace"
        );
        click!(("mode", 2usize));
        check!(
            app.view.stitch == Stitch::Flat,
            "change projection on replay"
        );
        click!("disconnect");
        check!(
            !app.media.external() && app.view.stitch == saved_stitch,
            "return to original simulator settings"
        );
        click!(("workspace", 0usize));
        ready!();
    }
    click!(("choice", 0usize));
    ready!();
    click!("warnings");
    click!(("issue-device", 0usize, "L04"));
    check!(
        matches!(app.editor, EditType::Light(3)) && app.page == Page::Layout,
        "locate lamp implicated in an assembly warning"
    );
    click!(("choice", 2usize));
    ready!();
    let n = app.state.projects.len();
    click!("home");
    click!("example");
    check!(
        app.state.projects.len() == n,
        "reopen example without duplication"
    );
    ready!();
    let second = app.state.project().base().clone();
    click!("edit-task");
    app.flow.setup.as_mut().unwrap().scenario.cap = 1;
    click!("solve");
    ready!();
    let pr = app.state.project();
    check!(
        pr.selection().is_none()
            && pr.base().units == second.units
            && pr
                .study()
                .is_some_and(|s| s.output.rows.is_empty() && !s.output.message.is_empty()),
        "infeasible camera cap shows a reason and retains mounted units"
    );
    click!("retry-setup");
    check!(
        app.flow
            .setup
            .as_ref()
            .is_some_and(|w| w.scenario.cap == 1 && w.step == 2),
        "reopen constraints from empty results with previous settings"
    );
    app.flow.setup.as_mut().unwrap().scenario.cap = 12;
    click!("solve");
    check!(
        app.flow.request_search || app.analysis.busy(),
        "retry smart search after a failed constraint"
    );
    app.choose_plan(0);
    send!();
    ready!();
    check!(
        app.state.project().current == 0
            && app.state.plan().count() == 8
            && app
                .analysis
                .report(&app.state)
                .is_some_and(|r| r.passes(Surface::Wall)),
        "switching designs during search rejects obsolete results"
    );
    let before = app.state.clone();
    click!(("workspace", 1usize));
    click!("compare-sim");
    check!(
        app.flow.frame_pair.is_some(),
        "enter synchronized preview of the first plan"
    );
    app.choose_plan(1);
    send!();
    check!(
        app.flow.frame_pair.is_none()
            && !app.sim.clock().playing
            && app.sim.pose.pos.z == second.scenario.settings.altitude
            && app.state.project().plans[0] == before.project().plans[0],
        "reset timed comparison when switching the active plan"
    );
    click!("home");
    click!("open-vault");
    check!(app.vault.is_some(), "browse history at compact size");
    click!("create-mark");
    check!(
        app.store
            .checkpoints()?
            .iter()
            .any(|e| matches!(e.key, crate::archive::Key::Saved(_))),
        "pin a version"
    );
    let old = app.state.clone();
    click!("merge-project");
    check!(
        app.vault.is_none()
            && app.state.projects.len() == old.projects.len() + 1
            && app.state.projects.starts_with(&old.projects),
        "restore selected project without replacing any existing one"
    );
    click!("open-vault");
    click!("remove-version");
    click!("keep-version");
    check!(app.vault.is_some(), "cancel removal of a named version");
    click!("history-close");
    check!(app.vault.is_none(), "close history");
    TARGETS.with(|t| *t.borrow_mut() = None);
    Ok(())
}

/// Native window regression pass. Capture only this application's swap chain.
/// All screens use the same render path, styles and OS scale as normal startup.
struct UiAudit {
    index: usize,
    settle: usize,
    waiting: bool,
    started: std::time::Instant,
}
impl UiAudit {
    fn new() -> Self {
        Self {
            index: 0,
            settle: 0,
            waiting: false,
            started: std::time::Instant::now(),
        }
    }
    fn draw(&mut self, app: &mut Studio, dir: &Path, ctx: &Context) {
        const SCREENS: [&str; 11] = [
            "home",
            "layout",
            "analysis",
            "sim",
            "pair",
            "edit",
            "devices",
            "setup",
            "help",
            "loss",
            "outage-pair",
        ];
        assert!(
            self.started.elapsed().as_secs() < 75,
            "native audit timed out at {}",
            self.index
        );
        if self.settle == 0 {
            match self.index {
                0 => {
                    app.state = crate::model::Workspace {
                        projects: vec![crate::samples::reference().expect("reference project")],
                        ..Default::default()
                    };
                    app.switch(Page::Project);
                    app.changed_plan();
                    app.save_data(false);
                    app.align_analysis_scene();
                }
                1 => app.switch(Page::Layout),
                2 => app.see_map(crate::analysis::Surface::Horizontal),
                3 => app.review_view(Page::Sim),
                4 => app.pair_start(),
                5 => {
                    app.review_view(Page::Layout);
                    app.accept_preview(true);
                    app.notice = None;
                    app.fovs = 1;
                }
                6 => {
                    app.switch(Page::Devices);
                    app.category = 1;
                }
                7 => {
                    app.switch(Page::Layout);
                    app.wizard(crate::workflow::Purpose::Settings);
                }
                8 => {
                    app.leave_wizard();
                    app.help = true;
                }
                9 => {
                    app.help = false;
                    app.review_view(Page::Sim);
                    app.view.signal_loss = 18;
                    app.leftcam = None;
                    app.dirty = true;
                }
                10 => {
                    app.pair_start();
                }
                _ => {}
            }
        }
        app.show(ctx);
        if self.index >= SCREENS.len() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.settle += 1;
        if self.waiting {
            let image = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(img) = image {
                let bytes: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
                verify::png(
                    &dir.join(format!("window-{}.png", SCREENS[self.index])),
                    img.width() as u32,
                    img.height() as u32,
                    &bytes,
                )
                .expect("save app screenshot");
                self.index += 1;
                self.waiting = false;
                self.settle = 0;
                if self.index == SCREENS.len() {
                    std::fs::write(
                        dir.join("window-ui.txt"),
                        format!(
                            "{}\n{} x {} physical pixels / {:.2} pixels per point\n{} screens\n",
                            app.board,
                            img.width(),
                            img.height(),
                            ctx.pixels_per_point(),
                            SCREENS.len()
                        ),
                    )
                    .expect("window audit");
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        } else if self.settle >= 6
            && (!matches!(self.index, 1 | 2 | 5 | 9) || app.analysis.report(&app.state).is_some())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            self.waiting = true;
        }
        ctx.request_repaint();
    }
}

pub struct DesktopTest {
    audit: Option<UiAudit>,
    app: Studio,
    dir: std::path::PathBuf,
    start: std::time::Instant,
    frame0: u64,
    intervals: Vec<f64>,
    last: std::time::Instant,
    ui_frames: u64,
    seconds: u32,
}
impl DesktopTest {
    pub fn new(app: Studio, dir: std::path::PathBuf, seconds: u32) -> Self {
        let start = std::time::Instant::now();
        Self {
            app,
            dir,
            start,
            frame0: 0,
            audit: std::env::args()
                .any(|arg| arg == "--audit-ui")
                .then(UiAudit::new),
            intervals: vec![],
            last: start,
            ui_frames: 0,
            seconds,
        }
    }
}
impl eframe::App for DesktopTest {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        crate::theme::fit_client(ctx);
        if let Some(a) = &mut self.audit {
            a.draw(&mut self.app, &self.dir, ctx);
            return;
        }
        if !self.app.sim.clock().playing && self.app.sim.clock().mode == crate::sim::Mode::Replay {
            self.app.sim.reset(crate::sim::Mode::Replay);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(150));
        let gpu = self.app.gpu.frames;
        self.app.show(ctx);
        if self.app.profile.open {
            if self.app.profile.active.is_none() {
                self.app
                    .profile
                    .verify_export(&self.dir)
                    .expect("benchmark results");
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        let now = std::time::Instant::now();
        let elapsed = now - self.start;
        if elapsed.as_secs_f64() < 1.0 || self.frame0 == 0 {
            self.frame0 = self.app.gpu.frames;
            self.last = now;
        } else {
            self.ui_frames += 1;
            if self.app.gpu.frames != gpu {
                self.intervals.push((now - self.last).as_secs_f64() * 1000.);
                self.last = now;
            }
        }
        if elapsed.as_secs_f64() >= 1. + self.seconds as f64 {
            self.intervals.sort_by(f64::total_cmp);
            let n = self.intervals.len();
            let info = format!(
                "{}\n{} / {} / {:?}\n{}x{} per sensor, {} feeds + RGB-D + scene, {:.2} s, {} ui frames\n{} GPU submissions, {:.2} fps mean; median {:.2} ms, p95 {:.2} ms\n",
                self.app.board,
                self.app.state.project().name,
                self.app.state.plan().name,
                self.app.sim.clock().mode,
                self.app.gpu.streams.w,
                self.app.gpu.streams.h,
                self.app.state.plan().units.len(),
                elapsed.as_secs_f64() - 1.,
                self.ui_frames,
                n,
                n as f64 / (elapsed.as_secs_f64() - 1.),
                self.intervals.get(n / 2).unwrap_or(&0.),
                self.intervals.get(n * 95 / 100).unwrap_or(&0.)
            );
            std::fs::write(self.dir.join("desktop.txt"), info).expect("window test output");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

fn draw_ui(
    ctx: &Context,
    app: &mut Studio,
    rs: &RenderState,
    tex: &Texture,
    sim_time: f64,
    events: Vec<egui::Event>,
) {
    let (w, h) = (tex.width(), tex.height());
    let output = ctx.run(
        RawInput {
            system_theme: Some(egui::Theme::Light),
            time: Some(sim_time),
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32))),
            ..Default::default()
        },
        |ctx| {
            app.show(ctx);
            if app.offline_animation
                && let Some((at, press)) =
                    ctx.input(|i| i.pointer.hover_pos().map(|p| (p, i.pointer.primary_down())))
            {
                let p = ctx.debug_painter();
                let white = egui::Color32::WHITE;
                let blue = egui::Color32::from_rgb(90, 178, 255);
                if press {
                    p.circle_filled(at, 16., blue.gamma_multiply(0.34));
                    p.circle_stroke(at, 14., egui::Stroke::new(2_f32, blue));
                }
                let shape = [
                    at,
                    at + vec2(2., 18.),
                    at + vec2(6.8, 12.4),
                    at + vec2(11., 20.),
                    at + vec2(14., 18.),
                    at + vec2(10., 10.),
                    at + vec2(17., 10.),
                ];
                let stroke = egui::Stroke::new(1.4_f32, egui::Color32::from_rgb(8, 21, 36));
                p.add(egui::Shape::convex_polygon(
                    vec![shape[2], shape[3], shape[4], shape[5]],
                    white,
                    stroke,
                ));
                p.add(egui::Shape::convex_polygon(
                    vec![shape[0], shape[1], shape[2], shape[5], shape[6]],
                    white,
                    stroke,
                ));
            }
        },
    );
    let jobs = ctx.tessellate(output.shapes, 1.);
    let screen = ScreenDescriptor {
        size_in_pixels: [w, h],
        pixels_per_point: 1.,
    };
    let mut renderer = rs.renderer.write();
    for (id, t) in &output.textures_delta.set {
        renderer.update_texture(&rs.device, &rs.queue, *id, t);
    }
    let mut enc = rs.device.create_command_encoder(&Default::default());
    let cmds = renderer.update_buffers(&rs.device, &rs.queue, &mut enc, &jobs, &screen);
    {
        let view = tex.create_view(&Default::default());
        let pass = enc.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        renderer.render(&mut pass.forget_lifetime(), &jobs, &screen);
    }
    rs.queue.submit(cmds.into_iter().chain([enc.finish()]));
    for id in &output.textures_delta.free {
        renderer.free_texture(id)
    }
}

// The walkthrough uses the production widgets and the real solver. Pointer
// events are scoped to this offscreen egui instance, never the OS desktop.
struct Walkthrough {
    ctx: Context,
    rs: RenderState,
    app: Studio,
    tex: Texture,
    file: Option<std::io::BufWriter<Box<dyn std::io::Write>>>,
    encoder: Option<std::process::Child>,
    frame: usize,
    cursor: Pos2,
    captions: Vec<(usize, String)>,
}
impl Drop for Walkthrough {
    fn drop(&mut self) {
        drop(self.file.take());
        if let Some(mut c) = self.encoder.take() {
            let _ = c.wait();
        }
    }
}
impl Walkthrough {
    fn frame(&mut self, press: Option<bool>) -> anyhow::Result<()> {
        use std::io::Write;
        let mut events = vec![egui::Event::PointerMoved(self.cursor)];
        if let Some(pressed) = press {
            events.push(egui::Event::PointerButton {
                pos: self.cursor,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        TARGETS.with(|t| t.borrow_mut().as_mut().unwrap().clear());
        let time = self.ctx.input(|i| i.time) + 1. / 24.;
        if self.app.sim.clock().playing {
            self.app.dirty = true;
        }
        draw_ui(&self.ctx, &mut self.app, &self.rs, &self.tex, time, events);
        let mut bytes = verify::read(&self.rs.device, &self.rs.queue, &self.tex, 0)?;
        if matches!(
            self.rs.target_format,
            TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb
        ) {
            for px in bytes.as_chunks_mut::<4>().0 {
                px.swap(0, 2)
            }
        }
        self.file
            .as_mut()
            .context("录制已关闭")?
            .write_all(&bytes)?;
        self.frame += 1;
        Ok(())
    }
    fn hold(&mut self, n: usize) -> anyhow::Result<()> {
        for _ in 0..n {
            self.frame(None)?;
        }
        Ok(())
    }
    fn move_to(&mut self, end: Pos2, n: usize) -> anyhow::Result<()> {
        let start = self.cursor;
        for i in 1..=n {
            let t = 0.5 - 0.5 * (std::f32::consts::PI * (i as f32 / n as f32)).cos();
            self.cursor = start.lerp(end, t);
            self.frame(None)?;
        }
        Ok(())
    }
    fn click(&mut self, key: impl std::hash::Hash + std::fmt::Debug) -> anyhow::Result<()> {
        let end = target(&key)?.center();
        self.move_to(
            end,
            if self.cursor.distance(end) < 350. {
                10
            } else {
                16
            },
        )?;
        self.frame(Some(true))?;
        self.hold(2)?;
        self.frame(Some(false))?;
        self.hold(3)
    }
    fn wait_result(&mut self) -> anyhow::Result<()> {
        let now = std::time::Instant::now();
        while self.app.analysis.busy()
            || self.app.analysis.report(&self.app.state).is_none()
            || self.app.flow.request_review
            || self.app.flow.request_search
        {
            ensure!(
                now.elapsed().as_secs() < 55,
                "analysis timeout {:?} {}",
                self.app.page,
                self.app.analysis.progress
            );
            let start = std::time::Instant::now();
            self.frame(None)?;
            std::thread::sleep(
                std::time::Duration::from_millis(38).saturating_sub(start.elapsed()),
            );
        }
        self.hold(3)
    }
    fn caption(&mut self, text: &str) {
        self.captions.push((self.frame, text.to_string()));
    }
    fn end(&mut self, dir: &Path) -> anyhow::Result<()> {
        use std::io::Write;
        if let Some(mut f) = self.file.take() {
            f.flush()?;
            drop(f);
        }
        if let Some(mut c) = self.encoder.take() {
            ensure!(c.wait()?.success(), "演示编码失败");
        }
        self.caption("");
        let stamp = |frame: usize| {
            let ms = frame * 1000 / 24;
            format!(
                "{:02}:{:02}:{:02},{:03}",
                ms / 3600000,
                ms / 60000 % 60,
                ms / 1000 % 60,
                ms % 1000
            )
        };
        let mut text = String::new();
        for (i, pair) in self.captions.windows(2).enumerate() {
            text.push_str(&format!(
                "{}\n{} --> {}\n{}\n\n",
                i + 1,
                stamp(pair[0].0),
                stamp(pair[1].0),
                pair[0].1
            ));
        }
        std::fs::write(dir.join("tour.srt"), text)?;
        TARGETS.with(|t| *t.borrow_mut() = None);
        Ok(())
    }
}
pub fn tour(dir: &Path, quality: usize) -> anyhow::Result<()> {
    use crate::analysis::Surface;
    std::fs::create_dir_all(dir)?;
    let ins = Instance::new(&InstanceDescriptor::from_env_or_default());
    let rs = pollster::block_on(RenderState::create(
        &Default::default(),
        &ins,
        None,
        Default::default(),
    ))?;
    let ctx = Context::default();
    let mut app = Studio::new(&ctx, rs.clone(), &dir.join("tour-fixtures"), Some(quality))?;
    app.state = crate::model::Workspace {
        projects: vec![crate::samples::reference()?],
        ..Default::default()
    };
    app.flow = Default::default();
    app.changed_plan();
    app.align_analysis_scene();
    app.save_data(false);
    app.offline_animation = true;
    let tex = rs.device.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d {
            width: 1440,
            height: 900,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: rs.target_format,
        usage: TextureUsages::COPY_SRC | TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    for i in 0..6 {
        draw_ui(&ctx, &mut app, &rs, &tex, 0.05 * (i + 1) as f64, vec![]);
    }
    TARGETS.with(|t| *t.borrow_mut() = Some(Default::default()));
    let mut encoder = None;
    let output: Box<dyn std::io::Write> = if std::env::args().any(|arg| arg == "--encode-tour") {
        use std::process::Stdio;
        let mut ff = crate::decoder::quiet(&crate::decoder::ffmpeg()?);
        let mut proc = ff
            .args([
                "-hide_banner",
                "-nostdin",
                "-y",
                "-loglevel",
                "error",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-s:v",
                "1440x900",
                "-framerate",
                "24",
                "-i",
                "pipe:0",
                "-an",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-preset",
                "fast",
                "-crf",
                "17",
                "-threads",
                "4",
                "-movflags",
                "+faststart",
            ])
            .arg(dir.join("screen.mp4"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        let pipe = proc.stdin.take().context("无法初始化演示录制")?;
        encoder = Some(proc);
        Box::new(pipe)
    } else {
        Box::new(std::fs::File::create(dir.join("tour.rgba"))?)
    };
    let mut w = Walkthrough {
        ctx,
        rs,
        app,
        tex,
        frame: 0,
        cursor: egui::pos2(958., 91.),
        captions: vec![],
        file: Some(std::io::BufWriter::new(output)),
        encoder,
    };
    w.caption("从工程中心新建一个全方向覆盖工程");
    w.hold(32)?;
    w.click("new-project")?;
    w.app
        .flow
        .setup
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("setup unavailable"))?
        .title = "管线巡检 · 全方向验证".into();
    w.move_to(egui::pos2(498., 337.), 16)?;
    w.hold(18)?;
    w.caption("选择机体、环视镜头、独立主视相机和补光灯");
    w.click("next")?;
    w.move_to(egui::pos2(553., 363.), 16)?;
    w.hold(22)?;
    w.click("next")?;
    w.caption("指定目标面、可用安装面、台数上限和近场盲区阈值");
    w.move_to(egui::pos2(440., 249.), 14)?;
    w.hold(16)?;
    w.click(("setup-3d", 1usize))?;
    w.hold(17)?;
    w.click(("setup-3d", 0usize))?;
    w.caption("从空白环视布局开始搜索，保留主机和补光灯");
    w.click("solve")?;
    w.wait_result()?;
    let best = w
        .app
        .state
        .project()
        .selection()
        .ok_or_else(|| anyhow::anyhow!("no recommendation"))?;
    let total = w.app.state.plan().count();
    let minimum = w.app.state.project().study().unwrap().output.min;
    ensure!(
        best > 0 && total > minimum,
        "expected a near-field tradeoff"
    );
    w.caption(&format!(
        "目标面最少 {minimum} 台，近场盲区要求下推荐 {total} 台"
    ));
    w.move_to(egui::pos2(817., 546.), 15)?;
    w.hold(13)?;
    w.click(("choice", 1usize))?;
    w.wait_result()?;
    w.hold(25)?;
    w.click("recommended")?;
    w.wait_result()?;
    ensure!(
        w.app.state.project().selection() == Some(best),
        "recommendation shortcut"
    );
    w.caption("分层查看贴壳盲区，模拟任一相机中断");
    w.click("review-risk")?;
    w.hold(38)?;
    w.click(("risk-tab", 1usize))?;
    w.hold(43)?;
    w.caption("对照相机重叠和台数变化，综合判断安装收益");
    w.click(("risk-tab", 2usize))?;
    w.hold(33)?;
    w.click(("risk-tab", 3usize))?;
    w.hold(42)?;
    w.click("risk-close")?;
    w.caption("精密布置联动四个视图，按剖面检查安装空间");
    w.click("precision")?;
    w.hold(26)?;
    w.click(("precision-mode", 2usize))?;
    w.hold(38)?;
    w.caption("计算直接照度，按亮度、角度和功耗优化补光");
    w.click("tool-lights")?;
    let start = std::time::Instant::now();
    while target("light-solve").is_err() {
        ensure!(start.elapsed().as_secs() < 60, "light estimation timeout");
        w.frame(None)?;
    }
    w.hold(13)?;
    w.click("light-solve")?;
    let start = std::time::Instant::now();
    while !w.app.lighting.as_ref().is_some_and(|l| l.ready()) {
        ensure!(start.elapsed().as_secs() < 90, "light optimization timeout");
        let tick = std::time::Instant::now();
        w.frame(None)?;
        std::thread::sleep(std::time::Duration::from_millis(38).saturating_sub(tick.elapsed()));
    }
    w.caption("比较可见且照度达标的比例，同时检查遮挡");
    w.hold(53)?;
    w.click("light-close")?;
    w.click("tool-back")?;
    w.caption("比较相邻台数，绿色为新增可见，橙色为失去的区域");
    w.click("compare")?;
    let started = std::time::Instant::now();
    while target(("cmp-layout", 0usize)).is_err() {
        ensure!(started.elapsed().as_secs() < 30, "comparison not ready");
        w.frame(None)?;
    }
    w.hold(27)?;
    w.click(("cmp-layout", 1usize))?;
    w.hold(27)?;
    w.click(("cmp-layout", 0usize))?;
    w.caption("找到新增区域，查看对它有贡献的相机");
    w.click(("cmp-jump", 0usize))?;
    w.hold(18)?;
    w.click(("cmp-locate", 1usize))?;
    ensure!(w.app.flow.trace.is_some(), "expected a marked camera point");
    w.caption("同一个空间点在安装图与镜头画面同步标记");
    w.hold(27)?;
    w.click("trace-raw")?;
    w.hold(36)?;
    let traced = w
        .app
        .leftcam
        .ok_or_else(|| anyhow::anyhow!("no traced camera"))?;
    w.click(("jump-mount", traced))?;
    w.hold(16)?;
    w.click("trace-close")?;
    w.caption("旋转查看安装位置，红点表示近场盲区");
    let canvas = target("canvas")?;
    w.move_to(canvas.center_bottom() - vec2(0., 45.), 13)?;
    w.frame(Some(true))?;
    w.move_to(w.cursor + vec2(108., -21.), 27)?;
    w.frame(Some(false))?;
    w.click(("cad-layer", 1usize))?;
    w.hold(26)?;
    w.click(("cad-layer", 2usize))?;
    w.caption("查看只有所选环视相机能看到的近场区域");
    w.hold(20)?;
    w.click(("cad-layer", 0usize))?;
    w.click(("cad-fov", 1usize))?;
    w.hold(12)?;
    w.click("next-cam")?;
    w.caption("更换机位，所选视场和下方原图随之更新");
    w.hold(19)?;
    w.click("play-live")?;
    w.hold(21)?;
    w.click(("inline-preview", 1i32))?;
    ensure!(
        w.app.page == Page::Sim && w.app.leftcam.is_some(),
        "no raw frame"
    );
    w.caption("展开所选相机，与同一时刻的环视融合结果核对");
    w.hold(43)?;
    w.click("external")?;
    w.move_to(egui::pos2(592., 474.), 18)?;
    w.frame(Some(true))?;
    w.move_to(w.cursor - vec2(128., 62.), 42)?;
    w.frame(Some(false))?;
    w.caption("逐帧演示巡检路线，切换到同步视频墙");
    w.hold(12)?;
    w.click("wall")?;
    w.hold(48)?;
    w.click(("tile", total))?;
    w.caption("放大前向变焦主相机，返回驾驶视图查看融合");
    w.hold(38)?;
    w.click("exit")?;
    let test_slot = w
        .app
        .state
        .plan()
        .units
        .iter()
        .position(|u| !u.main && u.label.contains("腹"))
        .unwrap_or(1);
    w.caption("点击视频墙的信号开关，模拟输入中断");
    w.click(("enable", test_slot))?;
    ensure!(w.app.view.signal_loss != 0, "signal toggle did not run");
    w.hold(24)?;
    w.click("loss-compare")?;
    w.caption("对照同一时刻的完整输入，核对新增盲区");
    w.hold(52)?;
    w.click("leave-pair")?;
    w.click("restore-feeds")?;
    ensure!(
        w.app.view.signal_loss == 0 && w.app.state.project().selection() == Some(best),
        "signal loss changed layout"
    );
    w.caption("恢复全部信号，已保存的机位和候选保持不变");
    w.hold(13)?;
    w.click("split")?;
    w.click(("mode", 2usize))?;
    w.caption("切换鸟瞰和仿真深度融合");
    w.hold(28)?;
    w.click(("mode", 0usize))?;
    w.hold(20)?;
    w.caption("冻结画面，检查拼接区的色差与相邻镜头");
    w.click("seam-review")?;
    w.hold(30)?;
    w.click("auto-gain")?;
    w.hold(24)?;
    w.click(("seam-tab", 2usize))?;
    w.hold(38)?;
    w.click("seam-close")?;
    w.click("compare-sim")?;
    ensure!(w.app.flow.frame_pair.is_some(), "no frame comparison");
    w.caption("冻结同一帧，对比两套机位的成像差异");
    w.hold(30)?;
    w.click(("difference-mode", 1usize))?;
    let area = target("wipe-area")?;
    w.move_to(area.center(), 18)?;
    w.frame(Some(true))?;
    w.move_to(area.center() - vec2(area.width() * 0.33, 0.), 22)?;
    w.move_to(area.center() + vec2(area.width() * 0.31, 0.), 34)?;
    w.frame(Some(false))?;
    w.click("pair-layout")?;
    w.hold(10)?;
    w.caption("在分析详情核对覆盖图、近场剖面和安装清单");
    w.click("details")?;
    w.hold(20)?;
    w.click(("analysis-view", Surface::Horizontal.name()))?;
    w.hold(26)?;
    w.click("places")?;
    w.hold(26)?;
    w.click(("install", 1usize))?;
    w.caption("点击清单回到机位，采用后单独调整副本");
    w.hold(16)?;
    w.click("move")?;
    w.wait_result()?;
    ensure!(w.app.flow.editing, "expected equipment editor");
    w.app.notice = None;
    w.hold(22)?;
    let id = w.app.state.plan().units[1].id.clone();
    let at = target(("mount", id.as_str()))?.center();
    w.move_to(at, 17)?;
    w.frame(Some(true))?;
    w.move_to(at + vec2(12., -9.), 21)?;
    w.frame(Some(false))?;
    w.wait_result()?;
    w.caption("沿机壳微调，查看盲区变化，也可还原本次调整");
    w.hold(25)?;
    w.click("restore-edit")?;
    w.wait_result()?;
    w.app.notice = None;
    w.click("done")?;
    w.wait_result()?;
    w.hold(28)?;
    w.click("details")?;
    w.hold(12)?;
    w.caption("导出当前方案或整个工程的 Word 评估报告");
    w.click("data")?;
    w.move_to(target(("export-choice", 1usize))?.center(), 18)?;
    w.hold(34)?;
    w.move_to(egui::pos2(308., 104.), 16)?;
    w.frame(Some(true))?;
    w.frame(Some(false))?;
    w.hold(5)?;
    if std::env::args().any(|s| s == "--with-take") {
        w.click(("workspace", 1usize))?;
        w.caption("按相机编号绑定本地视频或 RTSP 网络流");
        w.click("media")?;
        w.hold(45)?;
        w.caption("无需额外解码软件，直接播放随包十路录像");
        w.click(("media-tab", 2usize))?;
        w.hold(24)?;
        w.click("play-take")?;
        ensure!(w.app.media.archive.is_some(), "no offline take");
        w.hold(46)?;
        w.caption("查看各路时间差，导出整段录像的复测记录");
        w.click("media")?;
        w.click(("media-tab", 1usize))?;
        w.move_to(target("field-export")?.center(), 18)?;
        w.hold(30)?;
        w.click("media-close")?;
        w.click("disconnect")?;
    }
    w.caption("在工程中心保存版本，换电脑时使用备份与恢复");
    w.click("home")?;
    w.hold(10)?;
    w.click("open-vault")?;
    w.hold(20)?;
    w.click("create-mark")?;
    w.hold(45)?;
    w.end(dir)
}
