//! Review-first workbench: geometry, diagnostics and live camera textures are linked.
use crate::{
    analysis::Surface,
    analysis_ui::{coverage_label, per},
    app::*,
    sim::*,
    theme::*,
    workflow::*,
};
use egui::*;

fn show_pose(ui: &mut Ui, pose: &crate::model::Pose, lamp: bool, compact: bool, dense: bool) {
    for (values, keys) in [
        (pose.xyz, ["X 前", "Y 左", "Z 上"]),
        (pose.angles, ["左偏航", "下俯", "滚转"]),
    ] {
        let b = pad_row(
            ui,
            if dense {
                38.
            } else if compact {
                41.
            } else {
                47.
            },
        );
        let is_deg = keys[0] == "左偏航";
        for (j, num) in values.into_iter().enumerate() {
            let x = b.left() + b.width() * j as f32 / 3.;
            txt(
                ui.painter(),
                pos2(x, b.top() + 9.),
                Align2::LEFT_CENTER,
                keys[j],
                12.,
                DIM,
            );
            mono(
                ui.painter(),
                pos2(x, b.bottom() - 11.),
                Align2::LEFT_CENTER,
                format!("{num:.1}{}", if is_deg { "°" } else { "" }),
                13.,
                TEXT,
            );
        }
    }
    if !compact {
        sub(
            ui,
            if lamp {
                "位置取出光面中心，单位 mm"
            } else {
                "位置以相机后端面为基准，单位 mm"
            },
        );
    }
}

fn related_camera(
    report: &crate::analysis::Report,
    plan: &crate::model::Plan,
    lamp: usize,
) -> Option<usize> {
    let eye = report.near_lamps.get(lamp)?.most_overlap()?;
    let id = &report.rig.bodies[report.rig.eyes[eye].1].0;
    plan.units.iter().position(|u| u.id == *id)
}

fn margin(r: Rect, pad: f32) -> Rect {
    r.shrink2(vec2(pad, 0.))
}
fn field(ui: &mut Ui, k: &str, v: impl ToString, fg: Color32) {
    let row = pad_row(ui, 21.);
    let p = ui.painter();
    txt(p, row.left_center(), Align2::LEFT_CENTER, k, 13., DIM);
    let t = v.to_string();
    let w = p
        .layout_no_wrap(t.clone(), FontId::proportional(13.5), fg)
        .size()
        .x
        .min(row.width() - 74.);
    fit_text(
        p,
        rect(row.right() - w - 1., row.top(), w + 1., row.height()),
        t,
        FontId::proportional(13.5),
        fg,
    );
}

// Only add the tradeoff plot where it fits without hiding a row.
// All marks select the same candidates as the table above.
fn tradeoff(
    ui: &mut Ui,
    r: Rect,
    study: &crate::model::Study,
    cfg: &crate::model::Scenario,
    selected: Option<usize>,
) -> Option<usize> {
    let rows = &study.output.rows;
    if r.height() < 90. || rows.len() < 2 {
        return None;
    }
    let p = ui.painter().clone();
    let y = r.top() + 14.;
    let top = rows.iter().map(|row| row.near.blind()).fold(0.0, f64::max);
    let low = rows.iter().map(|row| row.near.blind()).fold(1.0, f64::min);
    let delta = (top - low).max(0.0001);
    let chart = Rect::from_min_max(r.min + vec2(51., 33.), r.max - vec2(13., 25.));
    let point = |i: usize, rate: f64| {
        pos2(
            chart.left() + chart.width() * i as f32 / (rows.len() - 1) as f32,
            chart.bottom() - chart.height() * ((rate - low) / delta) as f32,
        )
    };
    let threshold = cfg.tolerance / 100.;
    for (value, y) in [(top, chart.top()), (low, chart.bottom())] {
        mono(
            &p,
            pos2(chart.left() - 8., y),
            Align2::RIGHT_CENTER,
            per(value),
            11.,
            DIM,
        );
    }
    let show_threshold = cfg.threshold() && (low..=top).contains(&threshold);
    txt(
        &p,
        pos2(r.left(), y),
        Align2::LEFT_CENTER,
        "近场盲区变化",
        12.,
        SUB,
    );
    if show_threshold {
        txt(
            &p,
            pos2(r.right(), y),
            Align2::RIGHT_CENTER,
            format!("虚线  {:.1}%", cfg.tolerance),
            12.,
            MINT,
        );
        let line = [point(0, threshold), point(rows.len() - 1, threshold)];
        for s in Shape::dashed_line(&line, Stroke::new(1_f32, MINT.gamma_multiply(0.72)), 5., 4.) {
            p.add(s);
        }
    }
    let points: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| point(i, row.near.blind()))
        .collect();
    p.add(Shape::line(
        points.clone(),
        Stroke::new(1.5_f32, rgb(0x669cd9)),
    ));
    let mut clicked = None;
    let half = chart.width() / (rows.len() - 1) as f32 * 0.49;
    for (i, (&pos, row)) in points.iter().zip(rows).enumerate() {
        let b = rect(
            pos.x - half.max(8.),
            chart.top() - 6.,
            2. * half.max(8.),
            chart.height() + 27.,
        )
        .intersect(r);
        let a = hit(ui, b, ("trend", i)).on_hover_text(format!(
            "{} 台  ·  盲区 {}",
            row.plan.count(),
            per(row.near.blind())
        ));
        let active = a.hovered() || selected == Some(i);
        if active {
            p.circle_filled(pos, 7., FOCUS.gamma_multiply(0.30));
        }
        p.circle_filled(
            pos,
            if active { 4.5 } else { 3. },
            if active { TEXT } else { BLUE },
        );
        mono(
            &p,
            pos2(pos.x, chart.bottom() + 15.),
            Align2::CENTER_CENTER,
            format!("{}", row.plan.count()),
            11.5,
            if active { TEXT } else { DIM },
        );
        if a.clicked() {
            clicked = Some(i)
        }
    }
    clicked
}

