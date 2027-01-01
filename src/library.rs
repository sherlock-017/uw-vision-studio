use crate::{app::*, editor::lamp_id, model::*, store, theme::*};
use egui::*;

#[derive(Default, Clone, PartialEq)]
pub enum Form {
    #[default]
    None,
    Robot(Robot),
    Camera(Camera),
    Lamp(Light),
}
#[derive(Default, Clone)]
pub struct Draft {
    pub form: Form,
    pub at: Option<usize>,
    pub search: String,
    pub batch: usize,
    pub axis: usize,
    pub range: f32,
}
pub enum DeviceAction {
    Choose(usize, Option<usize>),
    Leave(Page),
    Inspect(usize, usize),
    NewProject,
    Open(Option<std::path::PathBuf>),
    Close,
}

pub enum Confirm {
    Unsaved(DeviceAction),
    DeleteDevice(usize, usize),
    DeletePlan(usize),
    DeleteProject(usize),
    Resize(Robot),
}
pub(crate) fn form_name(f: &Form) -> &str {
    match f {
        Form::None => "",
        Form::Robot(r) => &r.name,
        Form::Camera(c) => &c.name,
        Form::Lamp(l) => &l.name,
    }
}
impl Studio {
    pub(crate) fn model_pending(&self) -> bool {
        let l = &self.state.library;
        let i = self.draft.at.unwrap_or(usize::MAX);
        match &self.draft.form {
            Form::None => false,
            Form::Robot(r) => l.robots.get(i) != Some(r),
            Form::Camera(c) => l.cameras.get(i) != Some(c),
            Form::Lamp(v) => l.lights.get(i) != Some(v),
        }
    }
    pub(crate) fn choose_draft(&mut self, k: usize, i: Option<usize>) {
        self.device_action(DeviceAction::Choose(k, i));
    }
    /// Postpone the navigation itself until the draft is resolved, so Cancel
    /// never changes the active project, plan, or setup behind the dialog.
    pub(crate) fn device_action(&mut self, action: DeviceAction) {
        if self.page == Page::Devices && self.model_pending() {
            self.ask = Some(Confirm::Unsaved(action));
        } else {
            self.execute_device_action(action);
        }
    }
    fn execute_device_action(&mut self, action: DeviceAction) {
        match action {
            DeviceAction::Choose(k, i) => self.set_draft(k, i),
            DeviceAction::Leave(page) => self.switch(page),
            DeviceAction::Inspect(i, j) => {
                self.state.active = i;
                self.choose_plan(j);
                self.switch(Page::Layout);
            }
            DeviceAction::NewProject => self.wizard(crate::workflow::Purpose::Project),
            DeviceAction::Open(None) => self.import_dialog(),
            DeviceAction::Open(Some(path)) => match self.load_project(&path) {
                Ok(()) => self.switch(Page::Layout),
                Err(e) => self.warn(format!("导入失败 · {e:#}")),
            },
            DeviceAction::Close => unreachable!("handled by the close confirmation"),
        }
    }
    pub(crate) fn save_model(&mut self) -> bool {
        let name = form_name(&self.draft.form).trim().to_string();
        if name.is_empty() {
            self.warn("请填写型号名称");
            return false;
        }
        let lib = &mut self.state.library;
        let mut at = self.draft.at;
        macro_rules! save {
            ($items:expr,$x:expr) => {{
                if $items
                    .iter()
                    .enumerate()
                    .any(|(i, row)| Some(i) != at && row.name == name)
                {
                    self.warn("该型号已存在，请使用其他名称");
                    return false;
                }
                let mut value = $x;
                value.name = name;
                let i = at.unwrap_or($items.len());
                if i < $items.len() {
                    $items[i] = value
                } else {
                    $items.push(value)
                }
                at = Some(i.min($items.len() - 1));
            }};
        }
        match self.draft.form.clone() {
            Form::Robot(v) => save!(lib.robots, v),
            Form::Camera(v) => save!(lib.cameras, v),
            Form::Lamp(v) => save!(lib.lights, v),
            Form::None => return true,
        }
        self.set_draft(self.category, at);
        self.draft.search.clear();
        self.note("型号已保存，已有方案未更改");
        true
    }
    pub(crate) fn collect_models(&mut self) {
        let mut added = 0;
        let mut conflicts = std::collections::BTreeSet::new();
        let st = &mut self.state;
        let proj = &st.projects[st.active];
        let lib = &mut st.library;
        macro_rules! add {
            ($items:expr,$obj:expr) => {{
                if let Some(same) = $items.iter().find(|e| e.name == $obj.name) {
                    if *same != $obj {
                        conflicts.insert($obj.name.clone());
                    }
                } else {
                    $items.push($obj.clone());
                    added += 1;
                }
            }};
        }
        add!(lib.robots, proj.robot);
        for p in &proj.plans {
            if let Some(lens) = &p.scenario.lens {
                add!(lib.cameras, *lens);
            }
            for u in &p.units {
                add!(lib.cameras, u.camera);
            }
            for l in &p.lamps {
                add!(lib.lights, l.light);
            }
        }
        self.note(format!(
            "已收录 {added} 个新型号，保留了 {} 个同名异参的原型号",
            conflicts.len()
        ));
    }
    pub(crate) fn set_draft(&mut self, k: usize, i: Option<usize>) {
        if self.category != k {
            self.draft.search.clear();
        }
        self.category = k;
        let lib = &self.state.library;
        let form = match k {
            0 => Form::Robot(i.map(|i| lib.robots[i].clone()).unwrap_or_else(|| Robot {
                name: "新机体".into(),
                ..Robot::default()
            })),
            1 => Form::Camera(i.map(|i| lib.cameras[i].clone()).unwrap_or_else(|| Camera {
                name: "新镜头".into(),
                ..Camera::wide()
            })),
            _ => Form::Lamp(i.map(|i| lib.lights[i].clone()).unwrap_or_else(|| Light {
                name: "新灯具".into(),
                ..Light::default()
            })),
        };
        self.draft.form = form;
        self.draft.at = i;
        self.draft.batch = 1;
        self.draft.range = 2.;
        self.draft.axis = 0;
        self.dirty = true;
    }
    pub(crate) fn add_model(&mut self) {
        if let Some(file) = rfd::FileDialog::new()
            .add_filter("GLB", &["glb"])
            .pick_file()
        {
            let name = file
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            match store::read_limited(&file).and_then(|b| self.store.add_model(b, name)) {
                Ok(model) => {
                    self.category = 0;
                    self.dirty = true;
                    self.draft.form = Form::Robot(model);
                    self.draft.at = None;
                    self.note("模型已读入，请核对尺寸并保存型号");
                }
                Err(e) => self.warn(format!("{e:#}")),
            }
        }
    }
    pub(crate) fn update_instances(&mut self) {
        if self.state.project().selection().is_some() {
            self.warn("请先采用候选或切回原方案再更新设备");
            return;
        }
        let p = self.state.plan_mut();
        match &self.draft.form {
            Form::Camera(c) => {
                for u in &mut p.units {
                    if u.camera.name == c.name {
                        u.camera = c.clone();
                    }
                }
            }
            Form::Lamp(l) => {
                for u in &mut p.lamps {
                    if u.light.name == l.name {
                        u.light = l.clone();
                    }
                }
            }
            _ => {}
        }
    }
    pub(crate) fn apply_draft(&mut self) {
        if self.state.project().selection().is_some() && !matches!(self.draft.form, Form::Robot(_))
        {
            self.warn("请先采用候选或切回原方案再添加设备");
            return;
        }
        let side = self.state.project().robot.mm[1] * 0.5;
        let p = self.state.plan_mut();
        let n = self.draft.batch.max(1);
        match &self.draft.form {
            Form::Robot(r) => {
                self.ask = Some(Confirm::Resize(r.clone()));
                return;
            }
            Form::Camera(c) => {
                if p.units.len() + n > MAX_CAM {
                    self.warn("本版单方案最多同时装载 32 路视频");
                    return;
                }
                self.editor = EditType::Unit(p.units.len());
                for j in 0..n {
                    let mut u = Unit::new(
                        &p.uid(),
                        "新机位",
                        Pose::new(
                            (j as f32 - (n - 1) as f32 / 2.) * (c.diameter + 20.),
                            side - c.length * 0.5,
                            -60.,
                            90.,
                            0.,
                        ),
                    );
                    u.camera = c.clone();
                    u.main = c.zoom;
                    p.units.push(u);
                }
            }
            Form::Lamp(l) => {
                if p.lamps.len() + n > MAX_LAMP {
                    self.warn("本版单方案最多同时装载 32 盏灯");
                    return;
                }
                self.editor = EditType::Light(p.lamps.len());
                for j in 0..n {
                    let id = lamp_id(p);
                    p.lamps.push(Lamp {
                        id,
                        label: "新增".into(),
                        light: l.clone(),
                        pose: Pose::new(
                            j as f32 * (l.diameter + 20.),
                            side + l.length + 1.,
                            0.,
                            90.,
                            0.,
                        ),
                        power: 0.65,
                    });
                }
            }
            _ => return,
        }
        self.switch(Page::Layout);
        self.flow.editing = true;
        self.note("已添加到布局，请调整初始位置");
    }

