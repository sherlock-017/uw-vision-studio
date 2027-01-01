//! The history window never replaces an open project or a device template.
use crate::{
    app::*,
    archive::{Entry, Key as Mark, Preview, Scope},
    model::Workspace,
    store::Store,
    theme::*,
};
use anyhow::Result;
use egui::*;
use std::path::Path;

pub struct Vault {
    entries: Vec<Entry>,
    selected: Option<Mark>,
    preview: Option<Preview>,
    project: usize,
    draft: String,
    message: String,
    problem: bool,
    filename: String,
    confirm: bool,
    tab: usize,
}
impl Vault {
    fn new(s: &Store, w: &Workspace) -> Result<Self> {
        let entries = s.checkpoints()?;
        let mut this = Self {
            entries,
            selected: None,
            preview: None,
            project: 0,
            draft: format!(
                "{} · {}",
                short(&w.project().name, 28),
                short(&w.plan().name, 20)
            ),
            message: String::new(),
            problem: false,
            filename: String::new(),
            confirm: false,
            tab: 0,
        };
        if let Some(entry) = this.entries.first() {
            this.tab = usize::from(matches!(entry.key, Mark::Auto(_)));
            this.select(s, entry.key);
        }
        Ok(this)
    }
    fn set(&mut self, msg: impl Into<String>, problem: bool) {
        self.problem = problem;
        self.message = msg.into();
    }
    fn select(&mut self, s: &Store, k: Mark) {
        self.selected = Some(k);
        self.confirm = false;
        self.filename.clear();
        self.preview = None;
        match s.preview_mark(k) {
            Ok(pack) => self.use_pack(pack),
            Err(e) => self.set(format!("版本不可读 · {e}"), true),
        }
    }
    fn use_pack(&mut self, p: Preview) {
        self.project = p.state.active;
        self.preview = Some(p);
        self.set("", false);
    }
    fn import_file(&mut self, f: &Path) {
        match Preview::from_file(f) {
            Ok(pack) => {
                self.selected = None;
                self.confirm = false;
                self.filename = f
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.use_pack(pack);
                self.set("已校验备份，请选择下方的导入范围", false);
            }
            Err(e) => {
                self.preview = None;
                self.selected = None;
                self.filename.clear();
                self.confirm = false;
                self.set(format!("打开备份失败 · {e:#}"), true)
            }
        }
    }
    fn choose_tab(&mut self, s: &Store, k: usize) {
        self.tab = k;
        self.selected = None;
        self.filename.clear();
        self.preview = None;
        self.confirm = false;
        self.set("", false);
        if let Some(entry) = self
            .entries
            .iter()
            .find(|e| usize::from(matches!(e.key, Mark::Auto(_))) == k)
        {
            self.select(s, entry.key);
        }
    }
    fn controls(&mut self, ui: &mut Ui, b: Rect, s: &Store, w: &Workspace) {
        let x = b.left();
        let y = b.top();
        let end = b.right();
        strong(
            ui.painter(),
            b.left_center(),
            Align2::LEFT_CENTER,
            "历史与备份",
            19.,
            TEXT,
        );
        let size = b.width() - 576.;
        let mut input = child(ui, rect(x + 130., y, size, 36.), "new-bookmark");
        let edit = input.add_sized(
            vec2(size, 35.),
            TextEdit::singleline(&mut self.draft)
                .hint_text("版本名称")
                .char_limit(80)
                .margin(Margin::symmetric(9, 6)),
        );
        if command(
            ui,
            rect(end - 436., y, 126., 35.),
            "create-mark",
            Some(Icon::Plus),
            "保存版本",
            Tone::Secondary,
        )
        .on_hover_text("保存当前全部工程和设备库，命名版本不会随自动保存滚动清除")
        .clicked()
            || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
        {
            match s
                .create_mark(w, &self.draft)
                .and_then(|key| Ok((key, s.checkpoints()?)))
            {
                Ok((key, entries)) => {
                    self.entries = entries;
                    self.tab = 0;
                    self.select(s, key);
                    self.set("已创建命名版本，保留在本机", false);
                }
                Err(e) => self.set(e.to_string(), true),
            }
        }
        separator(ui.painter(), end - 290., y + 17.5, 22.);
        if command(
            ui,
            rect(end - 275., y, 116., 35.),
            "export-backup",
            Some(Icon::Export),
            "导出备份",
            Tone::Quiet,
        )
        .on_hover_text("将当前全部工程、设备库和关联模型另存为一个可迁移的文件")
        .clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_title("导出当前工作区")
                .add_filter("UW 工作区备份", &["uwbak"])
                .set_file_name("UW-Vision.uwbak")
                .save_file()
        {
            match s.backup(w, &path) {
                Ok(()) => self.set(
                    format!("已备份当前 {} 个工程及设备库", w.projects.len()),
                    false,
                ),
                Err(e) => self.set(format!("{e:#}"), true),
            }
        }
        if command(
            ui,
            rect(end - 156., y, 116., 35.),
            "read-backup",
            Some(Icon::Import),
            "读取备份",
            Tone::Quiet,
        )
        .on_hover_text("首先校验并预览文件，确认导入范围后再写入")
        .clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_title("读取工作区备份")
                .add_filter("UW 工作区备份", &["uwbak"])
                .pick_file()
        {
            self.import_file(&path);
        }
    }
    fn rail(&mut self, ui: &mut Ui, r: Rect, s: &Store) {
        let p = ui.painter().clone();
        p.rect_filled(r, 7, BAR);
        let named = self
            .entries
            .iter()
            .filter(|e| matches!(e.key, Mark::Saved(_)))
            .count();
        if let Some(k) = segment(
            ui,
            rect(r.left() + 11., r.top() + 11., r.width() - 22., 34.),
            "archive-tab",
            &[
                &format!("命名版本  {named}"),
                &format!("自动保存  {}", self.entries.len() - named),
            ],
            self.tab,
        ) {
            self.choose_tab(s, k);
        }
        let list = Rect::from_min_max(r.min + vec2(9., 55.), r.max - vec2(9., 47.));
        let mut area = child(ui, list, "bookmarks");
        let mut pick = None;
        ScrollArea::vertical()
            .id_salt(("versions", self.tab))
            .auto_shrink([false, false])
            .show(&mut area, |ui| {
                let mut empty = true;
                for e in &self.entries {
                    if usize::from(matches!(e.key, Mark::Auto(_))) != self.tab {
                        continue;
                    }
                    empty = false;
                    let row = pad_row(ui, 59.);
                    let id = match e.key {
                        Mark::Saved(i) | Mark::Auto(i) => i,
                    };
                    let res = hit(ui, row, ("version-item", self.tab, id));
                    let p = ui.painter();
                    let active = self.selected == Some(e.key);
                    if active || res.hovered() {
                        p.rect_filled(row, 5, if active { BLUE_BG } else { RAISED });
                    }
                    let title = if self.tab == 1 {
                        format!("自动保存    #{id}")
                    } else {
                        e.title.clone()
                    };
                    fit_text(
                        p,
                        rect(row.left() + 11., row.top() + 4., row.width() - 22., 26.),
                        title,
                        heavy(14.),
                        if active { BLUE } else { TEXT },
                    );
                    txt(
                        p,
                        row.left_bottom() + vec2(11., -16.),
                        Align2::LEFT_CENTER,
                        &e.stamp,
                        12.5,
                        SUB,
                    );
                    mono(
                        p,
                        row.right_bottom() + vec2(-10., -16.),
                        Align2::RIGHT_CENTER,
                        format!("{:.0} KB", e.bytes as f32 / 1024.),
                        12.,
                        DIM,
                    );
                    if res.clicked() {
                        pick = Some(e.key);
                    }
                }
                if empty {
                    txt(
                        ui.painter(),
                        list.center(),
                        Align2::CENTER_CENTER,
                        if self.tab == 0 {
                            "尚无命名版本"
                        } else {
                            "尚无自动保存"
                        },
                        14.,
                        DIM,
                    );
                }
            });
        if let Some(k) = pick {
            self.select(s, k);
        }
        txt(
            &p,
            r.left_bottom() + vec2(15., -22.),
            Align2::LEFT_CENTER,
            if self.tab == 0 {
                "命名版本保留至手动移除"
            } else {
                "保留最近 16 次保存"
            },
            12.5,
            DIM,
        );
    }
    fn detail(&mut self, ui: &mut Ui, r: Rect, w: &Workspace) {
        let p = ui.painter().clone();
        let x = r.left();
        let y = r.top();
        let end = r.right();
        let width = r.width();
        let Some(pack) = self.preview.as_ref() else {
            icon(&p, r.center() - vec2(0., 46.), Icon::Folder, 37., BLUE);
            strong(
                &p,
                r.center(),
                Align2::CENTER_CENTER,
                "保存版本或读取备份",
                17.,
                TEXT,
            );
            txt(
                &p,
                r.center() + vec2(0., 32.),
                Align2::CENTER_CENTER,
                "可分别恢复单个工程、设备库或整个工作区。",
                13.,
                SUB,
            );
            return;
        };
        let data = &pack.state;
        let top = if self.selected.is_some() {
            "版本内容".to_owned()
        } else {
            format!("备份文件     {}", self.filename)
        };
        fit_text(&p, rect(x, y, width - 115., 34.), top, heavy(16.), TEXT);
        if matches!(self.selected, Some(Mark::Saved(_)))
            && command(
                ui,
                rect(end - 104., y, 104., 33.),
                "remove-version",
                Some(Icon::Trash),
                "移除版本",
                Tone::Quiet,
            )
            .clicked()
        {
            self.confirm = true;
        }
        let robot = data.library.robots.len();
        let lens = data.library.cameras.len();
        let light = data.library.lights.len();
        let stats = format!(
            "{} 个工程    /    {} 个方案              设备库    {} 台机器人    {} 款相机    {} 款灯具",
            data.projects.len(),
            data.projects.iter().map(|p| p.plans.len()).sum::<usize>(),
            robot,
            lens,
            light
        );
        fit_text(
            &p,
            rect(x, y + 38., width, 24.),
            stats,
            FontId::proportional(13.),
            SUB,
        );
        let list = rect(
            x,
            y + 78.,
            width,
            ((r.height() - 100.) * 0.39).clamp(97., 178.),
        );
        let mut area = child(ui, list, "pack-projects");
        area.spacing_mut().item_spacing.y = 4.;
        ScrollArea::vertical()
            .id_salt(("restore-projects", self.tab, &self.filename))
            .auto_shrink([false, false])
            .show(&mut area, |ui| {
                for (i, pr) in data.projects.iter().enumerate() {
                    let row = pad_row(ui, 43.);
                    let res = hit(ui, row, ("choose-restored", i));
                    let p = ui.painter();
                    let active = i == self.project;
                    p.rect_filled(
                        row,
                        5,
                        if active {
                            BLUE_BG
                        } else if res.hovered() {
                            HOVER
                        } else {
                            BAR
                        },
                    );
                    let hot = if active { BLUE } else { DIM };
                    icon(
                        p,
                        row.left_center() + vec2(19., 0.),
                        if active { Icon::Check } else { Icon::Folder },
                        16.,
                        hot,
                    );
                    fit_text(
                        p,
                        rect(row.left() + 38., row.top(), row.width() * 0.54 - 38., 43.),
                        &pr.name,
                        heavy(13.5),
                        if active { BLUE } else { TEXT },
                    );
                    fit_text(
                        p,
                        rect(
                            row.left() + row.width() * 0.56,
                            row.top(),
                            row.width() * 0.44 - 80.,
                            43.,
                        ),
                        &pr.robot.name,
                        FontId::proportional(13.),
                        SUB,
                    );
                    txt(
                        p,
                        row.right_center() + vec2(-12., 0.),
                        Align2::RIGHT_CENTER,
                        format!("{} 个方案", pr.plans.len()),
                        13.,
                        SUB,
                    );
                    if res.clicked() {
                        self.project = i;
                    }
                }
            });
        let pr = &data.projects[self.project];
        let p0 = pr.plan();
        strong(
            &p,
            pos2(x, list.bottom() + 26.),
            Align2::LEFT_CENTER,
            "已选工程",
            15.,
            TEXT,
        );
        let note = if let Some(same) = w.projects.iter().find(|v| v.name == pr.name) {
            if same == pr {
                "与当前同名工程一致"
            } else {
                "已有同名工程，导入时会自动改名"
            }
        } else {
            "导入后保留原有工程"
        };
        txt(
            &p,
            pos2(end, list.bottom() + 26.),
            Align2::RIGHT_CENTER,
            note,
            12.5,
            AMBER,
        );
        let b = rect(
            x,
            list.bottom() + 49.,
            width,
            r.bottom() - list.bottom() - 49.,
        );
        let mut rows = child(ui, b, "history-table");
        rows.spacing_mut().item_spacing.y = 0.;
        ScrollArea::vertical()
            .id_salt("restored-plans")
            .auto_shrink([false, false])
            .show(&mut rows, |ui| {
                let row = pad_row(ui, 31.);
                subtitle(
                    ui.painter(),
                    row,
                    format!(
                        "机身    {:.0} × {:.0} × {:.0} mm       保存时选中    {}",
                        pr.robot.mm[0], pr.robot.mm[1], pr.robot.mm[2], p0.name
                    ),
                );
                for (i, plan) in pr.plans.iter().enumerate() {
                    let plan = pr.viewed_row(i).map_or(plan, |row| &row.plan);
                    let row = pad_row(ui, 38.);
                    divider(ui.painter(), row);
                    fit_text(
                        ui.painter(),
                        rect(row.left(), row.top(), row.width() * 0.39, 38.),
                        &plan.name,
                        FontId::proportional(13.5),
                        TEXT,
                    );
                    subtitle(
                        ui.painter(),
                        rect(
                            row.left() + row.width() * 0.41,
                            row.top(),
                            row.width() * 0.59,
                            38.,
                        ),
                        format!(
                            "{}    ·    环视 {}    主视 {}    补光 {}",
                            plan.scenario.settings.task.name(),
                            plan.count(),
                            plan.units.iter().filter(|u| u.main && u.enabled).count(),
                            plan.lamps.len()
                        ),
                    );
                }
            });
    }
    fn show(&mut self, app: &mut Studio, ctx: &Context) -> bool {
        let mut close = false;
        let mut action = None;
        let width = (ctx.content_rect().width() - 94.).clamp(833., 1100.);
        let height = (ctx.content_rect().height() - 105.).clamp(470., 665.);
        let res = Modal::new(Id::new("history-vault"))
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(20.)
                    .corner_radius(11.)
                    .stroke(Stroke::new(1_f32, EDGE)),
            )
            .show(ctx, |ui| {
                ui.set_min_size(vec2(width, height));
                ui.set_max_width(width);
                let r = ui.max_rect();
                let x = r.left();
                let y = r.top();
                let end = x + width;
                let sidebar = width * 0.32;
                self.controls(ui, rect(x, y, width, 35.), &app.store, &app.state);
                if command(
                    ui,
                    rect(end - 32., y, 32., 35.),
                    "history-close",
                    Some(Icon::Close),
                    "",
                    Tone::Quiet,
                )
                .clicked()
                {
                    close = true;
                }
                self.rail(ui, rect(x, y + 56., sidebar, height - 125.), &app.store);
                self.detail(
                    ui,
                    rect(
                        x + sidebar + 21.,
                        y + 56.,
                        width - sidebar - 21.,
                        height - 125.,
                    ),
                    &app.state,
                );
                let foot = rect(x, y + height - 51., width, 51.);
                divider(ui.painter(), foot);
                let top = foot.bottom() - 35.;
                if self.confirm
                    && let Some(key @ Mark::Saved(_)) = self.selected
                {
                    txt(
                        ui.painter(),
                        pos2(x, top + 17.),
                        Align2::LEFT_CENTER,
                        "移除此命名版本后无法撤销，现有工程不会改变。",
                        14.,
                        AMBER,
                    );
                    if command(
                        ui,
                        rect(end - 242., top, 103., 35.),
                        "keep-version",
                        None,
                        "取消",
                        Tone::Secondary,
                    )
                    .clicked()
                    {
                        self.confirm = false;
                    }
                    if command(
                        ui,
                        rect(end - 128., top, 128., 35.),
                        "confirm-remove-version",
                        Some(Icon::Trash),
                        "确认移除",
                        Tone::Danger,
                    )
                    .clicked()
                    {
                        match app
                            .store
                            .drop_mark(key)
                            .and_then(|_| app.store.checkpoints())
                        {
                            Ok(v) => {
                                self.entries = v;
                                self.choose_tab(&app.store, 0);
                                self.set("命名版本已移除", false);
                            }
                            Err(e) => {
                                self.confirm = false;
                                self.set(e.to_string(), true);
                            }
                        }
                    }
                    return;
                }
                let message = if self.message.is_empty() {
                    "恢复会新增副本。完全相同的设备型号自动跳过。"
                } else {
                    &self.message
                };
                let hint = rect(x, top, width - 456., 35.);
                fit_text(
                    ui.painter(),
                    hint,
                    message,
                    FontId::proportional(13.),
                    if self.problem { AMBER } else { SUB },
                );
                ui.interact(hint, ui.make_persistent_id("restore-info"), Sense::hover())
                    .on_hover_text(message);
                if self.preview.is_some() {
                    for (off, len, label, mode, key, ic, tone) in [
                        (
                            442.,
                            133.,
                            "合并设备库",
                            Scope::Library,
                            "merge-devices",
                            Icon::Library,
                            Tone::Quiet,
                        ),
                        (
                            301.,
                            128.,
                            "全部导入",
                            Scope::All,
                            "merge-whole",
                            Icon::Copy,
                            Tone::Secondary,
                        ),
                        (
                            164.,
                            164.,
                            "恢复选中工程",
                            Scope::Project(self.project),
                            "merge-project",
                            Icon::Folder,
                            Tone::Primary,
                        ),
                    ] {
                        if command(
                            ui,
                            rect(end - off, top, len, 35.),
                            key,
                            Some(ic),
                            label,
                            tone,
                        )
                        .clicked()
                        {
                            action = Some(mode);
                        }
                    }
                }
            });
        if let Some(scope) = action
            && let Some(pack) = &self.preview
        {
            match app.store.merge(&app.state, pack, scope) {
                Ok((next, message)) => {
                    app.history.saved = next.clone();
                    app.state = next;
                    app.changed_plan();
                    app.align_analysis_scene();
                    app.flow.project_search.clear();
                    app.note(message);
                    close = true;
                }
                Err(e) => self.set(format!("恢复失败 · {e:#}"), true),
            }
        }
        close || res.should_close()
    }
}
impl Studio {
    pub fn open_vault(&mut self) {
        match Vault::new(&self.store, &self.state) {
            Ok(dialog) => self.vault = Some(dialog),
            Err(e) => self.warn(e.to_string()),
        }
    }
    pub fn history_dialog(&mut self, ctx: &Context) {
        if let Some(mut dialog) = self.vault.take()
            && !dialog.show(self, ctx)
        {
            self.vault = Some(dialog);
        }
    }
}
