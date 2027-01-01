//! Project library. Selecting a row updates the real, GPU-rendered preview.
use crate::{app::*, library::Confirm, store, theme::*, workflow::*};
use egui::*;

impl Studio {
    pub(crate) fn export_installation(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_file_name("UW-Installation.csv")
            .add_filter("CSV", &["csv"])
            .save_file()
        {
            match store::csv(self.state.plan(), &path) {
                Ok(()) => self.note("已导出当前机位和灯具安装清单"),
                Err(e) => self.warn(e.to_string()),
            }
        }
    }
    pub(crate) fn import_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("UW Vision Studio 工程", &["uwv", "arv"])
            .pick_file()
        {
            if let Err(e) = self.load_project(&path) {
                self.warn(format!("工程导入失败 · {e:#}"));
            } else {
                self.flow.project_search.clear();
                self.switch(Page::Layout);
            }
        }
    }
    pub(crate) fn export_dialog(&mut self) {
        let name: String = self
            .state
            .project()
            .name
            .chars()
            .filter(|c| !"<>:\"/\\|?*".contains(*c))
            .collect();
        if let Some(path) = rfd::FileDialog::new()
            .set_file_name(format!("{}.uwv", short(&name, 35)))
            .add_filter("UW Vision Studio 工程", &["uwv"])
            .save_file()
        {
            match self.store.export(self.state.project(), &path) {
                Ok(()) => self.note("已导出工程、模型与所有方案"),
                Err(e) => self.warn(e.to_string()),
            }
        }
    }
    pub(crate) fn rename_dialog(&mut self, ctx: &Context) {
        let Some((i, mut t)) = self.flow.rename.take() else {
            return;
        };
        let mut done = false;
        let mut cancel = false;
        let response = Modal::new(Id::new("edit-name")).show(ctx, |ui| {
            ui.set_width(344.);
            title(
                ui,
                if i.is_some() {
                    "重命名方案"
                } else {
                    "重命名工程"
                },
            );
            let edit = ui.add(
                TextEdit::singleline(&mut t)
                    .desired_width(f32::INFINITY)
                    .char_limit(48),
            );
            let dup = if let Some(index) = i {
                self.state
                    .project()
                    .plans
                    .iter()
                    .enumerate()
                    .any(|(k, p)| k != index && p.name == t.trim())
            } else {
                self.state
                    .projects
                    .iter()
                    .enumerate()
                    .any(|(k, p)| k != self.state.active && p.name == t.trim())
            };
            if dup {
                tag(ui, "名称已存在", AMBER);
            }
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!dup && !t.trim().is_empty(), |ui| {
                    done = primary(ui, "保存").clicked()
                        || edit.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter));
                });
                cancel = ui.button("取消").clicked();
            });
        });
        if done {
            if let Some(index) = i {
                if let Some(p) = self.state.project_mut().plans.get_mut(index) {
                    p.name = t.trim().into();
                }
            } else {
                self.state.project_mut().name = t.trim().into();
            }
        } else if !cancel && !response.should_close() {
            self.flow.rename = Some((i, t));
        }
    }
    pub(crate) fn open_example(&mut self) {
        let sample = match crate::samples::reference() {
            Ok(p) => p,
            Err(e) => {
                self.warn(e.to_string());
                return;
            }
        };
        if let Some(i) = self.state.projects.iter().position(|p| {
            p.robot == sample.robot
                && p.name == sample.name
                && p.plans.starts_with(&sample.plans)
                && p.studies.get(&1) == sample.studies.get(&1)
        }) {
            self.state.active = i;
            let current = self.state.project_mut();
            current.activate(sample.current);
            current.preview = sample.preview;
            self.changed_plan();
        } else {
            self.add_project(sample);
        }
        self.flow.project_search.clear();
        self.flow.layer = Layer::Model;
        self.view.editor = crate::sim::Orbit::new(-56., 26., 3.925);
        self.align_analysis_scene();
        self.switch(Page::Layout);
    }
    pub fn projects(&mut self, ui: &mut Ui, outer: Rect) {
        let w = outer.width().min(1660.);
        let page = Rect::from_center_size(outer.center(), vec2(w, outer.height()));
        let pad = if page.width() > 1250. { 14. } else { 5. };
        let area = page.shrink2(vec2(pad, if page.height() > 710. { 9. } else { 0. }));
        let p = ui.painter().clone();
        let y = area.top() + 24.;
        strong(
            &p,
            pos2(area.left(), y),
            Align2::LEFT_CENTER,
            "工程中心",
            24.,
            TEXT,
        );
        separator(&p, area.left() + 119., y, 18.);
        txt(
            &p,
            pos2(area.left() + 139., y),
            Align2::LEFT_CENTER,
            format!("本机   {} 个工程", self.state.projects.len()),
            14.,
            SUB,
        );
        if command(
            ui,
            rect(area.right() - 533., y - 18., 140., 36.),
            "open-vault",
            Some(Icon::Reset),
            "历史与备份",
            Tone::Quiet,
        )
        .on_hover_text("预览保存记录、创建命名版本或迁移工作区")
        .clicked()
        {
            self.open_vault();
        }
        if command(
            ui,
            rect(area.right() - 387., y - 18., 120., 36.),
            "example",
            Some(Icon::Layout),
            "打开示例",
            Tone::Quiet,
        )
        .on_hover_text("打开已求解的水平环视与全方向方案，直接查看机位和仿真")
        .clicked()
        {
            self.open_example();
            return;
        }
        if command(
            ui,
            rect(area.right() - 257., y - 18., 119., 36.),
            "import-work",
            Some(Icon::Import),
            "导入工程",
            Tone::Secondary,
        )
        .on_hover_text("打开 .uwv 或旧版 .arv，也可以直接拖入文件")
        .clicked()
        {
            self.import_dialog();
            return;
        }
        if command(
            ui,
            rect(area.right() - 127., y - 18., 127., 36.),
            "new-project",
            Some(Icon::Plus),
            "新建工程",
            Tone::Primary,
        )
        .clicked()
        {
            self.wizard(Purpose::Project);
            return;
        }
        let top = y + 42.;
        let left = rect(
            area.left(),
            top,
            (area.width() * 0.227).clamp(245., 342.),
            area.bottom() - top,
        );
        self.local_projects(ui, left);
        let right = Rect::from_min_max(pos2(left.right() + 16., top), area.max);
        let h = (right.height() * 0.385).clamp(209., 321.);
        let head = rect(right.left(), top, right.width(), h);
        self.active_card(ui, head);
        let list = Rect::from_min_max(pos2(right.left(), head.bottom() + 14.), right.max);
        self.plans(ui, list);
    }
    fn local_projects(&mut self, ui: &mut Ui, area: Rect) {
        plate(ui.painter(), area, PANEL);
        let top = area.top() + 18.;
        let mut entry = child(
            ui,
            rect(area.left() + 14., top, area.width() - 28., 41.),
            "find-project",
        );
        entry.add_sized(
            [entry.available_width(), 33.],
            TextEdit::singleline(&mut self.flow.project_search)
                .hint_text("搜索工程或机体")
                .margin(Margin::symmetric(11, 6)),
        );
        let mut view = child(
            ui,
            Rect::from_min_max(
                pos2(area.left() + 10., top + 51.),
                area.max - vec2(10., 54.),
            ),
            "recent",
        );
        let needle = self.flow.project_search.trim().to_lowercase();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut view, |ui| {
                let mut any = false;
                for i in (0..self.state.projects.len()).rev() {
                    let pr = &self.state.projects[i];
                    if !format!("{} {}", pr.name, pr.robot.name)
                        .to_lowercase()
                        .contains(&needle)
                    {
                        continue;
                    }
                    any = true;
                    let on = i == self.state.active;
                    let row = pad_row(ui, 76.);
                    let resp = hit(ui, row, ("openproject", i)).on_hover_text(format!(
                        "{}\n{} · 单击选择，双击打开",
                        pr.name, pr.robot.name
                    ));
                    let p = ui.painter();
                    if on || resp.hovered() {
                        p.rect_filled(row, 7, if on { BLUE_BG } else { RAISED });
                    }
                    if on {
                        p.rect_filled(rect(row.left(), row.top() + 15., 3., 46.), 1, FOCUS);
                    }
                    let at = row.left_center();
                    icon(
                        p,
                        at + vec2(26., -2.),
                        Icon::Folder,
                        21.,
                        if on { BLUE } else { SUB },
                    );
                    let width = row.width() - 57.;
                    fit_text(
                        p,
                        rect(at.x + 48., at.y - 25., width, 24.),
                        &pr.name,
                        heavy(15.),
                        if on { TEXT } else { SUB },
                    );
                    subtitle(
                        p,
                        rect(at.x + 48., at.y + 2., width, 22.),
                        format!("{}  ·  {} 个方案", pr.robot.name, pr.plans.len()),
                    );
                    if resp.clicked() && !on {
                        self.state.active = i;
                        self.changed_plan();
                        self.align_analysis_scene();
                    }
                    if resp.double_clicked() {
                        self.switch(Page::Layout)
                    }
                }
                if !any {
                    ui.add_space(25.);
                    sub(ui, "没有匹配的工程");
                }
            });
        let p = ui.painter();
        let x = area.left() + 19.;
        let y = area.bottom() - 26.;
        divider(p, rect(area.left(), area.bottom() - 52., area.width(), 1.));
        p.circle_filled(pos2(x + 3., y), 3., MINT);
        txt(
            p,
            pos2(x + 16., y),
            Align2::LEFT_CENTER,
            "本机保存   ·   支持离线使用",
            12.,
            SUB,
        );
    }
    fn active_card(&mut self, ui: &mut Ui, area: Rect) {
        let p = ui.painter().clone();
        let pr = self.state.project();
        let robot = &pr.robot;
        let plan = pr.plan();
        plate(&p, area, PANEL);
        let w = (area.width() * 0.51).clamp(335., 686.);
        let graphic = rect(
            area.right() - w,
            area.top() + 1.,
            w - 1.,
            area.height() - 2.,
        );
        let crop = image_rect(graphic, self.gpu.cad.aspect());
        let cover = (graphic.width() / crop.width()).max(graphic.height() / crop.height());
        let dest = Rect::from_center_size(graphic.center(), crop.size() * cover);
        let cp = p.with_clip_rect(graphic.intersect(p.clip_rect()));
        pic(&cp, dest, self.gpu.cad.ids[0]);
        for i in 0..76 {
            let v = i as f32 / 75.;
            let alpha = (1. - v).powi(2);
            cp.rect_filled(
                rect(
                    graphic.left() + i as f32 - 0.5,
                    graphic.top(),
                    1.5,
                    graphic.height(),
                ),
                0,
                PANEL.gamma_multiply(alpha),
            );
        }
        let x = area.left() + 24.;
        let label_w = area.width() - w - 32.;
        let y = area.top() + if area.height() < 230. { 23. } else { 32. };
        fit_text(
            &p,
            rect(x, y - 12., label_w, 26.),
            format!(
                "{}    /    {:.0} × {:.0} × {:.0} mm",
                robot.name, robot.mm[0], robot.mm[1], robot.mm[2]
            ),
            FontId::proportional(13.),
            BLUE,
        );
        fit_text(
            &p,
            rect(x, y + 16., label_w, 37.),
            &pr.name,
            heavy(if label_w > 400. { 25. } else { 22. }),
            TEXT,
        );
        let suby = y + 64.;
        subtitle(
            &p,
            rect(x, suby - 8., label_w, 26.),
            format!(
                "{}   ·   {} 台环视   {} 台主视   {} 盏灯",
                task_name(plan.scenario.settings.task),
                plan.count(),
                plan.units.iter().filter(|u| u.main && u.enabled).count(),
                plan.lamps.len()
            ),
        );
        if area.height() > 245. {
            let caption = if let Some(s) = pr.study() {
                let n = s.output.rows.len();
                let rate = pr
                    .viewed_row(pr.current)
                    .map_or(&s.base_near, |row| &row.near)
                    .blind();
                format!(
                    "{}    ·    近场盲区 {}    ·    {} 个候选",
                    if pr.selection().is_some() {
                        "候选预览"
                    } else {
                        "原方案"
                    },
                    crate::analysis_ui::per(rate),
                    n
                )
            } else {
                format!("当前方案    /    {}", plan.name)
            };
            subtitle(&p, rect(x, suby + 17., label_w, 26.), caption);
        }
        let btn = rect(x, area.bottom() - 60., 126., 37.);
        if command(
            ui,
            btn,
            "resume",
            Some(Icon::Layout),
            "继续设计",
            Tone::Primary,
        )
        .clicked()
        {
            self.switch(Page::Layout);
        }
        if command(
            ui,
            btn.translate(vec2(136., 0.)),
            "export",
            Some(Icon::Export),
            "导出工程",
            Tone::Secondary,
        )
        .clicked()
        {
            self.export_dialog();
        }
        let report_inline = label_w >= 394.;
        if report_inline
            && command(
                ui,
                btn.translate(vec2(272., 0.)),
                "project-word",
                Some(Icon::Table),
                "工程报告",
                Tone::Secondary,
            )
            .on_hover_text("导出整个工程的 Word 报告。每个方案采用上次选中的布局。")
            .clicked()
        {
            self.word_report(true);
        }
        let rect_more = rect(area.right() - 51., area.top() + 13., 36., 32.);
        let more = command(
            ui,
            rect_more,
            "more-project",
            Some(Icon::More),
            "",
            Tone::Secondary,
        )
        .on_hover_text("管理工程");
        Popup::menu(&more).show(|ui| {
            ui.set_min_width(148.);
            if !report_inline && ui.button("工程报告　Word").clicked() {
                self.word_report(true);
                ui.close();
            }
            if ui.button("重命名工程").clicked() {
                self.flow.rename = Some((None, self.state.project().name.clone()));
                ui.close();
            }
            if ui.button("复制工程").clicked() {
                let mut new = self.state.project().clone();
                let mut j = 1;
                let name = &self.state.project().name;
                loop {
                    new.name = format!("{name} · 副本 {j}");
                    if self.state.projects.iter().all(|p| p.name != new.name) {
                        break;
                    }
                    j += 1;
                }
                self.state.active = self.state.projects.len();
                self.state.projects.push(new);
                self.changed_plan();
                self.flow.project_search.clear();
                ui.close();
            }
            if ui.button("收录工程型号").clicked() {
                self.collect_models();
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(
                    self.state.projects.len() > 1,
                    Button::new(RichText::new("移除工程").color(RED)),
                )
                .clicked()
            {
                self.ask = Some(Confirm::DeleteProject(self.state.active));
                ui.close();
            }
        });
    }
    fn plans(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        plate(&p, r, PANEL);
        strong(
            &p,
            r.min + vec2(22., 30.),
            Align2::LEFT_CENTER,
            "工程方案",
            16.,
            TEXT,
        );
        txt(
            &p,
            r.min + vec2(104., 30.),
            Align2::LEFT_CENTER,
            self.state.project().plans.len(),
            14.,
            DIM,
        );
        if command(
            ui,
            rect(r.right() - 136., r.top() + 14., 118., 33.),
            "new-design",
            Some(Icon::Plus),
            "新建方案",
            Tone::Secondary,
        )
        .clicked()
        {
            self.wizard(Purpose::Plan);
        }
        let header = rect(r.left() + 1., r.top() + 61., r.width() - 2., 34.);
        p.rect_filled(header, 0, BAR);
        let x = r.left() + 22.;
        let wide = r.width() > 932.;
        let right = r.right() - 149.;
        let span = right - x;
        let cap = x + span * if wide { 0.265 } else { 0.33 };
        let cam = x + span * if wide { 0.42 } else { 0.535 };
        let light = x + span * if wide { 0.54 } else { 0.705 };
        let blind = x + span * if wide { 0.64 } else { 0.84 };
        let mass = x + span * 0.79;
        for (at, v) in [
            (x, "方案名称"),
            (cap, "观测任务"),
            (cam, "环视 / 主视"),
            (light, "补光灯"),
            (blind, "近场盲区"),
            (
                mass,
                if wide {
                    "相机总重 / 灯估算功耗"
                } else {
                    ""
                },
            ),
            (right, "操作"),
        ] {
            txt(
                &p,
                pos2(at, header.center().y),
                Align2::LEFT_CENTER,
                v,
                12.,
                SUB,
            );
        }
        let mut child = child(
            ui,
            Rect::from_min_max(header.left_bottom(), r.max - vec2(1., 7.)),
            "plan-list",
        );
        child.spacing_mut().item_spacing.y = 0.;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                let len = self.state.project().plans.len();
                for i in 0..len {
                    let pr = self.state.project();
                    let saved = &pr.plans[i];
                    let preview = pr.viewed_row(i);
                    let plan = preview.map_or(saved, |row| &row.plan);
                    let current = i == pr.current;
                    let main = plan.units.iter().filter(|u| u.enabled && u.main).count();
                    let row = pad_row(ui, if r.height() < 310. { 57. } else { 66. });
                    if !ui.is_rect_visible(row) {
                        continue;
                    }
                    let y = row.center().y;
                    let resp = hit(
                        ui,
                        rect(row.left(), row.top(), right - row.left() - 9., row.height()),
                        ("plan", i),
                    )
                    .on_hover_text(format!("{} · 单击选中，双击打开\n相机合计 {:.1} kg，灯组额定 {:.1} W，按亮度折算 {:.1} W",saved.name,crate::risk::mass(plan),plan.lamps.iter().map(|l| l.light.watts).sum::<f32>(),crate::risk::watts(plan)));
                    let shade = ui.painter();
                    if resp.hovered() {
                        shade.rect_filled(row, 0, RAISED);
                    }
                    if current {
                        shade.rect_filled(
                            rect(row.left(), row.top() + 12., 3., row.height() - 24.),
                            1,
                            FOCUS,
                        );
                    }
                    let has_results = pr.studies.get(&i).filter(|s| !s.output.rows.is_empty());
                    let num_y = if has_results.is_some() { y - 10. } else { y };
                    fit_text(
                        shade,
                        rect(x, num_y - 14., cap - x - 14., 28.),
                        &saved.name,
                        heavy(14.),
                        if current { BLUE } else { TEXT },
                    );
                    if let Some(s) = has_results {
                        let t = if preview.is_some() {
                            format!(
                                "预览 {} 台   ·   {} 个候选",
                                plan.count(),
                                s.output.rows.len()
                            )
                        } else {
                            format!("原方案   ·   {} 个候选", s.output.rows.len())
                        };
                        txt(shade, pos2(x, y + 12.), Align2::LEFT_CENTER, t, 12., SUB);
                    }
                    txt(
                        shade,
                        pos2(cap, y),
                        Align2::LEFT_CENTER,
                        task_name(plan.scenario.settings.task),
                        13.,
                        SUB,
                    );
                    txt(
                        shade,
                        pos2(cam, y),
                        Align2::LEFT_CENTER,
                        format!("{}  /  {}", plan.count(), main),
                        14.,
                        TEXT,
                    );
                    txt(
                        shade,
                        pos2(light, y),
                        Align2::LEFT_CENTER,
                        format!("{} 盏", plan.lamps.len()),
                        13.,
                        SUB,
                    );
                    if let Some(s) = pr.studies.get(&i) {
                        let rate = preview.map_or(&s.base_near, |r| &r.near).blind();
                        mono(
                            shade,
                            pos2(blind, y),
                            Align2::LEFT_CENTER,
                            crate::analysis_ui::per(rate),
                            13.5,
                            if rate * 100. <= saved.scenario.tolerance {
                                MINT
                            } else {
                                AMBER
                            },
                        );
                    } else {
                        txt(shade, pos2(blind, y), Align2::LEFT_CENTER, "—", 13., DIM);
                    }
                    if wide {
                        let kg = crate::risk::mass(plan);
                        let watts = crate::risk::watts(plan);
                        fit_text(
                            shade,
                            rect(mass, y - 13., right - mass - 12., 26.),
                            format!("{kg:.1} kg   /  {watts:.1} W"),
                            FontId::proportional(13.),
                            SUB,
                        );
                    }
                    divider(shade, rect(x, row.bottom(), r.width() - 44., 1.));
                    if resp.clicked() && !current {
                        self.state.project_mut().activate(i);
                        self.changed_plan();
                        self.align_analysis_scene();
                    }
                    if command(
                        ui,
                        rect(right - 11., y - 15., 52., 30.),
                        ("open-plan", i),
                        None,
                        "布局",
                        Tone::Quiet,
                    )
                    .clicked()
                        || resp.double_clicked()
                    {
                        self.choose_plan(i);
                    }
                    if command(
                        ui,
                        rect(right + 40., y - 15., 52., 30.),
                        ("sim-plan", i),
                        None,
                        "仿真",
                        Tone::Quiet,
                    )
                    .clicked()
                    {
                        self.choose_plan(i);
                        self.review_view(Page::Sim);
                    }
                    let menu = command(
                        ui,
                        rect(right + 93., y - 15., 34., 30.),
                        ("plan-more", i),
                        Some(Icon::More),
                        "",
                        Tone::Quiet,
                    )
                    .on_hover_text("方案操作");
                    Popup::menu(&menu).show(|ui| {
                        ui.set_min_width(144.);
                        if ui.button("重命名").clicked() {
                            self.flow.rename =
                                Some((Some(i), self.state.project().plans[i].name.clone()));
                            ui.close();
                        }
                        if ui
                            .add_enabled(len < 100, Button::new("复制此方案"))
                            .clicked()
                        {
                            let pr = self.state.project_mut();
                            let mut new = pr
                                .viewed_row(i)
                                .map_or_else(|| pr.plans[i].clone(), |row| row.plan.clone());
                            new.name = pr.unique_name(&format!("{} 副本", new.name));
                            pr.activate(pr.plans.len());
                            pr.plans.push(new);
                            self.changed_plan();
                            self.align_analysis_scene();
                            ui.close();
                        }
                        if ui.button("导出本方案 Word").clicked() {
                            self.state.project_mut().activate(i);
                            self.changed_plan();
                            self.align_analysis_scene();
                            self.word_report(false);
                            ui.close();
                        }
                        if ui.button("导出当前机位 CSV").clicked() {
                            self.state.project_mut().activate(i);
                            self.changed_plan();
                            self.align_analysis_scene();
                            self.export_installation();
                            ui.close();
                        }
                        ui.separator();
                        if ui
                            .add_enabled(len > 1, Button::new(RichText::new("移除方案").color(RED)))
                            .clicked()
                        {
                            self.ask = Some(Confirm::DeletePlan(i));
                            ui.close();
                        }
                    });
                }
            });
    }
}
