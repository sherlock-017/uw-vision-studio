//! Side-by-side/wipe validation at a single vehicle pose. Both passes sample
//! the same world, time, water, projection, orbit and resolution; only the
//! installed equipment changes. No readback or 2nd live simulation is needed.
use crate::{analysis_ui::per, app::*, model::*, sim::*, theme::*};
use egui::*;

pub(crate) struct Pair {
    pub plan: Plan,
    pub label: String,
    pub(crate) wipe: bool,
    fraction: f32,
}

fn equal(a: &Plan, b: &Plan) -> bool {
    a.units == b.units && a.lamps == b.lamps
}
fn options<'a>(
    pr: &'a Project,
    original: Option<&'a crate::workflow::EditStart>,
) -> Vec<(String, &'a Plan)> {
    let mut out = vec![];
    if let Some(s) = pr.study() {
        for (i, r) in s.output.rows.iter().enumerate() {
            if pr.selection() != Some(i) {
                out.push((format!("候选  ·  {} 台环视", r.plan.count()), &r.plan));
            }
        }
        // Prefer the closest lower camera count. It shows the marginal
        // contribution without silently changing the operator's selection.
        let n = pr.plan().count();
        out.sort_by_key(|(_, p)| (p.count() > n, n.abs_diff(p.count())));
    }
    if pr.selection().is_some() {
        out.push((
            format!("原方案  ·  {} 台环视", pr.base().count()),
            pr.base(),
        ));
    }
    for (i, p) in pr.plans.iter().enumerate() {
        if i != pr.current {
            out.push((format!("{}   ·   {} 台", short(&p.name, 14), p.count()), p));
        }
    }
    if let Some(edit) = original {
        out.insert(
            0,
            (
                format!("调整前   ·   {} 台环视", edit.plan.count()),
                &edit.plan,
            ),
        );
    }
    out.retain(|(_, p)| !equal(p, pr.plan()) && p.count() > 0);
    out
}
fn near(pr: &Project, p: &Plan) -> Option<f64> {
    let s = pr.study()?;
    if equal(p, pr.base()) {
        return Some(s.base_near.blind());
    }
    s.output
        .rows
        .iter()
        .find(|r| equal(&r.plan, p))
        .map(|r| r.near.blind())
}
impl Studio {
    pub(crate) fn pair_start(&mut self) {
        if self.media.record.is_some() || self.media.external() {
            self.warn("请先结束录制或外部输入");
            return;
        }
        self.media.close_wall();
        let pr = self.state.project();
        let source = if self.view.signal_loss != 0 {
            Some(("断流前  ·  完整输入".to_string(), pr.plan()))
        } else {
            options(pr, self.flow.edit_start.as_ref())
                .into_iter()
                .next()
        };
        let Some((label, plan)) = source else {
            self.note("需要另一个环视布局。可先做智能分析或在此工程中新建方案。");
            return;
        };
        self.start_pair_with(label, plan.clone());
    }
    pub(crate) fn start_pair_with(&mut self, label: String, plan: Plan) {
        self.flow.frame_pair = Some(Pair {
            label,
            plan,
            wipe: false,
            fraction: 0.5,
        });
        self.sim.control().playing = false;
        self.focus = None;
        self.track_popup = false;
        self.params = false;
        self.source_pin = None;
        self.wall = false;
        self.dirty = true;
    }