    pub fn dialogs(&mut self, ctx: &Context) {
        let Some(mut ask) = self.ask.take() else {
            return;
        };
        let mut ok = false;
        let mut cancel = false;
        let mut discard = false;
        let changes = matches!(&ask, Confirm::Unsaved(_));
        let res = Modal::new(Id::new("confirm")).show(ctx, |ui| {
            ui.set_width(405.);
            match &mut ask {
                Confirm::Unsaved(action) => {
                    title(ui, if matches!(action,DeviceAction::Close){"关闭前保存型号？"}else{"保存型号修改？"});
                    sub(ui,format!("“{}” 的修改还没有保存。保存到设备库后，已有方案仍沿用各自的设备参数。",short(form_name(&self.draft.form),36)));
                }
                Confirm::Resize(r) => {
                    title(ui, "更换机体并复制工程");
                    sub(ui, format!("将所有机位按尺寸迁移到 {}，原工程保留。请在布局页复核安装位置。", r.name))
                }
                _ => {
                    title(ui, "确认移除");
                    sub(ui, "仅从当前工作区移除所选项目。已复制到其他工程的实例不受影响。可用 Ctrl+Z 撤销。");
                }
            }
            line(ui);
            let row=pad_row(ui,36.);
            cancel=command(ui,rect(row.left(),row.top(),79.,35.),"draft-cancel",None,"取消",Tone::Quiet).clicked();
            if changes{
                discard=command(ui,rect(row.right()-251.,row.top(),109.,35.),"draft-discard",None,"放弃修改",Tone::Secondary).clicked();
            }
            let accept=match ask{
                Confirm::Unsaved(DeviceAction::Close)=>"保存并关闭",
                Confirm::Unsaved(_)=>"保存并继续",
                Confirm::Resize(_)=>"复制并更换",
                _=>"确认移除",
            };
            ok=command(ui,rect(row.right()-134.,row.top(),134.,35.),"draft-accept",None,accept,if changes||matches!(ask,Confirm::Resize(_)){Tone::Primary}else{Tone::Danger}).clicked();
        });
        if ok || discard {
            match ask {
                Confirm::Unsaved(action) => {
                    if discard {
                        self.draft = Draft::default();
                    } else if !self.save_model() {
                        return;
                    }
                    if matches!(action, DeviceAction::Close) {
                        self.save_data(false);
                        if self.state == self.history.saved {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                    } else {
                        self.execute_device_action(action);
                    }
                }
                Confirm::Resize(robot) => {
                    let mut p = self.state.project().clone();
                    for plan in &mut p.plans {
                        plan.resize(&p.robot, &robot)
                    }
                    p.name = format!("{} · {}", p.name, robot.name);
                    p.robot = robot;
                    p.studies.clear();
                    p.preview = None;
                    p.viewed.clear();
                    self.state.active = self.state.projects.len();
                    self.state.projects.push(p);
                    self.changed_plan();
                    self.align_analysis_scene();
                    self.switch(Page::Layout);
                }
                Confirm::DeleteDevice(k, i) => {
                    let l = &mut self.state.library;
                    match k {
                        0 => {
                            l.robots.remove(i);
                        }
                        1 => {
                            l.cameras.remove(i);
                        }
                        _ => {
                            l.lights.remove(i);
                        }
                    }
                    self.draft = Draft::default();
                }
                Confirm::DeletePlan(i) => {
                    let p = self.state.project_mut();
                    if p.plans.len() > 1 && i < p.plans.len() {
                        p.remove(i);
                        self.changed_plan();
                        self.align_analysis_scene();
                    }
                }
                Confirm::DeleteProject(i) => {
                    if self.state.projects.len() > 1 && i < self.state.projects.len() {
                        self.state.projects.remove(i);
                        self.state.active = self.state.active.min(self.state.projects.len() - 1);
                        self.changed_plan();
                        self.align_analysis_scene();
                    }
                }
            }
        } else if !cancel && !res.should_close() {
            self.ask = Some(ask)
        }
    }
}