impl Studio {
    pub(crate) fn panes(&self, r: Rect) -> [Rect; 4] {
        let width = r.width();
        let base = |i: usize, v: f32| {
            if self.splits[i] > 0. {
                self.splits[i]
            } else {
                v
            }
        };
        let left_w =
            base(0, (width * 0.211).min(318.)).clamp(244., (width - 784.).clamp(244., 460.));
        let right_w = base(1, (width * 0.222).min(350.))
            .clamp(276., (width - left_w - 508.).clamp(276., 480.));
        let left = rect(r.left(), r.top(), left_w, r.height());
        let right = rect(r.right() - right_w, r.top(), right_w, r.height());
        let gap = if r.width() > 1200. { 12. } else { 9. };
        let center = rect(
            left.right() + gap,
            r.top(),
            right.left() - left.right() - 2. * gap,
            r.height(),
        );
        let sample = if self.flow.preview_strip && !self.state.plan().units.is_empty() {
            base(2, (center.height() * 0.282).min(268.)).clamp(
                149.,
                (center.width() * 0.22 + 65.)
                    .min(center.height() - 335.)
                    .clamp(149., 380.),
            )
        } else {
            43.
        };
        let model = rect(
            center.left(),
            center.top(),
            center.width(),
            center.height() - sample - gap,
        );
        let strip = rect(
            center.left(),
            center.bottom() - sample,
            center.width(),
            sample,
        );
        [
            left,
            if self.flow.expanded { r } else { model },
            strip,
            right,
        ]
    }
    pub fn layout(&mut self, ui: &mut Ui, r: Rect) {
        if let Some(mut tools) = self.precision.take() {
            if tools.show(self, ui, r) {
                self.precision = Some(tools);
            }
            return;
        }
        let [left, model, strip, right] = self.panes(r);
        let edit = self.flow.editing && self.state.project().selection().is_none();
        let expanded = self.flow.expanded;
        // Fill the viewport before side actions. A click changing plans will
        // be displayed on the very next GPU frame, never with old labels.
        self.model_panel(ui, model);
        if expanded {
            return;
        }
        self.adjust_panes(ui, r, left, model, strip, right);
        self.preview_bar(ui, strip);
        if edit {
            self.edit_panel(ui, left, right);
        } else {
            self.summary_panel(ui, right, false);
            self.search_panel(ui, left);
        }
    }
    fn adjust_panes(
        &mut self,
        ui: &mut Ui,
        stage: Rect,
        left: Rect,
        model: Rect,
        strip: Rect,
        right: Rect,
    ) {
        let gap = model.left() - left.right();
        for (i, handle) in [
            rect(left.right(), left.top(), gap, left.height()),
            rect(right.left() - gap, right.top(), gap, right.height()),
            rect(
                strip.left(),
                model.bottom(),
                strip.width(),
                strip.top() - model.bottom(),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if i == 2 && (!self.flow.preview_strip || self.state.plan().units.is_empty()) {
                continue;
            }
            let response = ui
                .interact(handle, ui.id().with(("split", i)), Sense::click_and_drag())
                .on_hover_cursor(if i == 2 {
                    CursorIcon::ResizeVertical
                } else {
                    CursorIcon::ResizeHorizontal
                })
                .on_hover_text("拖动调整尺寸，双击恢复默认");
            crate::shots::track(("split", i), handle);
            if response.hovered() || response.dragged() {
                let size = if i == 2 { vec2(70., 3.) } else { vec2(3., 70.) };
                ui.painter().rect_filled(
                    Rect::from_center_size(handle.center(), size),
                    2,
                    if response.dragged() { BLUE } else { DIM },
                );
            }
            if response.dragged()
                && let Some(p) = response.interact_pointer_pos()
            {
                let dist = match i {
                    0 => p.x - stage.left(),
                    1 => stage.right() - p.x,
                    _ => stage.bottom() - p.y,
                };
                self.splits[i] = (dist - gap * 0.5).round().clamp(120., 550.);
                let resolved = self.panes(stage);
                self.splits[i] = match i {
                    0 => resolved[0].width(),
                    1 => resolved[3].width(),
                    _ => resolved[2].height(),
                };
                ui.ctx().request_repaint();
            }
            if response.double_clicked() {
                self.splits[i] = 0.;
            }
            if (response.double_clicked() || response.drag_stopped())
                && let Err(e) = self.store.set_split(i, self.splits[i])
            {
                self.warn(format!("窗格尺寸未保存 · {e}"));
            }
        }
    }
    fn edit_panel(&mut self, ui: &mut Ui, left: Rect, right: Rect) {
        let p = ui.painter().clone();
        plate(&p, left, PANEL);
        strong(
            &p,
            left.min + vec2(17., 25.),
            Align2::LEFT_CENTER,
            "安装设备",
            16.,
            TEXT,
        );
        if self
            .flow
            .edit_start
            .as_ref()
            .is_some_and(|s| s.plan != *self.state.plan())
            && command(
                ui,
                rect(left.right() - 113., left.top() + 10., 104., 30.),
                "restore-edit",
                Some(Icon::Reset),
                "还原本次",
                Tone::Quiet,
            )
            .on_hover_text("恢复进入调整模式时的机位与灯具，可用 Ctrl+Z 撤销")
            .clicked()
        {
            self.restore_edit();
        }
        let list = Rect::from_min_max(left.min + vec2(10., 51.), left.max - vec2(10., 61.));
        self.equipment_tree(ui, list);
        let b = rect(
            left.left() + 14.,
            left.bottom() - 49.,
            left.width() - 28.,
            35.,
        );
        if command(ui, b, "done", Some(Icon::Check), "完成调整", Tone::Primary).clicked() {
            self.flow.editing = false;
            self.snap = None;
            self.flow.request_review = true;
        }
        plate(&p, right, PANEL);
        let mut form = child(
            ui,
            Rect::from_min_max(right.min + vec2(14., 13.), right.max - vec2(14., 68.)),
            "edit-form",
        );
        form.spacing_mut().item_spacing.y = 6.;
        ScrollArea::vertical()
            .id_salt("unit-props")
            .auto_shrink([false, false])
            .show(&mut form, |ui| self.properties(ui));
        divider(
            &p,
            rect(right.left(), right.bottom() - 60., right.width(), 1.),
        );
        let b = rect(
            right.left() + 13.,
            right.bottom() - 46.,
            right.width() - 26.,
            32.,
        );
        let mut label = "评估中".to_owned();
        let mut color = SUB;
        if let Some(report) = self.analysis.report(&self.state) {
            label = format!("近场盲区   {}", per(report.near.blind()));
            color = if report.near.blind() * 100. > self.state.plan().scenario.tolerance {
                AMBER
            } else {
                MINT
            };
        }
        if let Some(report) = self.analysis.report(&self.state)
            && let Some(old) = &self.flow.edit_start
            && let Some(rate) = old.near
            && old.plan != *self.state.plan()
        {
            let change = (report.near.blind() - rate) * 100.;
            if change.abs() >= 0.005 {
                color = if change < 0. { MINT } else { AMBER };
            }
            label = format!("盲区 {}   {:+.2}", per(report.near.blind()), change);
            ui.interact(
                rect(b.left(), b.top(), b.width() - 115., b.height()),
                ui.id().with("edit-diff"),
                Sense::hover(),
            )
            .on_hover_text(format!(
                "调整前 {}，当前 {}。变化 {change:+.2} 个百分点。可在仿真中同帧对比。",
                per(rate),
                per(report.near.blind())
            ));
        }
        fit_text(
            &p,
            rect(b.left(), b.top(), b.width() - 113., b.height()),
            label,
            FontId::proportional(13.),
            color,
        );
        if command(
            ui,
            rect(b.right() - 110., b.top(), 110., 32.),
            "go-check",
            Some(Icon::Chart),
            "查看分析",
            Tone::Secondary,
        )
        .clicked()
        {
            self.flow.table = false;
            self.review_view(Page::Analyze);
        }
    }
    fn preview_bar(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        plate(&p, r, BAR);
        let empty = self.state.plan().units.is_empty();
        let enabled = self.flow.preview_strip && !empty;
        let y = r.top() + 21.;
        if command(
            ui,
            rect(r.left() + 6., y - 16., 114., 32.),
            "show-live",
            Some(if enabled { Icon::Chevron } else { Icon::Arrow }),
            "仿真预览",
            Tone::Quiet,
        )
        .on_hover_text("展开或收起多路预览")
        .clicked()
            && !empty
        {
            self.flow.preview_strip = !self.flow.preview_strip;
            self.sim.control().playing = false;
            self.dirty = true;
        }
        if empty {
            txt(
                &p,
                pos2(r.right() - 14., y),
                Align2::RIGHT_CENTER,
                "添加相机后可预览",
                13.,
                SUB,
            );
            return;
        }
        if enabled {
            let run = self.sim.clock().playing;
            let title = if run {
                "暂停"
            } else if self.sim.clock().mode == Mode::Pilot {
                "巡检预演"
            } else {
                "继续"
            };
            if command(
                ui,
                rect(r.left() + 122., y - 14., 98., 28.),
                "play-live",
                Some(if run { Icon::Pause } else { Icon::Play }),
                title,
                if run { Tone::Selected } else { Tone::Secondary },
            )
            .clicked()
            {
                if !run && self.sim.clock().mode == Mode::Pilot {
                    self.sim.reset(Mode::Route);
                }
                if !run
                    && self.sim.clock().mode == Mode::Replay
                    && self.sim.clock().replay >= self.sim.clock().trace.len()
                {
                    self.sim.reset(Mode::Replay);
                }
                self.sim.control().playing = !run;
                self.dirty = true;
            }
            if r.width() > 533. {
                let secs = self.sim.clock().t as u32;
                mono(
                    &p,
                    pos2(r.left() + 232., y),
                    Align2::LEFT_CENTER,
                    format!("{:02}:{:02}", secs / 60, secs % 60),
                    13.,
                    DIM,
                );
            }
            let x = if r.width() > 533. {
                r.left() + 300.
            } else {
                r.left() + 223.
            };
            if r.right() - x > 246. {
                let altitude = self.state.project().base().scenario.settings.altitude;
                let b = rect(x, y - 14., 117., 28.);
                if command(
                    ui,
                    b,
                    "match-altitude",
                    Some(Icon::Reset),
                    &format!("离底 {:.2} m", self.sim.pose.pos.z),
                    Tone::Quiet,
                )
                .on_hover_text(format!(
                    "暂停并回到分析起点 · 水平姿态，离底 {altitude:.2} m"
                ))
                .clicked()
                {
                    self.align_analysis_scene();
                }
            }
        }
        if r.width() >= 671. || !enabled {
            let mut quality = child(
                ui,
                rect(r.right() - 242., y - 15., 111., 33.),
                "preview-resolution",
            );
            self.quality_menu(&mut quality, true);
        }
        if command(
            ui,
            rect(r.right() - 129., y - 15., 126., 30.),
            "expand-live",
            Some(Icon::Expand),
            "展开仿真",
            Tone::Quiet,
        )
        .clicked()
        {
            self.expand_stream(None);
        }
        if !enabled {
            return;
        }
        let plan = self.state.plan();
        let related = if let EditType::Light(l) = self.editor {
            self.analysis
                .report(&self.state)
                .and_then(|rep| related_camera(rep, plan, l))
        } else {
            None
        };
        let slot = match self.editor {
            EditType::Unit(k) if k < plan.units.len() => k,
            _ => related.unwrap_or_else(|| {
                plan.units
                    .iter()
                    .position(|u| u.enabled && !u.main)
                    .unwrap_or(0)
            }),
        };
        let unit = &plan.units[slot];
        let n = if r.width() > 657. { 3 } else { 2 };
        let col = (r.width() - 12.) / n as f32;
        let mut open = None;
        for i in 0..n {
            let idx = if n == 3 { i } else { i + 1 };
            let b = rect(
                r.left() + 9. + i as f32 * col,
                r.top() + 41.,
                col - 6.,
                r.height() - 50.,
            );
            let resp = hit(ui, b, ("inline-preview", idx));
            let camera = idx == 1;
            let (label, tex, aspect) = match idx {
                0 => (
                    "外部场景".to_owned(),
                    self.gpu.views.ids.first().copied(),
                    self.gpu.views.aspect(),
                ),
                1 => (
                    if related.is_some() {
                        format!("{}   补光关联", unit.id)
                    } else {
                        format!("{}   {}", unit.id, short(&unit.label, 6))
                    },
                    self.gpu.streams.ids.get(slot).copied(),
                    unit.camera.width as f32 / unit.camera.height as f32,
                ),
                _ => (
                    match self.view.stitch {
                        Stitch::Depth => "深度融合",
                        Stitch::Bowl => "碗面融合",
                        Stitch::Flat => "鸟瞰融合",
                        Stitch::Ring => "环带展开",
                        Stitch::Sphere => "球面展开",
                    }
                    .to_owned(),
                    self.gpu.views.ids.get(2).copied(),
                    match self.view.stitch {
                        Stitch::Ring => 3.6,
                        Stitch::Sphere => 2.,
                        _ => self.gpu.views.aspect(),
                    },
                ),
            };
            let c = p.with_clip_rect(b);
            c.rect_filled(b, 5, BG);
            if let Some(id) = tex
                && (!camera || unit.enabled)
            {
                let fit = image_rect(b, aspect);
                let cover = (b.width() / fit.width())
                    .max(b.height() / fit.height())
                    .min(if camera || idx == 2 { 1. } else { 1.25 });
                let frame = Rect::from_center_size(b.center(), fit.size() * cover);
                pic(&c, frame, id);
                if camera
                    && let Some(pin) = self.flow.trace
                    && let Some(uv) = unit.optic(self.ocean.zoom).project(pin.q)
                {
                    crate::monitor::mark_pixel(&c, frame, uv);
                    let tip = rect(b.right() - 71., b.bottom() - 24., 66., 19.);
                    c.rect_filled(tip, 3, Color32::from_black_alpha(175));
                    txt(
                        &c,
                        tip.center(),
                        Align2::CENTER_CENTER,
                        "理论投影",
                        11.5,
                        AMBER,
                    );
                }
            } else {
                txt(
                    &c,
                    b.center(),
                    Align2::CENTER_CENTER,
                    "输入已关闭",
                    12.,
                    DIM,
                );
            }
            let cap = rect(
                b.left() + 5.,
                b.top() + 5.,
                (label.chars().count() as f32 * 12. + 23.).min(b.width() - 10.),
                23.,
            );
            c.rect_filled(cap, 4, Color32::from_black_alpha(171));
            fit_text(&c, margin(cap, 7.), label, FontId::proportional(12.), TEXT);
            if resp.hovered() {
                c.rect_stroke(b, 5, Stroke::new(1.75_f32, FOCUS), StrokeKind::Inside);
                icon(
                    &c,
                    b.right_bottom() - vec2(18., 18.),
                    Icon::Expand,
                    18.,
                    TEXT,
                );
            }
            if resp.clicked() {
                open = Some(idx);
            }
        }
        if let Some(idx) = open {
            self.expand_stream((idx == 1).then_some(slot));
            if idx == 2 {
                self.focus = Some(Focus::Fuse);
            }
        }
    }
    fn search_panel(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        plate(&p, r, PANEL);
        let compact = r.height() < 665.;
        let pad = if r.width() < 265. { 12. } else { 16. };
        let x = r.left() + pad;
        let y = r.top() + if compact { 21. } else { 26. };
        let w = r.width() - pad * 2.;
        strong(&p, pos2(x, y), Align2::LEFT_CENTER, "分析任务", 16., TEXT);
        if command(
            ui,
            rect(r.right() - pad - 73., y - 14., 73., 28.),
            "change",
            Some(Icon::Pencil),
            "修改",
            Tone::Quiet,
        )
        .clicked()
        {
            self.wizard(Purpose::Settings);
            return;
        }
        let pr = self.state.project();
        let s = &pr.base().scenario;
        let row = if compact { 24. } else { 28. };
        let top = y + if compact { 31. } else { 38. };
        for (k, (title, value)) in [
            ("机体", pr.robot.name.clone()),
            ("相机", s.camera.clone()),
            ("任务", task_name(s.settings.task).into()),
            (
                "安装",
                format!("{}  ·  最多 {} 台", fit_label(s.fit), s.cap),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let yy = top + k as f32 * row;
            txt(&p, pos2(x, yy), Align2::LEFT_CENTER, title, 13., DIM);
            fit_text(
                &p,
                rect(x + 47., yy - 13., w - 47., 26.),
                &value,
                FontId::proportional(if k == 1 { 13. } else { 13.5 }),
                TEXT,
            );
            ui.interact(
                rect(x + 45., yy - 11., w - 45., 22.),
                ui.id().with(("job-value", k)),
                Sense::hover(),
            )
            .on_hover_text(value);
        }
        let b = rect(
            x,
            top + row * 3. + if compact { 21. } else { 28. },
            w,
            if compact { 33. } else { 37. },
        );
        let busy = self.analysis.busy() && self.analysis.searching;
        let s = self.state.project().study();
        let has = s.is_some_and(|s| !s.output.rows.is_empty());
        if command(
            ui,
            b,
            "start",
            Some(if busy { Icon::Stop } else { Icon::Spark }),
            if busy {
                "停止分析"
            } else if has {
                "重新分析"
            } else {
                "智能分析"
            },
            if busy || has {
                Tone::Secondary
            } else {
                Tone::Primary
            },
        )
        .on_hover_text("保留主相机、灯具和锁定机位，只重新搜索环视布局")
        .clicked()
        {
            if busy {
                self.analysis.cancel();
            } else {
                self.evaluate(true);
            }
            return;
        }
        let next = b.bottom() + if compact { 12. } else { 17. };
        divider(&p, rect(r.left(), next, r.width(), 1.));
        let content = Rect::from_min_max(
            pos2(x, next + if compact { 9. } else { 13. }),
            r.max - vec2(pad, 10.),
        );
        if busy {
            let mut a = child(ui, content, "searching");
            a.add_space(6.);
            a.horizontal(|ui| {
                ui.spinner();
                title(ui, "正在寻找可行机位");
            });
            a.add_space(8.);
            a.label(&self.analysis.progress);
            line(&mut a);
            sub(
                &mut a,
                "先检查目标面，再按近场盲区比较不同台数。计算结束后自动显示推荐机位。",
            );
            return;
        }
        if let Some(study) = self.state.project().study()
            && study.output.rows.is_empty()
        {
            let message = study.output.message.clone();
            let mut a = child(ui, content, "search-empty");
            ScrollArea::vertical().show(&mut a, |ui| {
                tag(ui, "本次未找到可用候选", AMBER);
                sub(ui, message);
                line(ui);
                sub(ui, "检查镜头视场、安装方式和台数上限。已装设备保持不变。");
                let retry = primary(ui, "调整约束");
                crate::shots::track("retry-setup", retry.interact_rect);
                if retry.clicked() {
                    self.wizard(Purpose::Settings);
                }
            });
        } else if has {
            self.candidates(ui, content);
        } else {
            let y = content.top() + 17.;
            strong(&p, pos2(x, y), Align2::LEFT_CENTER, "已装设备", 15., TEXT);
            if command(
                ui,
                rect(content.right() - 90., y - 14., 90., 28.),
                "edit",
                Some(Icon::Pencil),
                "调整",
                Tone::Quiet,
            )
            .clicked()
            {
                self.flow.editing = true;
            }
            let b = rect(x, y + 23., w, content.bottom() - y - 24.);
            let mut nav = child(ui, b, "fast-tree");
            nav.spacing_mut().item_spacing.y = 2.;
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(&mut nav, |ui| {
                    let pr = self.state.project();
                    let mut selected = None;
                    for (i, u) in pr.plan().units.iter().enumerate() {
                        let row = pad_row(ui, 34.);
                        let res = hit(ui, row, ("unit", i));
                        let yes = self.editor == EditType::Unit(i);
                        let c = if yes {
                            BLUE
                        } else if u.main {
                            AMBER
                        } else {
                            SUB
                        };
                        let p = ui.painter();
                        if yes || res.hovered() {
                            p.rect_filled(row, 5, if yes { BLUE_BG } else { RAISED });
                        }
                        icon(p, row.left_center() + vec2(15., 0.), Icon::Camera, 15., c);
                        mono(
                            p,
                            row.left_center() + vec2(33., 0.),
                            Align2::LEFT_CENTER,
                            &u.id,
                            13.,
                            c,
                        );
                        fit_text(
                            p,
                            rect(row.left() + 75., row.top(), row.width() - 99., 34.),
                            &u.label,
                            FontId::proportional(13.),
                            if yes { TEXT } else { SUB },
                        );
                        if u.locked || !u.enabled {
                            icon(
                                p,
                                row.right_center() - vec2(15., 0.),
                                if u.enabled { Icon::Lock } else { Icon::Off },
                                14.,
                                DIM,
                            );
                        }
                        if res.clicked() {
                            selected = Some(i)
                        }
                        if res.double_clicked() {
                            self.flow.editing = true;
                        }
                    }
                    if !pr.plan().lamps.is_empty() {
                        ui.add_space(5.);
                        let row = pad_row(ui, 33.);
                        if command(
                            ui,
                            row,
                            "all-lights",
                            Some(Icon::Light),
                            &format!("补光灯   {} 盏", pr.plan().lamps.len()),
                            Tone::Secondary,
                        )
                        .clicked()
                        {
                            self.flow.editing = true;
                            self.editor = EditType::Light(0);
                            self.dirty = true;
                        }
                    }
                    if pr.plan().count() == 0 {
                        ui.add_space(9.);
                        sub(ui, "点“智能分析”生成机位，或进入调整模式手动添加相机。");
                    }
                    if let Some(i) = selected {
                        self.show_unit(i);
                    }
                });
        }
    }

    fn candidates(&mut self, ui: &mut Ui, r: Rect) {
        let pr = self.state.project();
        let Some(study) = pr.study() else { return };
        let selected = pr.selection();
        let mut cfg = pr.base().scenario.clone();
        let compact = r.height() < 409.;
        let p = ui.painter().clone();
        let y = r.top() + 13.;
        strong(
            &p,
            pos2(r.left(), y),
            Align2::LEFT_CENTER,
            "候选方案",
            15.,
            TEXT,
        );
        txt(
            &p,
            pos2(r.right(), y),
            Align2::RIGHT_CENTER,
            format!("目标最少 {} 台", study.output.min),
            12.5,
            SUB,
        );
        ui.interact(
            rect(r.right() - 115., r.top(), 115., 26.),
            ui.id().with("scope"),
            Sense::hover(),
        )
        .on_hover_text(
            "在给定候选集合和装配约束内，覆盖所有必达采样点所需的最少环视相机数。主视相机另计。",
        );
        let mut row = child(ui, rect(r.left(), y + 19., r.width(), 37.), "rank");
        crate::wizard::rank_controls(&mut row, &mut cfg);
        let best = study.best(&cfg);
        let keep = study.keep_source(&cfg);
        let rows = &study.output.rows;
        let mut pick = None;
        let top = y + 56.;
        let xt = r.left() + 8.;
        let xb = r.left() + r.width() * 0.54;
        let xm = r.right() - 6.;
        for (x, align, name) in [
            (xt, Align2::LEFT_CENTER, "环视"),
            (xb, Align2::RIGHT_CENTER, "近场盲区"),
            (xm, Align2::RIGHT_CENTER, "双路以上"),
        ] {
            txt(&p, pos2(x, top + 12.), align, name, 12., DIM);
        }
        let bottom = r.bottom() - if compact { 50. } else { 69. };
        let count = 1 + rows.len();
        let available = bottom - top - 27.;
        let plot = if rows.len() > 1 && available - 32. * count as f32 >= 95. {
            (available - 32. * count as f32).clamp(95., 149.)
        } else {
            0.
        };
        let list = rect(r.left(), top + 27., r.width(), available - plot);
        let h = ((list.height() + 2.) / count as f32 - 2.).clamp(29., 41.);
        let mut v = child(ui, list, "choices");
        v.spacing_mut().item_spacing.y = 2.;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt("verified")
            .show(&mut v, |ui| {
                for k in 0..count {
                    let index = k.checked_sub(1);
                    let active = selected == index;
                    let recommended = if k == 0 { keep } else { !keep && best == index };
                    let (title, score) = if let Some(i) = index {
                        (format!("{} 台", rows[i].plan.count()), &rows[i].near)
                    } else {
                        (format!("原 {}", pr.base().count()), &study.base_near)
                    };
                    let b = pad_row(ui, h);
                    let y = b.center().y;
                    let a = hit(ui, b, ("choice", k)).on_hover_text(if k == 0 {
                        format!(
                            "原方案 · {} 台环视   {}",
                            pr.base().count(),
                            if study.base_pass {
                                "检查通过"
                            } else {
                                "有漏点或装配提示"
                            }
                        )
                    } else {
                        format!("查看{title}机位 · {} 个近场盲点", score.counts[0])
                    });
                    let p = ui.painter();
                    if active || a.hovered() {
                        p.rect_filled(b, 5, if active { BLUE_BG } else { RAISED });
                    }
                    if active {
                        p.rect_stroke(b, 5, Stroke::new(1_f32, rgb(0x467bb4)), StrokeKind::Inside);
                    }
                    let c = if active { BLUE } else { TEXT };
                    txt(p, pos2(xt, y), Align2::LEFT_CENTER, title, 13., c);
                    if recommended {
                        icon(p, pos2(xt + 40., y), Icon::Check, 13., MINT);
                    } else if k == 0 && !study.base_pass {
                        p.circle_filled(pos2(xt + 39., y), 2.6, AMBER);
                    }
                    let end = b.right() - 6.;
                    mono(
                        p,
                        pos2(xb.min(end - 72.), y),
                        Align2::RIGHT_CENTER,
                        per(score.blind()),
                        12.5,
                        c,
                    );
                    mono(
                        p,
                        pos2(end, y),
                        Align2::RIGHT_CENTER,
                        per(score.multi()),
                        12.5,
                        if active { TEXT } else { SUB },
                    );
                    if a.clicked() {
                        pick = Some(index)
                    }
                }
            });
        if let Some(i) = tradeoff(
            ui,
            rect(r.left(), list.bottom() + 3., r.width(), plot - 4.),
            study,
            &cfg,
            selected,
        ) {
            pick = Some(Some(i));
        }
        if !compact {
            divider(&p, rect(r.left(), bottom - 2., r.width(), 1.));
        }
        let label = if keep {
            "原方案已达标，建议保留".to_owned()
        } else if let Some(j) = best {
            format!(
                "推荐 {} 台  ·  {}",
                rows[j].plan.count(),
                [
                    "满足近场盲区要求",
                    "通过目标的最少台数",
                    "候选中近场盲区最小",
                    "综合覆盖与成本",
                    "优先断流后覆盖"
                ][cfg.goal]
            )
        } else {
            "未满足全部要求，仅供比较".to_owned()
        };
        let target = if keep { None } else { best };
        let tip = rect(r.left(), bottom + 3., r.width(), 24.);
        let hop = (keep || best.is_some()) && selected != target;
        let action = hit(ui, tip, "recommended").on_hover_text(if hop {
            "单击查看推荐机位"
        } else {
            "根据左侧的推荐依据进行选择，可自行切换比较"
        });
        if hop {
            if action.hovered() {
                p.rect_filled(tip, 4, HOVER);
            }
            icon(
                &p,
                tip.right_center() - vec2(10., 0.),
                Icon::Arrow,
                14.,
                MINT,
            );
            if action.clicked() {
                pick = Some(target);
            }
        }
        fit_text(
            &p,
            rect(
                r.left(),
                bottom + 5.,
                r.width() - if hop { 19. } else { 0. },
                22.,
            ),
            label,
            heavy(13.),
            if keep || best.is_some() { MINT } else { AMBER },
        );
        let message = if let Some(reason) =
            selected.and_then(|i| cfg.rejection(&rows[i].plan, &rows[i].near))
        {
            reason
        } else if let Some(i) = selected {
            if !keep && best == Some(i) && i > 0 && cfg.goal == 0 && cfg.rules.empty() {
                format!(
                    "{} 台可覆盖目标面，但近场盲区 {}",
                    rows[0].plan.count(),
                    per(rows[0].near.blind())
                )
            } else if pr.base().count() == 0 && i > 0 {
                format!(
                    "比 {} 台少 {:.2} 个百分点盲区",
                    rows[i - 1].plan.count(),
                    (rows[i - 1].near.blind() - rows[i].near.blind()) * 100.
                )
            } else if pr.base().count() == 0 {
                format!("已验证 {} 个目标点", study.output.tested)
            } else {
                format!(
                    "比原方案 {:+} 台    盲区 {:+.2} 个百分点",
                    rows[i].plan.count() as i32 - pr.base().count() as i32,
                    (rows[i].near.blind() - study.base_near.blind()) * 100.
                )
            }
        } else if pr.base().count() > 0 && !study.base_pass {
            "原方案有漏点或装配条件未通过".into()
        } else {
            "单击台数预览对应机位".into()
        };
        subtitle(&p, rect(r.left(), bottom + 28., r.width(), 22.), message);
        if cfg.goal != pr.base().scenario.goal || cfg.tolerance != pr.base().scenario.tolerance {
            if pick.is_none() {
                pick = if keep { Some(None) } else { best.map(Some) }
            }
            self.analysis.tolerance = cfg.tolerance;
            self.analysis.goal = cfg.goal;
            self.state.plan_mut().scenario = cfg;
        }
        if let Some(i) = pick
            && i != selected
        {
            self.preview_candidate(i);
        }
    }

    pub(crate) fn summary_panel(&mut self, ui: &mut Ui, r: Rect, detail: bool) {
        let mut panel = panel(ui, r, ("summary", detail));
        let compact = r.height() < 738.;
        let dense = r.height() < 640.;
        panel.spacing_mut().item_spacing.y = if dense {
            4.
        } else if compact {
            5.
        } else if r.height() < 790. {
            6.
        } else {
            8.
        };
        let mut see = None;
        let mut locate = None;
        let mut edit = false;
        let mut table = false;
        let mut compare = false;
        let mut export = None;
        let mut selected = None;
        let mut retry = false;
        let mut to_data = false;
        let mut to_model = false;
        let mut stream = None;
        let mut focus = false;
        let mut single = None;
        let mut light_selected = None;
        let mut lamp_overlay = false;
        let mut lamp_map = false;
        let mut inspect_issue = None;
        let mut review = None;
        let active = self.state.project().selection().is_some();
        let plan = self.state.plan();
        let settings = self.analysis.settings;
        let busy = self.analysis.busy();
        let cfg = &self.state.project().base().scenario;
        let report = self.analysis.report(&self.state);
        let bottom = panel.max_rect().bottom();
        let footer = rect(
            panel.max_rect().left(),
            bottom - 34.,
            panel.max_rect().width(),
            34.,
        );
        let body = Rect::from_min_max(panel.max_rect().min, footer.right_top() - vec2(0., 10.));
        let mut content = child(&mut panel, body, "summary-body");
        ScrollArea::vertical().id_salt("summary-data").auto_shrink([false,false]).show(&mut content,|ui|{
            let row=pad_row(ui,29.);
            let p=ui.painter();
            strong(p,row.left_center(),Align2::LEFT_CENTER,if detail{"结果摘要"}else{"分析结果"},16.,TEXT);
            if let Some(rep)=report{
                let near=&rep.near;
                let ok=rep.passes(settings.task);
                badge(p,pos2(row.right()-87.,row.center().y),if settings.task==Surface::Near{if ok{"近场通过"}else{"近场有盲点"}}else if ok{"目标面通过"}else{"目标面漏点"},if ok{MINT}else{AMBER});
                let bar=pad_row(ui,if compact{67.}else{78.});
                let p=ui.painter();
                let near_good=near.blind()*100.<=cfg.tolerance;
                let c=if cfg.threshold() && near_good || near.counts[0]==0{MINT}else{AMBER};
                for (i,(name,v,c)) in [("近场盲区",per(near.blind()),c),("近场双路以上",per(near.multi()),TEXT)].into_iter().enumerate(){
                    let x=bar.left()+bar.width()*i as f32*0.51;
                    txt(p,pos2(x,bar.top()+13.),Align2::LEFT_CENTER,name,12.5,SUB);
                    strong(p,pos2(x,bar.top()+40.),Align2::LEFT_CENTER,v,if compact{21.}else{24.},c);
                }
                let mut offset=bar.left();
                for (i,n) in near.counts.iter().enumerate(){
                   let w=bar.width()* *n as f32/near.samples.max(1) as f32;
                   if w>0.{p.rect_filled(rect(offset,bar.bottom()-7.,w,5.),0,crate::analysis_ui::color(i as u8,0));}
                   offset+=w;
                }
                let legend=pad_row(ui,14.);
                for (i,label) in ["盲区","单路","双路","≥ 3 路"].iter().enumerate(){
                    let pt=legend.left_center()+vec2(legend.width()*i as f32*0.25,0.);
                    ui.painter().circle_filled(pt+vec2(4.,0.),3.5,crate::analysis_ui::color(i as u8,0));
                    txt(ui.painter(),pt+vec2(13.,0.),Align2::LEFT_CENTER,label,11.5,SUB);
                }
                let b=pad_row(ui,if compact{20.}else{23.});
                let resp=hit(ui,b,"go-near").on_hover_text("红色盲区、黄色单路、绿色双路、蓝色三路以上。单击查看三维盲点。");
                fit_text(ui.painter(),rect(b.left(),b.top(),b.width()-18.,b.height()),format!("距壳 {:.0} cm 内    {} / {} 盲点",settings.outer*100.,near.counts[0],near.samples),FontId::proportional(12.5),if resp.hovered(){BLUE}else{SUB});
                icon(ui.painter(),b.right_center()-vec2(7.,0.),Icon::Arrow,14.,DIM);
                if resp.clicked(){see=Some(Surface::Near)}
                if let Some(score)=&near.risk {
                    let b=pad_row(ui,if compact{26.}else{30.});
                    let inner=score.layers[0].pct().map_or_else(||"—".to_string(),|x|format!("{x:.1}%"));
                    let text=format!("贴壳 {}   ·   断流 {:.1}%",inner,score.outage_pct(near));
                    let resp=hit(ui,b,"review-risk").on_hover_text("打开覆盖复核，查看贴壳 10 cm、作业区、单路断流、重叠矩阵及参数敏感性");
                    let p=ui.painter();
                    p.rect_filled(b,5,if resp.hovered(){HOVER}else{BLUE_BG});
                    fit_text(p,rect(b.left()+8.,b.top(),b.width()-56.,b.height()),text,heavy(12.),if score.layers[0].pct().is_some_and(|v|v>cfg.tolerance){AMBER}else{TEXT});
                    txt(p,b.right_center()-vec2(21.,0.),Align2::RIGHT_CENTER,"复核",12.,BLUE);
                    icon(p,b.right_center()-vec2(10.,0.),Icon::Arrow,13.,BLUE);
                    if resp.clicked(){review=Some(0);}
                }
                if detail{
                    ui.horizontal_wrapped(|ui|{
                        if chip(ui,"三维盲区",self.analysis.mode==Surface::Near&&!self.flow.table).clicked(){see=Some(Surface::Near)}
                        if let Some(point)=near.first && ui.button("首个盲点").clicked(){locate=Some(bevy_math::Vec3::from_array(point));}
                    });
                }
                if !compact{ui.add_space(2.);}
                for m in rep.maps.iter().take(3){
                    let must=settings.task.list().contains(&m.surface);
                    let pass=m.score.counts[0]==0;
                    let b=pad_row(ui,if compact{25.}else{30.});
                    let p=ui.painter().clone();
                    let resp=hit(ui,b,("surface",m.surface.name())).on_hover_text(format!("{}   ·   {} / {} 个采样点未覆盖",if must{"必达"}else{"附加评估"},m.score.counts[0],m.score.samples));
                    if resp.hovered(){p.rect_filled(b,5,RAISED);}
                    let c=if pass{MINT}else if must{AMBER}else{SUB};
                    p.circle_filled(b.left_center()+vec2(5.,0.),3.,c);
                    txt(&p,b.left_center()+vec2(18.,0.),Align2::LEFT_CENTER,m.surface.name(),13.,TEXT);
                    if !must{txt(&p,b.left_center()+vec2(83.,0.),Align2::LEFT_CENTER,"参考",11.5,DIM);}
                    mono(&p,b.right_center()-vec2(23.,0.),Align2::RIGHT_CENTER,coverage_label(&m.score),13.,c);
                    icon(&p,b.right_center()-vec2(7.,0.),Icon::Arrow,14.,DIM);
                    if resp.clicked(){see=Some(m.surface)}
                }
                if !rep.issues.is_empty(){
                    let b=pad_row(ui,30.);
                    let hover=hit(ui,b,"warnings").on_hover_text(rep.issues.join("\n"));
                    let p=ui.painter();
                    p.rect_filled(b,5,rgb(0x392e23));
                    txt(p,b.left_center()+vec2(10.,0.),Align2::LEFT_CENTER,format!("{} 项装配提示",rep.issues.len()),13.,AMBER);
                    icon(p,b.right_center()-vec2(15.,0.),if self.flow.highlight_issue {Icon::Chevron}else{Icon::Arrow},15.,AMBER);
                    if hover.clicked(){self.flow.highlight_issue= !self.flow.highlight_issue;}
                    if self.flow.highlight_issue||detail {
                        for (k,t) in rep.issues.iter().enumerate() {
                            tag(ui,t,AMBER);
                            ui.horizontal_wrapped(|ui|{
                                for id in t.split_whitespace(){
                                    let key=plan.units.iter().position(|u|u.id==id).map(EditType::Unit)
                                        .or_else(||plan.lamps.iter().position(|l|l.id==id).map(EditType::Light));
                                    if let Some(key)=key {
                                        let (b,_)=ui.allocate_exact_size(vec2(92.,27.),Sense::hover());
                                        if command(ui,b,("issue-device",k,id),Some(Icon::Target),id,Tone::Secondary)
                                            .on_hover_text("在机器人上定位此设备").clicked(){
                                            inspect_issue=Some(key);
                                        }
                                    }
                                }
                            });
                        }
                        sub(ui,"按设备包络和壳面接触点筛查，需核对实际装配尺寸。");
                    }
                }
                let row=pad_row(ui,32.);
                let w=(row.width()-8.)/2.;
                if command(ui,rect(row.left(),row.top(),w,32.),"details",Some(if detail{Icon::Layout}else{Icon::Chart}),if detail{"返回布局"}else{"展开详情"},Tone::Secondary).clicked(){
                    if detail{to_model=true;}else{to_data=true;}
                }
                if command(ui,rect(row.left()+w+8.,row.top(),w,32.),"compare",Some(Icon::Split),"对比方案",Tone::Secondary).clicked(){compare=true;}
            }else{
                ui.add_space(12.);
                if busy || self.analysis.progress.is_empty(){
                    ui.horizontal_wrapped(|ui|{
                        ui.spinner();
                        sub(ui,if busy{&self.analysis.progress}else{"等待评估当前机位"});
                    });
                    if busy && ui.button("取消计算").clicked(){retry=true;}
                }else{
                    tag(ui,&self.analysis.progress,AMBER);
                    retry=ui.button("重新评估").clicked();
                }
            }
            line(ui);
            if detail {
                ui.collapsing("计算条件与采样",|ui|{
                field(ui,"覆盖任务",task_name(settings.task),TEXT);
                field(ui,"搜索范围",if cfg.mounts.fresh || self.state.project().base().count()==0{"按机身重新找位"}else{"参考原有机位"},TEXT);
                field(ui,"柱球半径",format!("{:.2} m",settings.radius),TEXT);
                field(ui,"柱面高度",format!("{:.2} m",settings.band),TEXT);
                field(ui,"中心离底",format!("{:.2} m",settings.altitude),TEXT);
                field(ui,"近场步长",format!("{:.0} mm",settings.pitch*1000.),TEXT);
                field(ui,"遮挡物",if settings.full{"机体、相机及灯具"}else{"机壳与环视相机"},TEXT);
                if let Some(s)=self.state.project().study(){
                    field(ui,"候选位姿",s.output.candidates,TEXT);
                    field(ui,"目标采样",s.output.tested,TEXT);
                    if !s.output.message.is_empty(){tag(ui,&s.output.message,AMBER);}
                }
                field(ui,"可用安装面",format!("{} / 6",cfg.mounts.active()),TEXT);
                field(ui,"设备净距",format!("{:.1} mm",cfg.mounts.clearance_mm),TEXT);
                });
                ui.collapsing("如何理解覆盖结果",|ui|{
                    sub(ui,"必达目标逐点复核。近场另按机壳外的水体体素统计。目标通过仅对选定网格成立，机体周围仍可能有盲点。光束只检查角度和遮挡。");
                    sub(ui,"最少台数仅对当前候选集合与采样点成立。继续换位和增补，直至达到台数上限、未找到改善或近场盲点清零。");
                });
                if report.is_some()&&!busy{retry|=ui.button("重新评估").clicked();}
            }else{
                let row=pad_row(ui,30.);
                let light_index=match self.editor {
                    EditType::Light(i) if i<plan.lamps.len()=>Some(i),
                    _ if plan.units.is_empty()&&!plan.lamps.is_empty()=>Some(0),
                    _=>None,
                };
                if !plan.lamps.is_empty() && !plan.units.is_empty(){
                    let tabs=rect(row.left(),row.top(),(row.width()-108.).min(155.),30.);
                    if let Some(k)=segment(ui,tabs,"review-kind",&["相机","补光灯"],usize::from(light_index.is_some())){
                        if k==1 && light_index.is_none(){light_selected=Some(0);}
                        if k==0 && light_index.is_some(){selected=Some(plan.units.iter().position(|u|u.enabled&&!u.main).unwrap_or(0));}
                    }
                }else{
                    strong(ui.painter(),row.left_center(),Align2::LEFT_CENTER,if light_index.is_some(){"灯位信息"}else{"机位信息"},15.,TEXT);
                }
                if let Some(idx)=light_index{
                    let lamp=&plan.lamps[idx];
                    let n=plan.lamps.len();
                    txt(ui.painter(),row.right_center()-vec2(34.,0.),Align2::RIGHT_CENTER,format!("{} / {}",idx+1,n),12.,SUB);
                    if command(ui,rect(row.right()-105.,row.top(),27.,27.),"prev-light",Some(Icon::Back),"",Tone::Quiet).clicked(){light_selected=Some((idx+n-1)%n);}
                    if command(ui,rect(row.right()-27.,row.top(),27.,27.),"next-light",Some(Icon::Arrow),"",Tone::Quiet).clicked(){light_selected=Some((idx+1)%n);}
                    let title=pad_row(ui,if dense{25.}else{32.});
                    let a=hit(ui,title,"look-light").on_hover_text(format!("{}\n定位到出光面",lamp.light.name));
                    let p=ui.painter();
                    if a.hovered(){p.rect_filled(title,5,HOVER);}
                    icon(p,title.left_center()+vec2(10.,0.),Icon::Light,17.,AMBER);
                    fit_text(p,rect(title.left()+26.,title.top(),title.width()-107.,title.height()),format!("{}   {}",lamp.id,lamp.label),heavy(14.),AMBER);
                    txt(p,title.right_center()-vec2(2.,0.),Align2::RIGHT_CENTER,format!("{:.0}°   {:.0}%",lamp.light.beam,lamp.power*100.),12.5,SUB);
                    if a.clicked(){focus=true;}
                    if !dense{let row=pad_row(ui,20.);subtitle(ui.painter(),row,&lamp.light.name);}
                    show_pose(ui,&lamp.pose,true,compact,dense);
                    if let Some(rep)=report{
                        let stat=&rep.near_lamps[idx];
                        let row=pad_row(ui,31.);
                        let a=hit(ui,row,"light-solo").on_hover_text("几何光束覆盖与遮挡，不估算照度。单击在机身上查看仅此灯可达的区域。");
                        let p=ui.painter();
                        p.rect_filled(row,5,if a.hovered(){HOVER}else{BAR});
                        fit_text(p,rect(row.left()+9.,row.top(),row.width()-33.,31.),format!("光束可达 {} 点    独占 {} 点",stat.reached,stat.exclusive),FontId::proportional(12.5),AMBER);
                        icon(p,row.right_center()-vec2(12.,0.),Icon::Arrow,14.,AMBER);
                        lamp_overlay|=a.clicked();
                        let k=related_camera(rep,plan,idx);
                        if !compact{
                            let row=pad_row(ui,32.);
                            let half=(row.width()-8.)*0.5;
                            lamp_map=command(ui,rect(row.left(),row.top(),half,32.),"lamp-map",Some(Icon::Chart),"灯光覆盖",Tone::Secondary).clicked();
                            if let Some(k)=k{
                                if command(ui,rect(row.right()-half,row.top(),half,32.),"light-preview",Some(Icon::Drive),&format!("关联 {}",plan.units[k].id),Tone::Secondary)
                                    .on_hover_text("查看与此灯近场光束重合采样点最多的环视镜头").clicked(){stream=Some(k);}
                            }else{
                                fit_text(ui.painter(),rect(row.right()-half,row.top(),half,32.),"无关联环视画面",FontId::proportional(12.5),DIM);
                            }
                        }
                        if !dense{sub(ui,format!("环视可见且光达 {} 点，未估算照度。",stat.also_visible));}
                    }
                }else if !plan.units.is_empty(){
                    let idx=match self.editor{EditType::Unit(i) if i<plan.units.len()=>i,_=>0};
                    let u=&plan.units[idx];
                    let n=plan.units.len();
                    txt(ui.painter(),row.right_center()-vec2(34.,0.),Align2::RIGHT_CENTER,format!("{} / {}",idx+1,n),12.,SUB);
                    if command(ui,rect(row.right()-105.,row.top(),27.,27.),"prev-cam",Some(Icon::Back),"",Tone::Quiet).clicked(){selected=Some((idx+n-1)%n);}
                    if command(ui,rect(row.right()-27.,row.top(),27.,27.),"next-cam",Some(Icon::Arrow),"",Tone::Quiet).clicked(){selected=Some((idx+1)%n);}
                    let b=pad_row(ui,if dense{25.}else{32.});
                    let resp=hit(ui,b,"view-cam").on_hover_text(format!("{}\n在仿真视图中查看原始画面",u.camera.name));
                    let p=ui.painter();
                    if resp.hovered(){p.rect_filled(b,5,HOVER);}
                    icon(p,b.left_center()+vec2(10.,0.),Icon::Camera,17.,BLUE);
                    fit_text(p,rect(b.left()+26.,b.top(),b.width()-52.,b.height()),format!("{}   {}",u.id,u.label),heavy(14.),BLUE);
                    icon(p,b.right_center()-vec2(11.,0.),Icon::Expand,15.,SUB);
                    if resp.clicked(){stream=Some(idx);}
                    if !dense {let row=pad_row(ui,20.);
                    subtitle(ui.painter(),row,&u.camera.name);}
                    show_pose(ui,&u.pose,false,compact,dense);
                    if let Some(report)=report && let Some(k)=report.rig.eye_index(&u.id){
                        let row=pad_row(ui,31.);
                        let resp=hit(ui,row,"isolate").on_hover_text("单击查看此机位的覆盖图。独占点只有这台环视相机可见。");
                        let p=ui.painter();
                        let stats=&report.near_eyes[k];
                        p.rect_filled(row,5,if resp.hovered(){HOVER}else{BAR});
                        fit_text(p,rect(row.left()+9.,row.top(),row.width()-31.,31.),format!("近场可见 {} 点    独占 {} 点",stats.visible,stats.exclusive),FontId::proportional(12.5),BLUE);
                        icon(p,row.right_center()-vec2(12.,0.),Icon::Arrow,14.,BLUE);
                        if resp.clicked(){single=Some(k);}
                    }else if u.main {sub(ui,"主视通道单独观测，未计入环视。");}
                    if !compact{
                        let b=pad_row(ui,32.);
                        let half=(b.width()-8.)*0.5;
                        if command(ui,rect(b.left(),b.top(),half,32.),"focus-cam",Some(Icon::Target),"定位机位",Tone::Secondary).clicked(){
                            selected=Some(idx);focus=true;
                        }
                        if command(ui,rect(b.right()-half,b.top(),half,32.),"view-stream",Some(Icon::Drive),"查看仿真",Tone::Secondary).clicked(){
                            stream=Some(idx);
                        }
                    }
                }else{sub(ui,"环视相机尚未安装。");}
            }
        });
        if detail {
            let w = if report.is_some() {
                (footer.width() - 8.) * 0.5
            } else {
                footer.width()
            };
            if command(
                &mut panel,
                rect(footer.left(), footer.top(), w, 34.),
                "places",
                Some(if self.flow.table {
                    Icon::Chart
                } else {
                    Icon::Table
                }),
                if self.flow.table {
                    "返回覆盖图"
                } else {
                    "安装清单"
                },
                Tone::Secondary,
            )
            .clicked()
            {
                table = true;
            }
            if report.is_some() {
                let more = command(
                    &mut panel,
                    rect(footer.right() - w, footer.top(), w, 34.),
                    "data",
                    Some(Icon::Export),
                    "导出结果",
                    Tone::Secondary,
                );
                Popup::menu(&more).show(|ui| {
                    ui.set_min_width(214.);
                    for (i, title) in [
                        "当前方案报告　Word",
                        "整个工程报告　Word",
                        "图文评估报告　HTML",
                        "安装坐标清单　CSV",
                        "完整分析数据　JSON",
                        "工程与方案　UWV",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let row = ui.button(title);
                        crate::shots::track(("export-choice", i), row.interact_rect);
                        if row.clicked() {
                            export = Some(i);
                            ui.close();
                        }
                    }
                });
            }
        } else {
            let w = (footer.width() - 8.) * 0.5;
            edit = command(
                &mut panel,
                rect(footer.left(), footer.top(), w, 34.),
                "move",
                if active { None } else { Some(Icon::Pencil) },
                if active {
                    "采用后编辑"
                } else if matches!(self.editor, EditType::Light(_)) {
                    "调整灯位"
                } else {
                    "调整机位"
                },
                Tone::Secondary,
            )
            .clicked();
            table = command(
                &mut panel,
                rect(footer.right() - w, footer.top(), w, 34.),
                "coordinates",
                Some(Icon::List),
                "安装清单",
                Tone::Secondary,
            )
            .clicked();
        }
        if let Some(tab) = review {
            self.flow.review = Some(crate::risk_ui::Review::open(tab));
        }
        if let Some(key) = inspect_issue {
            self.review_view(Page::Layout);
            self.editor = key;
            self.change_layer(Layer::Model);
            self.focus_device();
            self.fovs = 1;
            self.markers = true;
            self.snap = None;
        }
        if let Some(k) = selected {
            self.show_unit(k)
        }
        if let Some(k) = light_selected {
            self.editor = EditType::Light(k);
            self.dirty = true;
        }
        if lamp_overlay {
            self.change_layer(if self.flow.layer == Layer::Solo {
                Layer::Model
            } else {
                Layer::Solo
            });
        }
        if lamp_map {
            self.analysis.filter = 1;
            self.see_map(Surface::Horizontal);
        }
        if focus {
            self.focus_device();
        }
        if let Some(k) = stream {
            self.expand_stream(Some(k));
        }
        if edit {
            if active {
                self.accept_preview(true);
            } else {
                self.flow.editing = true;
            }
        }
        if let Some(s) = see {
            self.analysis.single = None;
            self.see_map(s);
        }
        if let Some(k) = single {
            self.analysis.filter = 0;
            self.analysis.single = Some(k);
            let surface = match settings.task {
                Surface::All => Surface::Sphere,
                Surface::Near => Surface::Horizontal,
                s => s,
            };
            self.see_map(surface);
        }
        if let Some(q) = locate {
            self.flow.table = false;
            self.analysis
                .recut(Surface::Horizontal, q.z * 1000., Some(q));
        }
        if to_data {
            self.analysis.single = None;
            self.flow.table = false;
            self.review_view(Page::Analyze);
        }
        if to_model {
            self.review_view(Page::Layout);
        }
        if compare {
            self.analysis.show_compare = Some(None);
        }
        match export {
            Some(0) => self.word_report(false),
            Some(1) => self.word_report(true),
            Some(2) => self.export_sheets(),
            Some(3) => self.export_installation(),
            Some(4) => self.export_assessment(),
            Some(5) => self.export_dialog(),
            _ => {}
        }
        if table {
            self.flow.table = !detail || !self.flow.table;
            self.review_view(Page::Analyze);
        }
        if retry {
            if busy {
                self.analysis.cancel()
            } else {
                self.flow.request_review = true;
            }
        }
    }

    pub(crate) fn installation_table(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        plate(&p, r, PANEL);
        let x = r.left() + 18.;
        let y = r.top() + 27.;
        strong(&p, pos2(x, y), Align2::LEFT_CENTER, "安装清单", 17., TEXT);
        let mut datum = ui.data(|d| d.get_temp::<bool>(Id::new("optical-csv")).unwrap_or(false));
        if let Some(i) = segment(
            ui,
            rect(x + 101., y - 17., 187., 34.),
            "mounts",
            &["后端面", "光心"],
            usize::from(datum),
        ) {
            datum = i == 1;
            ui.data_mut(|d| d.insert_temp(Id::new("optical-csv"), datum));
        }
        if command(
            ui,
            rect(r.right() - 151., y - 17., 131., 34.),
            "csv",
            Some(Icon::Export),
            "导出 CSV",
            Tone::Secondary,
        )
        .clicked()
        {
            self.export_installation();
        }
        txt(
            &p,
            pos2(x, y + 39.),
            Align2::LEFT_CENTER,
            "单位 mm 和 °     ·     X 向前，Y 向左，Z 向上     ·     单击设备回到三维位置",
            13.,
            SUB,
        );
        let bar = rect(r.left() + 1., r.top() + 92., r.width() - 2., 35.);
        p.rect_filled(bar, 0, BAR);
        let positions = [0., 0.116, 0.36, 0.47, 0.58, 0.69, 0.80, 0.91];
        let xx = |j: usize| x + positions[j] * (bar.width() - 28.);
        for (j, t) in ["编号", "位置", "X", "Y", "Z", "左偏航", "下俯", "滚转"]
            .iter()
            .enumerate()
        {
            txt(
                &p,
                pos2(xx(j), bar.center().y),
                Align2::LEFT_CENTER,
                t,
                13.,
                DIM,
            );
        }
        let mut rows = child(
            ui,
            Rect::from_min_max(bar.left_bottom(), r.max - vec2(2., 42.)),
            "installation-list",
        );
        rows.spacing_mut().item_spacing.y = 0.;
        let mut set = None;
        let plan = self.state.plan();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut rows, |ui| {
                for (k, (id, label, xyz, angles, edit)) in plan
                    .units
                    .iter()
                    .enumerate()
                    .map(|(k, u)| {
                        (
                            &u.id,
                            &u.label,
                            if datum {
                                (u.optic(1.).pos * 1000.).to_array()
                            } else {
                                u.pose.xyz
                            },
                            u.pose.angles,
                            EditType::Unit(k),
                        )
                    })
                    .chain(plan.lamps.iter().enumerate().map(|(k, l)| {
                        (
                            &l.id,
                            &l.label,
                            l.pose.xyz,
                            l.pose.angles,
                            EditType::Light(k),
                        )
                    }))
                    .enumerate()
                {
                    let row = pad_row(ui, 38.);
                    let a = hit(ui, row, ("install", k));
                    let p = ui.painter();
                    if self.editor == edit || a.hovered() {
                        p.rect_filled(row, 0, if self.editor == edit { BLUE_BG } else { HOVER });
                    }
                    let y = row.center().y;
                    mono(
                        p,
                        pos2(x, y),
                        Align2::LEFT_CENTER,
                        id,
                        13.,
                        if matches!(edit, EditType::Light(_)) {
                            AMBER
                        } else {
                            BLUE
                        },
                    );
                    fit_text(
                        p,
                        rect(xx(1), row.top(), xx(2) - xx(1) - 5., row.height()),
                        label,
                        FontId::proportional(13.),
                        TEXT,
                    );
                    for (j, v) in xyz.into_iter().chain(angles).enumerate() {
                        mono(
                            p,
                            pos2(xx(j + 2), y),
                            Align2::LEFT_CENTER,
                            format!("{v:.1}"),
                            13.,
                            SUB,
                        );
                    }
                    divider(p, rect(x, row.bottom(), row.width() - 36., 1.));
                    if a.clicked() {
                        set = Some(edit);
                    }
                }
            });
        if let Some(key) = set {
            self.review_view(Page::Layout);
            self.editor = key;
            self.dirty = true;
        }
        txt(
            &p,
            pos2(x, r.bottom() - 21.),
            Align2::LEFT_CENTER,
            "灯具坐标取出光面中心。未指定光心时按前窗估算。",
            13.,
            DIM,
        );
    }
}