    pub(crate) fn pair_view(&mut self, ui: &mut Ui, r: Rect) {
        let Some(pair) = self.flow.frame_pair.as_mut() else {
            return;
        };
        let pr = self.state.project();
        let current = pr.plan();
        let loss = self.view.signal_loss;
        let report = self.analysis.report(&self.state);
        let current_rate = report.map(|r| r.near.blind());
        let actual = report.map(|r| {
            (r.near.counts[0] + r.lost_near(current, loss)) as f64 / r.near.samples as f64
        });
        let rate_of = |p: &Plan| {
            if equal(p, current) && current_rate.is_some() {
                return current_rate;
            }
            if let Some(origin) = &self.flow.edit_start
                && equal(p, &origin.plan)
            {
                return origin.near;
            }
            near(pr, p)
        };
        let p = ui.painter().clone();
        let x = r.left();
        let t = r.top();
        let back = command(
            ui,
            rect(x, t, 115., 34.),
            "leave-pair",
            Some(Icon::Back),
            "返回仿真",
            Tone::Secondary,
        )
        .on_hover_text("退出同帧对比   Esc")
        .clicked();
        separator(&p, x + 132., t + 17., 21.);
        strong(
            &p,
            pos2(x + 151., t + 17.),
            Align2::LEFT_CENTER,
            "同帧对比",
            16.,
            TEXT,
        );
        mono(
            &p,
            pos2(x + 241., t + 17.),
            Align2::LEFT_CENTER,
            format!("t = {:.2} s", self.sim.clock().t),
            13.,
            SUB,
        );
        let projection = rect(r.right() - 319., t, 319., 34.);
        let compare_mode = rect(projection.left() - 193., t, 172., 34.);
        if let Some(idx) = segment(
            ui,
            compare_mode,
            "difference-mode",
            &["并排", "滑动对比"],
            usize::from(pair.wipe),
        ) {
            pair.wipe = idx == 1;
        }
        let kinds = [
            Stitch::Depth,
            Stitch::Bowl,
            Stitch::Flat,
            Stitch::Ring,
            Stitch::Sphere,
        ];
        if let Some(idx) = segment(
            ui,
            projection,
            "comparison-projection",
            &["深度", "碗面", "鸟瞰", "环带", "球面"],
            kinds
                .iter()
                .position(|&x| x == self.view.stitch)
                .unwrap_or(0),
        ) {
            self.view.stitch = kinds[idx];
            self.view.fusion = if idx == 2 {
                Orbit::new(-90., 89.9, 5.4)
            } else {
                View::default().fusion
            };
            self.dirty = true;
        }
        let viewport = rect(x, t + 47., r.width(), r.height() - 112.);
        let width = (viewport.width() - 12.) * 0.5;
        let mut frames = [Rect::NOTHING; 2];
        for (i, plan) in [&pair.plan, current].into_iter().enumerate() {
            let shell = rect(
                x + (width + 12.) * i as f32,
                viewport.top(),
                width,
                viewport.height(),
            );
            if !pair.wipe {
                plate(&p, shell, BAR);
            } else if i == 0 {
                plate(&p, viewport, BAR);
            }
            let head = rect(shell.left() + 15., shell.top() + 10., width - 30., 34.);
            let c = if i == 0 { AMBER } else { BLUE };
            badge(
                &p,
                head.left_center(),
                if i == 0 { "对照" } else { "当前" },
                c,
            );
            if i == 1 {
                let n = current.count();
                let label = if loss != 0 {
                    let ids = current
                        .units
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| !self.view.receiving(*i))
                        .map(|(_, c)| c.id.as_str())
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("模拟断流   ·   {ids}")
                } else if pr.selection().is_some() {
                    format!("候选   ·   {n} 台环视")
                } else {
                    format!("{}   ·   {n} 台环视", pr.base().name)
                };
                fit_text(
                    &p,
                    rect(head.left() + 57., head.top(), head.width() - 212., 34.),
                    label,
                    heavy(14.),
                    TEXT,
                );
            }
            if let Some(rate) = if i == 1 { actual } else { rate_of(plan) } {
                txt(
                    &p,
                    head.right_center(),
                    Align2::RIGHT_CENTER,
                    format!("近场盲区   {}", per(rate)),
                    13.,
                    c,
                );
            }
            frames[i] = rect(
                shell.left() + 5.,
                shell.top() + 53.,
                width - 10.,
                shell.height() - 59.,
            );
        }
        let width = (width - 236.).clamp(193., 360.);
        if loss != 0 {
            strong(
                &p,
                pos2(x + 72., viewport.top() + 27.),
                Align2::LEFT_CENTER,
                &pair.label,
                14.,
                TEXT,
            );
        } else {
            let mut select = child(
                ui,
                rect(x + 70., viewport.top() + 12., width, 40.),
                "pair-ref",
            );
            ComboBox::from_id_salt("ref-choice")
                .width(width)
                .truncate()
                .selected_text(&pair.label)
                .show_ui(&mut select, |ui| {
                    let label = if pr.selection().is_some() {
                        "环视候选与已存方案"
                    } else {
                        "同一机体的其他布局"
                    };
                    sub(ui, label);
                    for (name, plan) in options(pr, self.flow.edit_start.as_ref()) {
                        if ui
                            .selectable_label(equal(&pair.plan, plan), &name)
                            .clicked()
                        {
                            pair.plan = plan.clone();
                            pair.label = name;
                            self.dirty = true;
                        }
                    }
                });
        }
        let is_map = matches!(self.view.stitch, Stitch::Sphere | Stitch::Ring);
        let aspect = match self.view.stitch {
            Stitch::Ring => 3.6,
            Stitch::Sphere => 2.,
            _ => self.gpu.views.aspect(),
        };
        if pair.wipe {
            let b = Rect::from_min_max(frames[0].min, frames[1].max);
            let fit = image_rect(b, aspect);
            crate::shots::track("wipe-area", fit);
            let drag = ui
                .interact(fit, ui.id().with("wipe-drag"), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            if (drag.clicked() || drag.dragged())
                && let Some(pt) = drag.interact_pointer_pos()
            {
                pair.fraction = ((pt.x - fit.left()) / fit.width()).clamp(0.015, 0.985);
            }
            let split = fit.left() + fit.width() * pair.fraction;
            let (a, b) = fit.split_left_right_at_x(split);
            pic(&p.with_clip_rect(a), fit, self.gpu.views.ids[1]);
            pic(&p.with_clip_rect(b), fit, self.gpu.views.ids[2]);
            p.vline(split, fit.y_range(), Stroke::new(2_f32, Color32::WHITE));
            let centre = pos2(split, fit.center().y);
            p.circle_filled(centre, 16., ACCENT);
            icon(&p, centre - vec2(5., 0.), Icon::Back, 13., TEXT);
            icon(&p, centre + vec2(5., 0.), Icon::ArrowRight, 13., TEXT);
        } else {
            for (i, b) in frames.into_iter().enumerate() {
                pic(&p, image_rect(b, aspect), self.gpu.views.ids[i + 1]);
                if !is_map {
                    let (_, moved) = crate::monitor::orbit(
                        ui,
                        b,
                        &mut self.view.fusion,
                        if i == 0 { "ref-orbit" } else { "live-orbit" },
                    );
                    self.view.fusion.el = self.view.fusion.el.max(0.12);
                    self.dirty |= moved;
                }
            }
        }
        let foot = rect(r.left(), r.bottom() - 53., r.width(), 53.);
        plate(&p, foot, BAR);
        let same = loss == 0 && equal(&pair.plan, current);
        let hint = if same {
            "两侧为相同布局，可在左上角选择另一组机位"
        } else if pair.wipe {
            "拖动分界线，左侧为对照，右侧为当前布局"
        } else if is_map {
            "两侧使用同一时刻的水下场景与展开方式"
        } else {
            "在任一侧拖动或缩放，两侧视角同步"
        };
        txt(
            &p,
            foot.left_center() + vec2(16., 0.),
            Align2::LEFT_CENTER,
            hint,
            13.,
            if same { AMBER } else { SUB },
        );
        if !same && let (Some(a), Some(b)) = (rate_of(&pair.plan), actual) {
            let t = if loss != 0 {
                format!(
                    "断开 {} 路    盲区  {:+.2} 个百分点",
                    loss.count_ones(),
                    (b - a) * 100.
                )
            } else {
                format!(
                    "当前比对照  {:+} 台    盲区  {:+.2} 个百分点",
                    current.count() as i32 - pair.plan.count() as i32,
                    (b - a) * 100.
                )
            };
            txt(
                &p,
                foot.right_center() - vec2(190., 0.),
                Align2::RIGHT_CENTER,
                t,
                13.,
                if b < a { MINT } else { SUB },
            );
        }
        let b = rect(foot.right() - 169., foot.top() + 10., 155., 33.);
        let model = command(
            ui,
            b,
            "pair-layout",
            Some(Icon::Layout),
            "查看当前机位",
            Tone::Secondary,
        )
        .clicked();
        if back || model {
            self.flow.frame_pair = None;
            self.dirty = true;
            if model {
                self.review_view(Page::Layout);
            }
        }
    }
}
