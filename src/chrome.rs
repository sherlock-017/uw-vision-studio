//! Window chrome shared by installation, simulation and analytical views.
use crate::{app::*, theme::*, workflow::*};
use egui::*;

impl Studio {
    pub(crate) fn header(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        let y = r.center().y;
        let x = r.right() - 18.;
        p.rect_filled(r, 0, BAR);
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1_f32, EDGE));
        brand(&p, pos2(33., y), 30.);
        strong(
            &p,
            pos2(60., y - 1.),
            Align2::LEFT_CENTER,
            "UW Vision Studio",
            18.,
            TEXT,
        );
        separator(&p, 224., y, 23.);
        let project = self.page == Page::Project;
        let devices = self.page == Page::Devices;
        let setup = self.page == Page::Setup;
        let wide = r.width() >= 1230.;
        if setup {
            if command(
                ui,
                rect(238., y - 16., 123., 32.),
                "cancel-setup-nav",
                Some(Icon::Back),
                "返回",
                Tone::Quiet,
            )
            .clicked()
            {
                self.leave_wizard();
                return;
            }
            strong(
                &p,
                r.center(),
                Align2::CENTER_CENTER,
                match self.flow.setup.as_ref().map(|w| w.purpose) {
                    Some(Purpose::Settings) => "分析设置",
                    Some(Purpose::Plan) => "新建方案",
                    _ => "新建工程",
                },
                16.,
                TEXT,
            );
            if command(
                ui,
                rect(x - 111., y - 16., 111., 32.),
                "catalog-setup",
                Some(Icon::Library),
                "设备库",
                Tone::Quiet,
            )
            .clicked()
            {
                self.catalog(
                    self.flow
                        .setup
                        .as_ref()
                        .map_or(1, |w| usize::from(w.step > 0)),
                )
            }
            return;
        }
        let a = rect(240., y - 17., 112., 34.);
        if command(
            ui,
            a,
            "home",
            Some(Icon::Home),
            "工程中心",
            if project { Tone::Selected } else { Tone::Quiet },
        )
        .on_hover_text("切换工程、创建方案、导入与导出")
        .clicked()
        {
            self.switch(Page::Project);
        }
        if devices || project {
            if command(
                ui,
                a.translate(vec2(119., 0.)),
                "lib-home",
                Some(Icon::Library),
                "设备库",
                if devices { Tone::Selected } else { Tone::Quiet },
            )
            .clicked()
            {
                self.switch(Page::Devices);
            }
            if devices {
                let back = self.flow.before_library;
                if command(
                    ui,
                    rect(488., y - 16., 156., 32.),
                    "leave-lib",
                    Some(Icon::Back),
                    match back {
                        Page::Setup => "返回配置",
                        Page::Project => "返回工程",
                        _ => "返回工作台",
                    },
                    Tone::Quiet,
                )
                .clicked()
                {
                    self.switch(back)
                }
            } else if command(
                ui,
                rect(488., y - 16., 134., 32.),
                "studio-home",
                Some(Icon::Layout),
                "进入工作台",
                Tone::Quiet,
            )
            .clicked()
            {
                self.switch(Page::Layout);
            }
        } else {
            let pr = self.state.project();
            let name_w = if wide { 190. } else { 133. };
            let project_b = rect(378., y - 16., name_w, 32.);
            icon(&p, pos2(360., y), Icon::Arrow, 13., DIM);
            let resp = hit(ui, project_b, "active-project")
                .on_hover_text(format!("{}  ·  返回工程中心", pr.name));
            fit_text(
                &p,
                project_b,
                &pr.name,
                heavy(14.),
                if resp.hovered() { BLUE } else { TEXT },
            );
            let mut idx = pr.current;
            let cw = if wide { 232. } else { 177. };
            let mut sel = child(
                ui,
                rect(project_b.right() + 8., y - 16., cw + 4., 36.),
                "plans",
            );
            let mut new = false;
            ComboBox::from_id_salt("plan-picker")
                .width(cw)
                .truncate()
                .selected_text(if !wide {
                    format!("{:02}   {}", idx + 1, short(&pr.base().name, 8))
                } else {
                    plan_label(pr, idx)
                })
                .show_ui(&mut sel, |ui| {
                    ui.set_min_width(250.);
                    sub(ui, format!("已存方案  ·  {}", pr.plans.len()));
                    if pr.plans.len() > 6 {
                        ui.add(
                            TextEdit::singleline(&mut self.flow.plan_search)
                                .hint_text("按名称筛选")
                                .desired_width(246.),
                        );
                    }
                    for (i, q) in pr.plans.iter().enumerate() {
                        if pr.plans.len() <= 6
                            || q.name
                                .to_lowercase()
                                .contains(&self.flow.plan_search.trim().to_lowercase())
                        {
                            ui.selectable_value(&mut idx, i, plan_label(pr, i))
                                .on_hover_text(&q.name);
                        }
                    }
                    ui.separator();
                    if ui.button("＋  新建方案").clicked() {
                        new = true;
                        ui.close();
                    }
                });
            if resp.clicked() {
                self.switch(Page::Project);
            }
            if idx != self.state.project().current {
                self.flow.plan_search.clear();
                self.choose_plan(idx)
            }
            if new {
                self.wizard(Purpose::Plan);
                return;
            }
            let b = rect(
                x - if wide { 370. } else { 278. },
                y - 16.,
                if wide { 98. } else { 34. },
                32.,
            );
            if command(
                ui,
                b,
                "catalog",
                Some(Icon::Library),
                if wide { "设备库" } else { "" },
                Tone::Quiet,
            )
            .on_hover_text("管理机体、相机与补光灯")
            .clicked()
            {
                self.switch(Page::Devices);
            }
        }
        if project {
            if command(
                ui,
                rect(x - 171., y - 16., 120., 32.),
                "home-help",
                Some(Icon::Help),
                "操作指南",
                Tone::Quiet,
            )
            .clicked()
            {
                self.help = true
            }
            if command(
                ui,
                rect(x - 40., y - 16., 38., 32.),
                "save-db",
                Some(Icon::Save),
                "",
                Tone::Quiet,
            )
            .on_hover_text("保存到本机 · Ctrl+S")
            .clicked()
            {
                self.save_data(true)
            }
            return;
        }
        let base = x - if wide { 249. } else { 220. };
        separator(&p, base - 9., y, 21.);
        for (i, ic, caption, ok) in [
            (
                0,
                Icon::Undo,
                "撤销   Ctrl+Z",
                !self.history.undo.is_empty(),
            ),
            (
                1,
                Icon::Redo,
                "重做   Ctrl+Y",
                !self.history.redo.is_empty(),
            ),
        ] {
            let b = rect(base + 34. * i as f32, y - 16., 32., 32.);
            if ok {
                if command(ui, b, ("history", i), Some(ic), "", Tone::Quiet)
                    .on_hover_text(caption)
                    .clicked()
                {
                    self.history(i == 1);
                }
            } else {
                icon(&p, b.center(), ic, 17., rgb(0x657489));
            }
        }
        let changed = self.state != self.history.saved || devices && self.model_pending();
        let status = if changed { "保存" } else { "已保存" };
        let label = rect(base + 78., y - 16., if wide { 112. } else { 92. }, 32.);
        if command(
            ui,
            label,
            "save",
            Some(if changed { Icon::Save } else { Icon::Check }),
            status,
            if changed {
                Tone::Secondary
            } else {
                Tone::Quiet
            },
        )
        .on_hover_text("保存到本机   Ctrl+S")
        .clicked()
        {
            self.save_data(true)
        }
        if command(
            ui,
            rect(x - 34., y - 17., 34., 34.),
            "help",
            Some(Icon::Help),
            "",
            Tone::Quiet,
        )
        .on_hover_text("操作指南   F1")
        .clicked()
        {
            self.help = true
        }
    }

    pub(crate) fn viewbar(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        let y = r.center().y;
        let right = r.right() - 18.;
        p.rect_filled(r, 0, PANEL);
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1_f32, EDGE));
        for (i, (page, name, ic)) in [
            (Page::Layout, "安装布局", Icon::Layout),
            (Page::Sim, "仿真验证", Icon::Drive),
            (Page::Analyze, "分析详情", Icon::Chart),
        ]
        .into_iter()
        .enumerate()
        {
            let b = rect(13. + i as f32 * 123., r.top(), 116., r.height());
            let on = self.page == page;
            let a = hit(ui, b, ("workspace", i));
            let c = if on {
                BLUE
            } else if a.hovered() {
                TEXT
            } else {
                SUB
            };
            if on {
                p.rect_filled(
                    rect(b.left() + 8., b.bottom() - 3., b.width() - 16., 3.),
                    1,
                    FOCUS,
                );
            }
            icon(&p, pos2(b.left() + 24., y), ic, 18., c);
            strong(
                &p,
                pos2(b.left() + 41., y),
                Align2::LEFT_CENTER,
                name,
                14.,
                c,
            );
            if a.clicked() && !on {
                self.review_view(page)
            }
        }
        let pr = self.state.project();
        let selected = pr.selection();
        let n = pr.plan().count();
        let task = task_name(pr.base().scenario.settings.task);
        let settings = rect(right - 113., y - 16., 113., 32.);
        let mut preview = None;
        let mut accept = false;
        if let Some(s) = pr.study().filter(|s| !s.output.rows.is_empty()) {
            let end = if selected.is_some() {
                settings.left() - 130.
            } else {
                settings.left() - 14.
            };
            let mut list = child(ui, rect(end - 193., y - 16., 196., 36.), "candidates");
            ComboBox::from_id_salt("view-choice")
                .width(188.)
                .truncate()
                .selected_text(
                    RichText::new(if selected.is_some() {
                        format!("候选预览    {n} 台环视")
                    } else {
                        format!("原方案    {n} 台环视")
                    })
                    .color(if selected.is_some() { BLUE } else { TEXT }),
                )
                .show_ui(&mut list, |ui| {
                    ui.set_min_width(216.);
                    if ui
                        .selectable_label(
                            selected.is_none(),
                            format!("原方案     {} 台环视", pr.base().count()),
                        )
                        .clicked()
                    {
                        preview = Some(None);
                    }
                    ui.separator();
                    sub(ui, "候选方案     /     近场盲区");
                    for (i, row) in s.output.rows.iter().enumerate() {
                        if ui
                            .selectable_label(
                                selected == Some(i),
                                format!(
                                    "{} 台环视       {}  {}",
                                    row.plan.count(),
                                    crate::analysis_ui::per(row.near.blind()),
                                    if s.best(&pr.base().scenario) == Some(i)
                                        && !s.keep_source(&pr.base().scenario)
                                    {
                                        "推荐"
                                    } else {
                                        ""
                                    }
                                ),
                            )
                            .clicked()
                        {
                            preview = Some(Some(i));
                        }
                    }
                });
            if selected.is_some() {
                accept = command(
                    ui,
                    rect(settings.left() - 121., y - 16., 112., 32.),
                    "accept",
                    Some(Icon::Check),
                    "采用方案",
                    Tone::Primary,
                )
                .on_hover_text("另存当前候选，保留原方案")
                .clicked()
            }
            if end - 193. > 545. {
                txt(
                    &p,
                    pos2(end - 211., y),
                    Align2::RIGHT_CENTER,
                    task,
                    13.,
                    SUB,
                );
            }
        } else {
            let count = if n == 0 {
                "待布置环视相机".to_owned()
            } else {
                format!(
                    "{} 台环视     {} 台主视",
                    n,
                    pr.plan()
                        .units
                        .iter()
                        .filter(|u| u.enabled && u.main)
                        .count()
                )
            };
            txt(
                &p,
                pos2(settings.left() - 22., y),
                Align2::RIGHT_CENTER,
                format!("{task}     /     {count}"),
                13.,
                SUB,
            );
        }
        if let Some(i) = preview {
            self.preview_candidate(i);
        }
        if accept {
            self.accept_preview(false);
        }
        if command(
            ui,
            settings,
            "edit-task",
            Some(Icon::Adjust),
            "分析设置",
            Tone::Secondary,
        )
        .on_hover_text("调整覆盖任务、设备与约束条件")
        .clicked()
        {
            self.wizard(Purpose::Settings);
        }
    }
}
