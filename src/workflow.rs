//! The project owns the saved layouts and each layout's latest verified search.
//! Selection is independent from acceptance. All three views consume Project::plan().
use crate::{analysis::Surface, app::*, model::*, sim::*, solver::Fit};

pub fn task_name(task: Surface) -> &'static str {
    match task {
        Surface::All => "全方向覆盖",
        Surface::Wall => "水平环视",
        Surface::Floor => "海底作业",
        Surface::Sphere => "球面覆盖",
        Surface::Near => "近场全覆盖",
        _ => task.name(),
    }
}
pub fn fit_label(fit: Fit) -> &'static str {
    match fit {
        Fit::Half => "半嵌入",
        Fit::Exposed => "外置",
        Fit::Flush => "内嵌",
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Purpose {
    Project,
    Plan,
    Settings,
}
#[derive(Clone)]
pub struct Setup {
    pub purpose: Purpose,
    pub step: usize,
    pub return_to: Page,
    pub title: String,
    pub robot: Robot,
    pub lens: Camera,
    pub primary: Option<Camera>,
    pub lamp: Option<Light>,
    pub scenario: Scenario,
    pub original_orbit: Orbit,
    pub advanced: bool,
    pub faces: bool,
    pub focus_name: bool,
}
impl Setup {
    pub fn new(st: &Workspace, purpose: Purpose, return_to: Page, original_orbit: Orbit) -> Self {
        let pr = st.project();
        let active = &pr.base().scenario;
        let edit = purpose == Purpose::Settings;
        let single = purpose == Purpose::Plan;
        let lib = &st.library;
        let mut scenario = if edit {
            active.clone()
        } else {
            Scenario::default()
        };
        if !edit {
            scenario.settings.task = Surface::All;
            scenario.cap = 12;
        }
        let name = if edit {
            pr.base().name.clone()
        } else if single {
            pr.unique_name("新方案")
        } else {
            let mut idx = st.projects.len();
            loop {
                let t = format!("视觉工程 {idx:02}");
                if !st.projects.iter().any(|p| p.name == t) {
                    break t;
                }
                idx += 1;
            }
        };
        let lens = scenario
            .lens
            .clone()
            .or_else(|| {
                lib.cameras
                    .iter()
                    .find(|c| c.name == scenario.camera)
                    .cloned()
            })
            .or_else(|| lib.cameras.iter().find(|c| !c.zoom).cloned())
            .or_else(|| lib.cameras.first().cloned())
            .unwrap_or_else(Camera::wide);
        Self {
            purpose,
            step: if edit {
                2
            } else if single {
                1
            } else {
                0
            },
            return_to,
            title: name,
            robot: pr.robot.clone(),
            lens,
            primary: lib.cameras.iter().find(|c| c.zoom).cloned(),
            lamp: lib.lights.first().cloned(),
            scenario,
            original_orbit,
            advanced: false,
            faces: false,
            focus_name: !edit,
        }
    }
    pub fn config(&self) -> Scenario {
        let mut s = self.scenario.clone();
        s.camera = self.lens.name.clone();
        s.lens = Some(self.lens.clone());
        s.settings.zoom = 1.;
        s.settings.lamp_on = true;
        s
    }
    pub fn plan(&self, base: &Plan) -> Plan {
        let mut p = if self.purpose == Purpose::Settings {
            base.clone()
        } else {
            let mut p = Plan::preset(self.scenario.settings.task != Surface::Wall);
            // The search places all surround cameras. Only optional fixed
            // equipment is installed in a fresh project before the search.
            p.units.retain(|u| u.main && self.primary.is_some());
            if let Some(c) = &self.primary {
                for u in &mut p.units {
                    u.camera = c.clone();
                    u.label = if c.zoom {
                        "前向变焦"
                    } else {
                        "前向主视"
                    }
                    .into();
                }
            }
            match self.lamp.as_ref() {
                Some(l) => {
                    for lamp in &mut p.lamps {
                        lamp.light = l.clone();
                    }
                }
                None => p.lamps.clear(),
            }
            p.resize(&Robot::default(), &self.robot);
            p.name = if self.purpose == Purpose::Plan {
                self.title.trim().to_owned()
            } else {
                task_name(self.scenario.settings.task).into()
            };
            p
        };
        p.scenario = self.config();
        p
    }
    pub fn preview(&self, st: &Workspace) -> Project {
        let mut plan = self.plan(st.project().base());
        if self.step == 0 {
            plan.units.clear();
            plan.lamps.clear();
        }
        Project::single(self.title.clone(), self.robot.clone(), plan)
    }
    pub fn can_advance(&self, st: &Workspace) -> Result<(), String> {
        if self.title.trim().is_empty() && self.purpose != Purpose::Settings {
            return Err("请输入名称".into());
        }
        if self.purpose == Purpose::Project
            && st.projects.iter().any(|p| p.name == self.title.trim())
        {
            return Err("工程名称已存在，请换一个名称".into());
        }
        if self.purpose == Purpose::Plan
            && st
                .project()
                .plans
                .iter()
                .any(|p| p.name == self.title.trim())
        {
            return Err("方案名称已存在，请换一个名称".into());
        }
        if self.step >= 1
            && self.purpose != Purpose::Settings
            && !st.library.cameras.contains(&self.lens)
        {
            return Err("请从设备库选择一个环视型号".into());
        }
        if self.step == 2 {
            let p = self.plan(st.project().base());
            let fixed = p
                .units
                .iter()
                .filter(|u| u.locked && u.enabled && !u.main)
                .count();
            if self.scenario.cap < fixed {
                return Err(format!("已有 {fixed} 台环视相机锁定，请提高台数上限"));
            }
            if self.scenario.mounts.active() == 0 {
                return Err("请保留至少一个可用安装面".into());
            }
            let s = self.scenario.settings;
            self.scenario.rules.check(&s).map_err(|e| e.to_string())?;
            let dims = (self.robot.scale() + bevy_math::Vec3::splat(2. * s.outer)) / s.pitch;
            if (dims - bevy_math::Vec3::splat(1e-4))
                .ceil()
                .max(bevy_math::Vec3::ONE)
                .element_product()
                > 1500000.
            {
                return Err("近场超过 150 万格，请在采样设置中增大步长".into());
            }
            if s.task.list().contains(&Surface::Floor) && s.altitude < self.robot.mm[2] * 0.0005 {
                return Err("中心离底高度低于半个机身高度，请调整".into());
            }
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Model,
    Blind,
    Solo,
    Task,
}
/// Short-lived checkpoint while editing. It never creates or replaces a saved
/// design and stays available across layout, simulation and diagnostics.
pub struct EditStart {
    pub plan: Plan,
    robot: Robot,
    at: (usize, usize),
    study: Option<std::sync::Arc<Study>>,
    pub near: Option<f64>,
}
impl EditStart {
    fn applies(&self, st: &Workspace) -> bool {
        self.at == (st.active, st.project().current)
            && self.robot == st.project().robot
            && st.project().selection().is_none()
    }
}
impl Studio {
    pub(crate) fn track_edits(&mut self) {
        if !self.flow.editing || self.state.project().selection().is_some() {
            self.flow.edit_start = None;
            return;
        }
        let pr = self.state.project();
        if self
            .flow
            .edit_start
            .as_ref()
            .is_none_or(|e| !e.applies(&self.state))
        {
            let plan = pr.base().clone();
            let near = pr.study().map(|s| s.base_near.blind()).or_else(|| {
                pr.studies
                    .values()
                    .flat_map(|s| &s.output.rows)
                    .find(|r| {
                        r.plan.units == plan.units
                            && r.plan.lamps == plan.lamps
                            && r.plan.scenario.settings == plan.scenario.settings
                    })
                    .map(|r| r.near.blind())
            });
            self.flow.edit_start = Some(EditStart {
                at: (self.state.active, pr.current),
                robot: pr.robot.clone(),
                plan,
                study: pr.studies.get(&pr.current).cloned(),
                near,
            });
        }
        if let Some(old) = &mut self.flow.edit_start
            && old.near.is_none()
            && old.plan == *pr.base()
            && let Some(report) = self.analysis.report(&self.state)
        {
            old.near = Some(report.near.blind());
        }
    }
    pub(crate) fn restore_edit(&mut self) {
        let Some(start) = self
            .flow
            .edit_start
            .as_ref()
            .filter(|e| e.applies(&self.state))
        else {
            return;
        };
        let pr = self.state.project_mut();
        *pr.plan_mut() = start.plan.clone();
        if let Some(study) = &start.study {
            pr.studies.insert(pr.current, study.clone());
        }
        self.snap = None;
        let plan = self.state.plan();
        if matches!(self.editor,EditType::Unit(i) if i>=plan.units.len())
            || matches!(self.editor,EditType::Light(i) if i>=plan.lamps.len())
        {
            self.editor = if plan.units.is_empty() {
                EditType::Robot
            } else {
                EditType::Unit(0)
            };
        }
        self.analysis.reset_for(&self.state);
        self.flow.request_review = true;
        self.dirty = true;
        self.note("已还原本次调整，仍可撤销");
    }
}

/// Labels need not be unique. Keep a physical mount selected by pose, then
/// choose the most similar location and direction on the next layout.
pub(crate) fn corresponding(old: &Unit, plan: &Plan) -> Option<usize> {
    let cost = |u: &Unit| {
        let d = u.pose.pos().distance_squared(old.pose.pos());
        let dot = u.pose.dir().dot(old.pose.dir()).clamp(-1., 1.);
        d + 0.35 * (1. - dot) + if u.label == old.label { 0. } else { 0.03 }
    };
    plan.units
        .iter()
        .enumerate()
        .filter(|(_, c)| c.main == old.main && (c.enabled || !old.enabled))
        .min_by(|(_, a), (_, b)| cost(a).total_cmp(&cost(b)))
        .map(|(i, _)| i)
}
pub struct Workflow {
    pub review: Option<crate::risk_ui::Review>,
    pub edit_start: Option<EditStart>,
    pub setup: Option<Setup>,
    pub before_library: Page,
    pub editing: bool,
    pub preview_strip: bool,
    pub expanded: bool,
    pub request_search: bool,
    pub request_review: bool,
    pub project_search: String,
    pub rename: Option<(Option<usize>, String)>,
    pub table: bool,
    pub layer: Layer,
    pub saved_view: Option<Orbit>,
    pub last_edit: Option<std::time::Instant>,
    pub plan_search: String,
    pub rear_tags: bool,
    pub light_tab: bool,
    pub trace: Option<crate::trace::Trace>,
    pub probe: Option<(usize, bevy_math::Vec3)>,
    pub frame_pair: Option<crate::sim_compare::Pair>,
    pub highlight_issue: bool,
}
impl Default for Workflow {
    fn default() -> Self {
        Self {
            edit_start: None,
            review: None,
            setup: None,
            before_library: Page::Project,
            editing: false,
            preview_strip: true,
            expanded: false,
            request_search: false,
            request_review: false,
            project_search: String::new(),
            rename: None,
            table: false,
            layer: Layer::Model,
            saved_view: None,
            last_edit: None,
            plan_search: String::new(),
            rear_tags: true,
            light_tab: false,
            probe: None,
            trace: None,
            frame_pair: None,
            highlight_issue: false,
        }
    }
}
impl Project {
    pub fn single(name: String, robot: Robot, plan: Plan) -> Self {
        Self {
            name,
            robot,
            plans: vec![plan],
            current: 0,
            studies: Default::default(),
            preview: None,
            viewed: Default::default(),
        }
    }
    pub fn drop_stale(&mut self) {
        self.studies
            .retain(|i, v| self.plans.get(*i).is_some_and(|p| v.matches(p)));
        self.viewed.retain(|i, n| {
            self.studies
                .get(i)
                .is_some_and(|s| *n < s.output.rows.len())
        });
        if self.selection().is_none() {
            self.preview = None;
        }
    }
}
impl Studio {
    pub(crate) fn wizard(&mut self, purpose: Purpose) {
        if purpose == Purpose::Plan && self.state.project().plans.len() >= 100 {
            self.warn("单工程最多 100 个方案");
            return;
        }
        let setup = Setup::new(&self.state, purpose, self.page, self.view.editor);
        self.flow.setup = Some(setup);
        self.view.editor = crate::wizard::setup_orbit(self.flow.setup.as_ref().unwrap());
        self.switch(Page::Setup);
    }
    pub(crate) fn leave_wizard(&mut self) {
        if let Some(w) = self.flow.setup.take() {
            self.view.editor = w.original_orbit;
            self.switch(w.return_to);
        }
    }
    pub(crate) fn finish_wizard(&mut self, solve: bool) {
        let Some(w) = self.flow.setup.clone() else {
            return;
        };
        if let Err(reason) = w.can_advance(&self.state) {
            self.warn(reason);
            return;
        }
        let st = &mut self.state;
        let p = w.plan(st.project().base());
        let cfg = p.scenario.clone();
        let name = w.title.trim().to_owned();
        if let Err(e) = Project::single(name.clone(), w.robot.clone(), p.clone()).validate() {
            self.warn(e.to_string());
            return;
        }
        match w.purpose {
            Purpose::Project => {
                st.active = st.projects.len();
                st.projects.push(Project::single(name, w.robot.clone(), p));
                self.ocean = Ocean::default();
            }
            Purpose::Plan => {
                let pr = st.project_mut();
                pr.activate(pr.plans.len());
                pr.plans.push(p);
            }
            Purpose::Settings => {
                let pr = st.project_mut();
                pr.preview = None;
                pr.plan_mut().scenario = cfg.clone();
                pr.drop_stale();
            }
        }
        self.flow.setup = None;
        self.flow.project_search.clear();
        self.flow.layer = Layer::Model;
        self.flow.saved_view = None;
        self.view.editor = if w.purpose == Purpose::Project {
            Orbit::new(-56., 26., w.robot.scale().max_element() * 1.57)
        } else {
            w.original_orbit
        };
        self.changed_plan();
        self.snap_fit = cfg.fit;
        self.align_analysis_scene();
        self.flow.editing = !solve && w.purpose != Purpose::Settings;
        self.flow.request_search = solve;
        self.flow.request_review = !solve;
        self.switch(Page::Layout);
    }
    pub(crate) fn align_analysis_scene(&mut self) {
        self.flow.frame_pair = None;
        let s = self.state.project().base().scenario.settings;
        self.sim.match_altitude(s.altitude);
        if s.task.list().contains(&Surface::Wall) || s.task.list().contains(&Surface::Sphere) {
            self.view.radius = s.radius;
        }
        self.source_pin = None;
        self.dirty = true;
    }
    pub(crate) fn preview_candidate(&mut self, i: Option<usize>) {
        if i.is_some_and(|k| {
            self.state
                .project()
                .study()
                .is_none_or(|s| k >= s.output.rows.len())
        }) {
            return;
        }
        let mode = self.analysis.mode;
        let cuts = (self.analysis.settings.cut_y, self.analysis.settings.cut_z);
        let pinned = (self.analysis.pixel, self.analysis.pinned);
        let probe = self.flow.probe;
        let trace = self.flow.trace.take();
        let map = self.flow.table;
        let was_cam = self.leftcam.is_some();
        let was_focus = self.focus;
        let isolated = self.analysis.single.is_some();
        let lamp = match self.editor {
            EditType::Light(k) => self.state.plan().lamps.get(k).map(|l| l.id.clone()),
            _ => None,
        };
        let previous = match &self.editor {
            EditType::Unit(k) if self.state.plan().count() > 0 => {
                self.state.plan().units.get(*k).cloned()
            }
            _ => None,
        };
        self.state.project_mut().preview = i;
        self.changed_plan();
        self.flow.table = map;
        self.flow.trace = trace;
        self.analysis.mode = mode;
        (self.analysis.settings.cut_y, self.analysis.settings.cut_z) = cuts;
        (self.analysis.pixel, self.analysis.pinned) = pinned;
        if !matches!(was_focus, Some(Focus::Camera(_))) {
            self.focus = was_focus;
        }
        if let Some(k) = lamp.and_then(|id| self.state.plan().lamps.iter().position(|l| l.id == id))
        {
            self.editor = EditType::Light(k);
        }
        if let Some(old) = previous
            && let Some(k) = corresponding(&old, self.state.plan())
        {
            self.editor = EditType::Unit(k);
            if was_cam {
                self.leftcam = Some(k);
                self.flow.probe = probe.map(|(_, q)| (k, q));
            }
            if matches!(was_focus, Some(Focus::Camera(_))) {
                self.focus = Some(Focus::Camera(k));
            }
            if isolated {
                let cams = &self.state.plan().units;
                self.analysis.single = cams
                    .iter()
                    .filter(|c| c.enabled && !c.main)
                    .position(|u| u.id == cams[k].id);
            }
        }
        self.flow.editing = false;
        self.dirty = true;
    }
    pub(crate) fn accept_preview(&mut self, edit: bool) {
        let selected = self.editor.clone();
        if let Err(e) = self.state.project_mut().accept() {
            self.warn(e.to_string());
            return;
        }
        self.changed_plan();
        self.editor = selected;
        self.flow.editing = edit;
        if edit {
            self.switch(Page::Layout);
        }
        self.note("已另存为可编辑方案，原方案和候选仍保留");
    }
    pub(crate) fn show_unit(&mut self, idx: usize) {
        if idx >= self.state.plan().units.len() {
            return;
        }
        if matches!(self.editor, EditType::Light(_)) {
            self.analysis.filter = 0;
        }
        self.editor = EditType::Unit(idx);
        self.dirty = true;
    }
    pub(crate) fn review_view(&mut self, tab: Page) {
        if self.page == Page::Sim && tab != Page::Sim {
            if let Some(i) = self.leftcam {
                self.show_unit(i);
            }
            self.sim.control().playing = false;
        }
        if tab == Page::Sim && self.page != Page::Sim {
            self.wall = false;
            self.leftcam = match self.editor {
                EditType::Unit(k) if self.flow.editing => Some(k),
                _ => None,
            };
        }
        self.switch(tab);
    }
    pub(crate) fn see_map(&mut self, t: Surface) {
        self.analysis.set_surface(t);
        self.flow.table = false;
        self.review_view(Page::Analyze);
    }
    pub(crate) fn expand_stream(&mut self, idx: Option<usize>) {
        let target = self.flow.trace.map(|pin| pin.q);
        self.review_view(Page::Sim);
        self.leftcam = idx;
        if let (Some(q), Some(k)) = (target, idx) {
            self.flow.probe = Some((k, q));
        }
        if let Some(k) = idx {
            self.show_unit(k);
        }
    }
    pub(crate) fn choose_plan(&mut self, index: usize) {
        if index < self.state.project().plans.len() {
            self.state.project_mut().activate(index);
            self.changed_plan();
            self.align_analysis_scene();
            if self.page == Page::Project {
                self.switch(Page::Layout);
            }
        }
    }
    pub(crate) fn evaluate(&mut self, search: bool) {
        if search && self.state.project().selection().is_some() {
            self.preview_candidate(None);
        }
        self.flow.request_search = search;
        self.flow.request_review = !search;
        self.flow.editing = false;
        self.review_view(Page::Layout);
    }
}
