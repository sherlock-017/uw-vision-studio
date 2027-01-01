use crate::{app::*, gpu::*, sim::*, theme::*};
use egui::*;
fn feed_color(slot: usize) -> Color32 {
    let value =
        |phase: f32| ((0.55 + 0.42 * (phase + slot as f32 * 2.4).cos()) * 255.).round() as u8;
    Color32::from_rgb(value(0.), value(2.1), value(4.2))
}
pub(crate) fn mark_pixel(p: &Painter, fit: Rect, uv: [f32; 2]) {
    let p = p.with_clip_rect(fit);
    let center = fit.min + fit.size() * vec2(uv[0], uv[1]);
    for (color, width) in [(Color32::BLACK, 3.6_f32), (Color32::WHITE, 1.55_f32)] {
        p.circle_stroke(center, 8.5, Stroke::new(width, color));
        for delta in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
            p.line_segment(
                [center + delta * 5., center + delta * 14.],
                Stroke::new(width, color),
            );
        }
    }
    p.circle_filled(center, 1.5, MINT);
}
fn clock_text(t: f32) -> String {
    let n = t as u32;
    format!(
        "{:02}:{:02}.{:02}",
        n / 60,
        n % 60,
        (t.fract() * 100.) as u32
    )
}
pub fn orbit(ui: &mut Ui, r: Rect, orb: &mut Orbit, id: &str) -> (Response, bool) {
    crate::shots::track(id, r);
    let res = ui
        .interact(r, ui.make_persistent_id(id), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::Grab);
    let mut moved = false;
    if res.dragged() {
        let d = res.drag_delta();
        orb.az -= d.x * 0.008;
        orb.el = (orb.el + d.y * 0.008).clamp(-1.569, 1.569);
        moved = true;
    }
    if res.hovered() {
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        if wheel.abs() > 0.01 {
            orb.distance = (orb.distance * (-wheel * 0.003).exp()).clamp(0.13, 120.);
            moved = true
        }
    }
    (res, moved)
}
impl Studio {
    fn toggle_signal(&mut self, slot: usize) {
        if !self.state.plan().units[slot].enabled {
            self.note("此相机已在安装布局中停用");
            return;
        }
        self.view.signal_loss ^= 1u32 << slot;
        self.source_pin = None;
        self.dirty = true;
    }
    fn outage_banner(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(r, 6, rgb(0x30291f));
        let plan = self.state.plan();
        let missing: Vec<_> = plan
            .units
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.view.receiving(*i))
            .map(|(_, c)| c.id.as_str())
            .collect();
        badge(&p, r.left_center() + vec2(12., 0.), "模拟断流", AMBER);
        let ids = missing.join("  ");
        let lost = rect(
            r.left() + 98.,
            r.top(),
            (r.width() * 0.17).min(280.),
            r.height(),
        );
        fit_text(&p, lost, &ids, heavy(13.), TEXT);
        ui.interact(lost, ui.id().with("dropped-feeds"), Sense::hover())
            .on_hover_text(ids);
        let summary = if let Some(report) = self.analysis.report(&self.state) {
            let n = report.lost_near(plan, self.view.signal_loss);
            let after = (report.near.counts[0] + n) as f64 / report.near.samples as f64;
            format!(
                "近场盲区   {}   →   {}        新增 {} 个盲点",
                crate::analysis_ui::per(report.near.blind()),
                crate::analysis_ui::per(after),
                n
            )
        } else if self.analysis.busy() || self.analysis.progress.is_empty() {
            "正在复核近场可见性".into()
        } else {
            "近场统计待复核".into()
        };
        let end = r.right() - 262.;
        let metric = rect(
            lost.right() + 3.,
            r.top(),
            end - lost.right() - 8.,
            r.height(),
        );
        fit_text(&p, metric, &summary, FontId::proportional(13.5), AMBER);
        ui.interact(metric,ui.id().with("impact"),Sense::hover()).on_hover_text(format!("{summary}\n按当前布局的近场采样统计，机壳和相机仍参与遮挡。仅影响此处仿真，离开或切换方案会自动恢复。"));
        if r.width() > 1260. {
            txt(
                &p,
                pos2(end - 24., r.center().y),
                Align2::RIGHT_CENTER,
                "仅影响本次仿真",
                12.5,
                SUB,
            );
        }
        let compare = command(
            ui,
            rect(end, r.top() + 5., 123., r.height() - 10.),
            "loss-compare",
            Some(Icon::Split),
            "对比断流前",
            Tone::Quiet,
        )
        .clicked();
        if command(
            ui,
            rect(r.right() - 134., r.top() + 5., 124., r.height() - 10.),
            "restore-feeds",
            Some(Icon::Reset),
            "恢复全部",
            Tone::Secondary,
        )
        .clicked()
        {
            self.view.signal_loss = 0;
            self.dirty = true;
        }
        if compare {
            self.pair_start();
        }
    }
    pub(crate) fn quality_menu(&mut self, ui: &mut Ui, compact: bool) {
        let (tier, w, h, _) = QUALITY[self.quality];
        let title = if compact {
            format!("{tier}画质")
        } else {
            format!("{tier}    {w} × {h}")
        };
        let menu = ComboBox::from_id_salt("quality")
            .width(if compact { 105. } else { 168. })
            .selected_text(title)
            .show_ui(ui, |ui| {
                for (i, (name, w, h, rate)) in QUALITY.iter().enumerate() {
                    let option = ui.selectable_label(
                        self.quality == i,
                        format!("{name}    {w} × {h}   /   {rate} fps"),
                    );
                    crate::shots::track(("use-quality", i), option.interact_rect);
                    if option.clicked() {
                        self.apply_quality(i);
                        ui.close();
                    }
                }
                if !compact {
                    ui.separator();
                    if ui.button("本机性能测试").clicked() {
                        self.open_profile();
                        ui.close();
                    }
                }
            });
        crate::shots::track("quality-menu", menu.response.interact_rect);
        menu.response
            .on_hover_text("每路仿真画质，记住本机选择。不会改变相机参数或覆盖分析。");
    }
    pub fn monitor(&mut self, ui: &mut Ui, r: Rect) {
        if self.media.external() {
            self.external_monitor(ui, r);
            return;
        }
        if self.flow.frame_pair.is_some() {
            self.pair_view(ui, r);
            return;
        }
        let t = r.top();
        let x = r.left();
        let w = r.width();
        let p = ui.painter().clone();
        let active = self.sim.clock().playing;
        let focus = self.focus;
        if focus.is_some() {
            if action(
                ui,
                rect(x, t, 108., 34.),
                "exit",
                Icon::Back,
                "返回总览",
                true,
            )
            .clicked()
            {
                self.focus = None;
            }
            txt(
                &p,
                pos2(x + 123., t + 17.),
                Align2::LEFT_CENTER,
                "按 Esc 还原",
                13.,
                DIM,
            );
        } else {
            if action(
                ui,
                rect(x, t, 104., 34.),
                "split",
                Icon::Split,
                "驾驶视图",
                !self.wall,
            )
            .clicked()
            {
                self.wall = false
            }
            if action(
                ui,
                rect(x + 109., t, 96., 34.),
                "wall",
                Icon::Grid,
                "视频墙",
                self.wall,
            )
            .clicked()
            {
                self.wall = true
            }
        }
        let right = r.right();
        if action(
            ui,
            rect(x + 218., t, 109., 34.),
            "snapshot",
            Icon::Camera,
            if self.writer.is_some() {
                "保存中"
            } else {
                "同步抓帧"
            },
            false,
        )
        .on_hover_text("保存全部启用镜头、外部场景、融合画面和工程 · F8")
        .clicked()
        {
            self.request_snapshot();
        }
        let cfg = rect(right - 137., t, 137., 34.);
        if w >= 1140.
            && action(
                ui,
                rect(x + 330., t, 114., 34.),
                "profile",
                Icon::Chart,
                "性能测试",
                false,
            )
            .on_hover_text("按当前布局实测多路仿真与融合速度")
            .clicked()
        {
            self.open_profile();
            ui.ctx().request_repaint();
        }
        if command(
            ui,
            rect(x + if w >= 1140. { 449. } else { 330. }, t, 114., 34.),
            "compare-sim",
            Some(Icon::Split),
            "同帧对比",
            Tone::Quiet,
        )
        .on_hover_text("暂停在当前时刻，使用相同姿态渲染两种布局的融合画面")
        .clicked()
        {
            self.pair_start();
            if self.flow.frame_pair.is_some() {
                return;
            }
        }
        if action(ui, cfg, "env", Icon::Adjust, "环境与灯光", self.params).clicked() {
            self.params = !self.params
        }
        let mut opts = child(ui, rect(right - 320., t + 1., 174., 38.), "perf");
        self.quality_menu(&mut opts, false);
        let left = x + if w >= 1140. { 568. } else { 449. };
        self.source_buttons(ui, rect(left, t, (right - left - 326.).min(247.), 34.));
        if let Some(rec) = &self.media.record
            && w > 1345.
        {
            txt(
                &p,
                pos2(right - 344., t + 17.),
                Align2::RIGHT_CENTER,
                format!("录制中    {} 帧    ·    跳过 {}", rec.frames, rec.dropped),
                13.,
                AMBER,
            );
        } else if w > 1365. {
            let xx = right - 348.;
            let state = if self.offline_animation {
                "逐帧预览"
            } else if active {
                "运行中"
            } else {
                "已暂停"
            };
            let n = self
                .state
                .plan()
                .units
                .iter()
                .enumerate()
                .filter(|(i, u)| u.enabled && self.view.receiving(*i))
                .count();
            p.circle_filled(
                pos2(xx - 199., t + 17.),
                3.8,
                if active { MINT } else { AMBER },
            );
            txt(
                &p,
                pos2(xx - 187., t + 17.),
                Align2::LEFT_CENTER,
                format!("{state}     {n} 路"),
                13.,
                SUB,
            );
            mono(
                &p,
                pos2(xx, t + 17.),
                Align2::RIGHT_CENTER,
                if self.offline_animation {
                    "".into()
                } else if !active {
                    "空格播放".into()
                } else if self.fps < 0.01 {
                    "— fps".into()
                } else {
                    format!("{:.1} fps", self.fps)
                },
                13.,
                if active { MINT } else { SUB },
            );
        }
        let control = rect(x, r.bottom() - 54., w, 54.);
        self.transport(ui, control);
        let mut stage = rect(x, t + 46., w, control.top() - t - 58.);
        if self.view.signal_loss != 0 {
            self.outage_banner(ui, rect(x, stage.top(), w, 42.));
            stage.min.y += 51.;
            if self.flow.frame_pair.is_some() {
                return;
            }
        }
        if let Some(f) = focus {
            self.big(ui, stage, f, true);
        } else if self.wall {
            self.wall_view(ui, stage);
        } else {
            let count = self.state.plan().units.len();
            let row_h = (stage.height() * 0.232).clamp(104., 176.);
            let strip = rect(x, stage.bottom() - row_h, w, row_h);
            let half = (w - 12.) * 0.5;
            let height = stage.height() - if count > 0 { row_h + 10. } else { 0. };
            self.big(
                ui,
                rect(x, stage.top(), half, height),
                self.leftcam.map_or(Focus::Scene, Focus::Camera),
                false,
            );
            self.big(
                ui,
                rect(x + half + 12., stage.top(), half, height),
                Focus::Fuse,
                false,
            );
            if count > 0 {
                self.film(ui, strip)
            }
        }
        if self.params {
            self.environment_dialog(ui.ctx())
        }
        if self.track_popup {
            self.track_window(ui.ctx());
        }
    }
    pub(crate) fn big(&mut self, ui: &mut Ui, r: Rect, f: Focus, expanded: bool) {
        let p = ui.painter().clone();
        let wide = r.width() > 535.;
        plate(&p, r, BAR);
        let y = r.top() + 21.;
        let x = r.left() + 14.;
        let dst = rect(
            r.left() + 1.,
            r.top() + 42.,
            r.width() - 2.,
            r.height() - 43.,
        );
        p.rect_filled(dst, 7, Color32::from_rgb(6, 14, 20));
        let ctrl = rect(r.right() - 40., r.top() + 5., 32., 32.);
        if action(
            ui,
            ctrl,
            ("full", format!("{f:?}")),
            if expanded { Icon::Close } else { Icon::Expand },
            "",
            false,
        )
        .on_hover_text(if expanded { "还原" } else { "放大" })
        .clicked()
        {
            self.focus = if expanded { None } else { Some(f) }
        }
        let title = match f {
            Focus::Scene => "外部场景".into(),
            Focus::Fuse => "环视融合".into(),
            Focus::Camera(i) => self
                .state
                .plan()
                .units
                .get(i)
                .map(|u| format!("{}   {}", u.id, short(&u.label, 10)))
                .unwrap_or_default(),
        };
        icon(
            &p,
            pos2(x + 10., y),
            match f {
                Focus::Scene => Icon::Layout,
                Focus::Fuse => Icon::Target,
                _ => Icon::Camera,
            },
            18.,
            BLUE,
        );
        let title_w = if matches!(f, Focus::Camera(_)) && !expanded && !self.media.external() {
            r.width() - 309.
        } else {
            r.width()
                - if matches!(f, Focus::Camera(_)) {
                    218.
                } else {
                    107.
                }
        };
        fit_text(
            &p,
            rect(x + 29., y - 15., title_w, 30.),
            title,
            heavy(14.),
            TEXT,
        );
        let (texture, aspect) = match f {
            Focus::Camera(i) => {
                if i >= self.gpu.streams.ids.len() || i >= self.state.plan().units.len() {
                    return;
                }
                let c = &self.state.plan().units[i];
                (
                    self.gpu.streams.ids[i],
                    c.camera.width as f32 / c.camera.height.max(1) as f32,
                )
            }
            Focus::Scene => (self.gpu.views.ids[0], self.gpu.views.aspect()),
            Focus::Fuse => (
                self.gpu.views.ids[2],
                match self.view.stitch {
                    Stitch::Ring => 3.6,
                    Stitch::Sphere => 2.,
                    _ => self.gpu.views.aspect(),
                },
            ),
        };
        let fit = image_rect(dst, aspect);
        if f == Focus::Scene && !expanded {
            let mut cover = fit;
            let s = (dst.width() / fit.width())
                .max(dst.height() / fit.height())
                .min(1.35);
            cover = Rect::from_center_size(dst.center(), cover.size() * s);
            pic(&p.with_clip_rect(dst), cover, texture);
        } else {
            pic(&p, fit, texture)
        }
        match f {
            Focus::Scene => {
                if action(
                    ui,
                    rect(ctrl.left() - 85., ctrl.top(), 80., 32.),
                    "reset_view",
                    Icon::Reset,
                    "复位",
                    false,
                )
                .clicked()
                {
                    self.view.scene = View::default().scene;
                    self.dirty = true
                }
                let (resp, moved) = orbit(ui, dst, &mut self.view.scene, "scene orbit");
                if resp.double_clicked() {
                    self.focus = if expanded { None } else { Some(f) }
                }
                self.dirty |= moved;
                let pos = self.sim.pose;
                let a = pos.angles.x.to_degrees().rem_euclid(360.);
                let strip = rect(
                    dst.left() + 13.,
                    dst.bottom() - 42.,
                    if wide { 344. } else { 258. },
                    30.,
                );
                p.rect_filled(strip, 6, Color32::from_black_alpha(150));
                let mut stats = format!("航向  {:03.0}°     离底  {:.2} m", a, pos.pos.z);
                if wide {
                    stats += &format!("     俯仰  {:+.1}°", pos.angles.y.to_degrees());
                }
                txt(
                    &p,
                    strip.left_center() + vec2(12., 0.),
                    Align2::LEFT_CENTER,
                    stats,
                    13.,
                    TEXT,
                );
                let at = pos2(dst.right() - 40., dst.bottom() - 40.);
                p.circle_filled(at, 26., Color32::from_black_alpha(125));
                p.circle_stroke(at, 25., Stroke::new(1_f32, SUB));
                let north = self.view.scene.az + pos.angles.x + std::f32::consts::FRAC_PI_2;
                let dir = Vec2::angled(north - std::f32::consts::FRAC_PI_2);
                let side = dir.rot90();
                p.add(Shape::convex_polygon(
                    vec![
                        at + dir * 16.,
                        at - dir * 10. + side * 8.,
                        at - dir * 5.,
                        at - dir * 10. - side * 8.,
                    ],
                    MINT,
                    Stroke::NONE,
                ));
            }
            Focus::Camera(i) => {
                let c = &self.state.plan().units[i];
                let zoom = c.camera.zoom;
                if let Some((k, q)) = self.flow.probe
                    && k == i
                    && c.enabled
                    && self.view.receiving(i)
                    && self.source_pin.is_none()
                {
                    let uv = c.optic(self.ocean.zoom).project(q);
                    let text = if let Some(uv) = uv {
                        mark_pixel(&p, fit, uv);
                        format!(
                            "理论投影    X {:.0}   Y {:.0}   Z {:.0} mm",
                            q.x * 1000.,
                            q.y * 1000.,
                            q.z * 1000.
                        )
                    } else {
                        "诊断点不在本镜头视场内".to_owned()
                    };
                    let b = rect(
                        dst.left() + 10.,
                        dst.top() + 10.,
                        dst.width().min(364.) - 20.,
                        32.,
                    );
                    p.rect_filled(b, 5, Color32::from_black_alpha(192));
                    fit_text(
                        &p,
                        rect(b.left() + 11., b.top(), b.width() - 47., 32.),
                        text,
                        FontId::proportional(12.5),
                        AMBER,
                    );
                    if command(
                        ui,
                        rect(b.right() - 32., b.top() + 1., 31., 30.),
                        "dismiss-point",
                        Some(Icon::Close),
                        "",
                        Tone::Quiet,
                    )
                    .on_hover_text("隐藏设计点。标记只表示理论投影，不代表实际场景中存在物体。")
                    .clicked()
                    {
                        self.flow.probe = None;
                    }
                }
                if let Some((_, Origin::Sources(a, b))) = self.source_pin
                    && let Some(src) = [Some(a), b].into_iter().flatten().find(|v| v.slot == i)
                {
                    mark_pixel(&p, fit, src.uv);
                    let badge = rect(dst.left() + 12., dst.top() + 12., 230., 28.);
                    let pixel = |v: f32, n: u32| ((v * n as f32) as u32).min(n - 1);
                    p.rect_filled(badge, 5, Color32::from_black_alpha(182));
                    txt(
                        &p,
                        badge.left_center() + vec2(11., 0.),
                        Align2::LEFT_CENTER,
                        format!(
                            "贡献 {}%   ·   输入像素约 ({}, {})",
                            src.share,
                            pixel(src.uv[0], self.gpu.streams.w),
                            pixel(src.uv[1], self.gpu.streams.h)
                        ),
                        12.,
                        MINT,
                    );
                }
                let mount = rect(
                    ctrl.left()
                        - if expanded || self.media.external() {
                            119.
                        } else {
                            227.
                        },
                    ctrl.top(),
                    110.,
                    32.,
                );
                if command(
                    ui,
                    mount,
                    ("jump-mount", i),
                    Some(Icon::Target),
                    "定位机位",
                    Tone::Quiet,
                )
                .on_hover_text(if self.media.external() {
                    "停止外部输入并返回此相机的安装位置"
                } else {
                    "暂停仿真并回到这台相机的安装位置"
                })
                .clicked()
                {
                    self.return_to_mount(i);
                    return;
                }
                if !expanded
                    && !self.media.external()
                    && action(
                        ui,
                        rect(ctrl.left() - 115., ctrl.top(), 110., 32.),
                        "external",
                        Icon::Back,
                        "外部场景",
                        false,
                    )
                    .clicked()
                {
                    self.leftcam = None;
                    self.source_pin = None;
                }
                if !c.enabled || !self.view.receiving(i) {
                    txt(
                        &p,
                        dst.center(),
                        Align2::CENTER_CENTER,
                        if c.enabled {
                            self.media.signal_label(i)
                        } else {
                            "布局中已停用"
                        },
                        18.,
                        DIM,
                    );
                }
                if ui
                    .interact(dst, ui.make_persistent_id(("feed", i)), Sense::click())
                    .double_clicked()
                {
                    self.focus = if expanded { None } else { Some(f) }
                }
                if self.media.external() {
                    if c.enabled && self.view.receiving(i) {
                        let info = rect(
                            dst.left() + 12.,
                            dst.bottom() - 44.,
                            (dst.width() - 24.).min(298.),
                            32.,
                        );
                        p.rect_filled(info, 5, Color32::from_black_alpha(172));
                        fit_text(
                            &p,
                            info.shrink2(vec2(12., 0.)),
                            self.media.channel(i),
                            FontId::proportional(12.5),
                            TEXT,
                        );
                    }
                    return;
                }
                let bar = rect(
                    dst.left() + 11.,
                    dst.bottom() - 43.,
                    if zoom { 334. } else { 160. },
                    34.,
                );
                p.rect_filled(bar, 6, Color32::from_black_alpha(174));
                let mut top = child(ui, bar.shrink2(vec2(6., 1.)), "tog");
                top.horizontal(|ui| {
                    let c = &self.state.plan().units[i];
                    let mut on = c.enabled && self.view.receiving(i);
                    let input = ui
                        .add_enabled(c.enabled, Checkbox::new(&mut on, "输入"))
                        .on_hover_text("临时断开或恢复仿真信号，不修改机位")
                        .on_disabled_hover_text("此机位已停用，请在安装布局中启用");
                    let change = input.changed();
                    crate::shots::track(("signal", i), input.interact_rect);
                    if zoom {
                        let mut mm = self.ocean.zoom * 18.;
                        if ui
                            .add(
                                Slider::new(&mut mm, 18.0..=35.0)
                                    .suffix(" mm")
                                    .fixed_decimals(1),
                            )
                            .changed()
                        {
                            self.ocean.zoom = mm / 18.;
                            self.dirty = true;
                        }
                    } else if c.camera.calibration.is_some() {
                        tag(ui, "鱼眼标定", MINT);
                    } else {
                        tag(
                            ui,
                            format!(
                                "{:.1}° × {:.1}°",
                                c.camera.water_fov()[0],
                                c.camera.water_fov()[1]
                            ),
                            SUB,
                        );
                    }
                    if change {
                        self.toggle_signal(i);
                    }
                });
            }
            Focus::Fuse => {
                let w = if wide { 61. } else { 49. };
                let start = ctrl.left() - 5. * w - 8.;
                for (j, (title, mode)) in [
                    ("深度", Stitch::Depth),
                    ("碗面", Stitch::Bowl),
                    ("鸟瞰", Stitch::Flat),
                    ("环带", Stitch::Ring),
                    ("球面", Stitch::Sphere),
                ]
                .into_iter()
                .enumerate()
                {
                    if self.media.external() && mode == Stitch::Depth {
                        continue;
                    }
                    let b = rect(start + j as f32 * w, y - 14., w - 3., 28.);
                    let on = mode == self.view.stitch;
                    crate::shots::track(("mode", j), b);
                    let resp = ui
                        .interact(b, ui.make_persistent_id(("mode", j)), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    let resp = resp.on_hover_text(match mode {
                        Stitch::Depth => {
                            "仿真深度辅助 · 由各路彩色图与深度重建，实机需另有深度来源"
                        }
                        Stitch::Bowl => "碗面投影 · 海底平面与周向柱面，障碍物可能重影",
                        Stitch::Flat => "鸟瞰 · 以海床零高度平面为参考",
                        Stitch::Ring => "环带 · 360° 圆柱展开",
                        Stitch::Sphere => "球面 · 360° 经度和 180° 纬度展开",
                    });
                    if on || resp.hovered() {
                        p.rect_filled(b, 5, if on { BLUE_BG } else { RAISED });
                    }
                    txt(
                        &p,
                        b.center(),
                        Align2::CENTER_CENTER,
                        title,
                        13.,
                        if on { BLUE } else { SUB },
                    );
                    if resp.clicked() {
                        self.view.stitch = mode;
                        self.view.fusion = if mode == Stitch::Flat {
                            Orbit::new(-90., 89.88, 5.4)
                        } else {
                            View::default().fusion
                        };
                        self.dirty = true
                    }
                }
                let (resp, moved) = orbit(ui, dst, &mut self.view.fusion, "fusion orbit");
                self.view.fusion.el = self.view.fusion.el.max(0.12);
                if (resp.secondary_clicked() || self.view.sources && resp.clicked())
                    && let Some(at) = resp
                        .interact_pointer_pos()
                        .filter(|a| fit.contains(*a) && a.y < dst.bottom() - 48.)
                {
                    let q = (at - fit.min) / fit.size();
                    self.inspect_source([q.x, q.y]);
                    ui.ctx().request_repaint();
                } else if resp.double_clicked() {
                    self.focus = if expanded { None } else { Some(f) }
                }
                if let Some((uv, _)) = self.source_pin {
                    mark_pixel(&p, fit, uv);
                }
                self.dirty |= moved;
                let top = dst.bottom() - 43.;
                let body = matches!(
                    self.view.stitch,
                    Stitch::Bowl | Stitch::Flat | Stitch::Depth
                );
                let b = rect(x, top, if body { 211. } else { 132. }, 32.);
                p.rect_filled(b, 6, Color32::from_black_alpha(183));
                let mut controls = child(ui, b.shrink2(vec2(6., 0.)), "fusion_mask");
                controls.horizontal(|ui| {
                    if body && ui.checkbox(&mut self.view.body, "机身").changed() {
                        self.dirty = true
                    }
                    if ui
                        .checkbox(&mut self.view.sources, "来源")
                        .on_hover_text("按主要来源着色。单击着色图查看贡献最大的两路原图。普通画面可用右键查看。")
                        .changed()
                    {
                        self.dirty = true
                    }
                    if action(
                        ui,
                        rect(b.right() - 36., top, 31., 31.),
                        "fr",
                        Icon::Reset,
                        "",
                        false,
                    )
                    .on_hover_text("重置融合视角")
                    .clicked()
                    {
                        self.view.fusion = if self.view.stitch == Stitch::Flat {
                            Orbit::new(-90., 89.9, 5.4)
                        } else {
                            View::default().fusion
                        };
                        self.dirty = true;
                    }
                });
                if self.flow.frame_pair.is_none()
                    && command(
                        ui,
                        rect(dst.right() - 104., dst.top() + 10., 93., 29.),
                        "seam-review",
                        Some(Icon::Chart),
                        "拼接质量",
                        Tone::Secondary,
                    )
                    .on_hover_text("冻结当前帧，检查重叠、色差、局部错位与校色")
                    .clicked()
                {
                    self.quality_start(ui.ctx());
                }
                if self.view.stitch == Stitch::Depth {
                    let badge = rect(x, dst.top() + 12., 136., 28.);
                    p.rect_filled(badge, 5, Color32::from_black_alpha(163));
                    txt(
                        &p,
                        badge.center(),
                        Align2::CENTER_CENTER,
                        "仿真深度辅助",
                        13.,
                        AMBER,
                    );
                }
                let label = rect(dst.right() - 127., top, 115., 31.);
                if label.left() - b.right() > 109. && self.source_pin.is_none() {
                    let at = pos2((label.left() + b.right()) * 0.5, label.center().y);
                    p.rect_filled(
                        Rect::from_center_size(at, vec2(104., 28.)),
                        5,
                        Color32::from_black_alpha(135),
                    );
                    txt(
                        &p,
                        at,
                        Align2::CENTER_CENTER,
                        if self.view.sources {
                            "单击定位原图"
                        } else {
                            "右键查来源"
                        },
                        12.,
                        TEXT,
                    );
                }
                p.rect_filled(label, 6, Color32::from_black_alpha(150));
                for i in 0..4 {
                    let a = label.min + vec2(10. + i as f32 * 4., 21.);
                    p.line_segment([a, a + vec2(6., -12.)], Stroke::new(1.5_f32, SUB));
                }
                txt(
                    &p,
                    label.left_center() + vec2(36., 0.),
                    Align2::LEFT_CENTER,
                    "无图像区",
                    12.,
                    TEXT,
                );
            }
        }
    }

    pub(crate) fn inspect_source(&mut self, uv: [f32; 2]) {
        match self.gpu.trace(uv) {
            Ok(origin) => {
                self.sim.control().playing = false;
                self.media.pause();
                self.focus = None;
                self.source_pin = Some((uv, origin));
                if let Origin::Sources(first, _) = origin {
                    self.leftcam = Some(first.slot);
                    self.video_page = usize::MAX;
                } else {
                    self.leftcam = None;
                }
            }
            Err(e) => self.warn(format!("来源检查失败 · {e}")),
        }
    }
    pub(crate) fn film(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter();
        let n = self.state.plan().units.len();
        let per = (((r.width() + 9.) / 122.).floor() as usize).max(1);
        if let Some((_, origin)) = self.source_pin {
            let at = r.min + vec2(151., 15.);
            match origin {
                Origin::Sources(a, b) => {
                    txt(p, at, Align2::LEFT_CENTER, "主要来源", 13., SUB);
                    for (j, src) in [Some(a), b].into_iter().flatten().enumerate() {
                        let tile = rect(at.x + 66. + 116. * j as f32, r.top() + 1., 110., 28.);
                        let Some(cam) = self.state.plan().units.get(src.slot) else {
                            continue;
                        };
                        let selected = self.leftcam == Some(src.slot);
                        let response = ui
                            .interact(
                                tile,
                                ui.make_persistent_id(("source-share", j)),
                                Sense::click(),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(
                                "点击查看该路原图。显示权重最高的两路，分母含全部有效镜头。",
                            );
                        p.rect_filled(
                            tile,
                            5,
                            if selected {
                                TEAL
                            } else if response.hovered() {
                                RAISED
                            } else {
                                BAR
                            },
                        );
                        p.circle_filled(
                            tile.left_center() + vec2(12., 0.),
                            5.,
                            feed_color(src.slot),
                        );
                        txt(
                            p,
                            tile.center() + vec2(6., 0.),
                            Align2::CENTER_CENTER,
                            format!("{}   {}%", short(&cam.id, 5), src.share),
                            13.,
                            if selected { MINT } else { TEXT },
                        );
                        if response.clicked() {
                            self.leftcam = Some(src.slot);
                            self.video_page = src.slot / per;
                            ui.ctx().request_repaint();
                        }
                    }
                    if self.video_page == usize::MAX {
                        self.video_page = a.slot / per;
                    }
                }
                _ => txt(
                    p,
                    at,
                    Align2::LEFT_CENTER,
                    if origin == Origin::Vehicle {
                        "这里叠加了机身模型"
                    } else {
                        "这里没有有效的环视输入"
                    },
                    13.,
                    AMBER,
                ),
            }
            let exit = rect(at.x + 306., r.top() + 1., 100., 28.);
            let done = ui
                .interact(exit, ui.make_persistent_id("exit trace"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            txt(
                p,
                exit.center(),
                Align2::CENTER_CENTER,
                "退出定位  Esc",
                12.,
                if done.hovered() { MINT } else { SUB },
            );
            if done.clicked() {
                self.source_pin = None;
                self.leftcam = None;
            }
        } else {
            txt(
                p,
                r.min + vec2(152., 15.),
                Align2::LEFT_CENTER,
                if self.view.sources {
                    "颜色对应主要来源    ·    单击融合图定位"
                } else {
                    "单击看原图    ·    双击放大    ·    右键定位机位"
                },
                12.,
                DIM,
            );
        }
        let pages = n.div_ceil(per.max(1));
        self.video_page = self.video_page.min(pages.saturating_sub(1));
        let step = if pages > 1 { 102. } else { 0. };
        let first = self.video_page * per;
        let total = (n - first).min(per);
        icon(
            p,
            pos2(r.left() + 10., r.top() + 15.),
            Icon::Camera,
            17.,
            SUB,
        );
        txt(
            p,
            r.min + vec2(27., 15.),
            Align2::LEFT_CENTER,
            {
                let active = self
                    .state
                    .plan()
                    .units
                    .iter()
                    .enumerate()
                    .filter(|(i, u)| u.enabled && self.view.receiving(*i))
                    .count();
                if active == n {
                    format!("同步相机   {n}")
                } else {
                    format!("在线   {active} / {n}")
                }
            },
            14.,
            TEXT,
        );
        let control = rect(r.right() - step - 108., r.top(), 108., 30.);
        if action(ui, control, "all_vid", Icon::Grid, "全部画面", false).clicked() {
            self.wall = true
        }
        if pages > 1 {
            let b = rect(r.right() - 97., r.top(), 29., 29.);
            if action(ui, b, "prev", Icon::Back, "", false).clicked() {
                self.video_page = (pages + self.video_page - 1) % pages;
            }
            txt(
                ui.painter(),
                pos2(r.right() - 48., r.top() + 15.),
                Align2::CENTER_CENTER,
                format!("{}/{}", self.video_page + 1, pages),
                12.,
                SUB,
            );
            if action(
                ui,
                b.translate(vec2(67., 0.)),
                "next",
                Icon::Arrow,
                "",
                false,
            )
            .clicked()
            {
                self.video_page = (1 + self.video_page) % pages;
            }
        }
        let gap = 8.;
        let w = (r.width() + gap) / n.min(per).max(1) as f32 - gap;
        for i in 0..total {
            self.tile(
                ui,
                rect(
                    r.left() + i as f32 * (w + gap),
                    r.top() + 35.,
                    w,
                    r.height() - 35.,
                ),
                i + first,
                false,
            )
        }
    }
    fn tile(&mut self, ui: &mut Ui, b: Rect, i: usize, large: bool) {
        let Some(c) = self.state.plan().units.get(i) else {
            return;
        };
        let Some(id) = self.gpu.streams.ids.get(i) else {
            return;
        };
        let p = ui.painter();
        crate::shots::track(("tile", i), b);
        let res = ui
            .interact(b, ui.make_persistent_id(("tile", i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let selected = self.leftcam == Some(i);
        p.rect_filled(b, 7, BAR);
        let on = c.enabled && self.view.receiving(i);
        let title = if large || b.width() > 136. {
            format!("{}  {}", c.id, short(&c.label, 7))
        } else {
            short(&c.id, 7)
        };
        let f = if large {
            rect(b.left(), b.top() + 34., b.width(), b.height() - 34.)
        } else {
            b
        };
        if on {
            let src = image_rect(f, c.camera.width as f32 / c.camera.height.max(1) as f32);
            if large {
                pic(p, src, *id)
            } else {
                let cover = (f.width() / src.width())
                    .max(f.height() / src.height())
                    .min(1.32);
                pic(
                    &p.with_clip_rect(f),
                    Rect::from_center_size(f.center(), src.size() * cover),
                    *id,
                );
            }
        } else {
            txt(
                p,
                f.center(),
                Align2::CENTER_CENTER,
                if c.enabled {
                    self.media.signal_label(i)
                } else {
                    "已停用"
                },
                14.,
                if c.enabled { AMBER } else { DIM },
            )
        }
        let tag_box = rect(
            b.left() + 5.,
            b.top() + 5.,
            ((title.chars().count() * 12) as f32 + 21.).min(b.width() - 9.),
            23.,
        );
        if !large {
            p.rect_filled(tag_box, 4, Color32::from_black_alpha(172));
        }
        p.circle_filled(
            tag_box.left_center() + vec2(9., 0.),
            if self.view.sources && !large { 4.5 } else { 3. },
            if !on {
                RED
            } else if c.main {
                AMBER
            } else if self.view.sources && !large {
                feed_color(i)
            } else {
                MINT
            },
        );
        let available = b.width()
            - if large {
                if b.width() >= 220. { 108. } else { 67. }
            } else {
                27.
            };
        fit_text(
            p,
            rect(
                tag_box.left() + 18.,
                tag_box.top(),
                available,
                tag_box.height(),
            ),
            title,
            FontId::proportional(if large { 14. } else { 12. }),
            if c.main { AMBER } else { TEXT },
        );
        if selected || res.hovered() {
            p.rect_stroke(
                b,
                7,
                Stroke::new(1.5_f32, if selected { MINT } else { SUB }),
                StrokeKind::Inside,
            );
        }
        let mut open = res.double_clicked() || large && res.clicked();
        let mut jump = res.secondary_clicked();
        if res.clicked() || open {
            self.editor = EditType::Unit(i);
        }
        if !large && res.clicked() {
            self.flow.probe = None;
            self.leftcam = if selected && !self.media.external() {
                None
            } else {
                Some(i)
            }
        }
        if large {
            if b.width() >= 220. {
                jump |= command(
                    ui,
                    rect(b.right() - 70., b.top() + 2., 31., 30.),
                    ("locate-camera", i),
                    Some(Icon::Target),
                    "",
                    Tone::Quiet,
                )
                .on_hover_text("查看此相机在机身上的位置")
                .clicked();
            }
            let b = rect(b.right() - 36., b.top() + 2., 32., 30.);
            if !self.media.external()
                && action(
                    ui,
                    b,
                    ("enable", i),
                    if on { Icon::Eye } else { Icon::Off },
                    "",
                    false,
                )
                .on_hover_text(if !c.enabled {
                    "此机位已在布局中停用"
                } else if on {
                    "模拟此路断流，查看盲区变化"
                } else {
                    "恢复此路输入"
                })
                .clicked()
            {
                self.toggle_signal(i);
                open = false;
            }
        }
        if jump {
            self.return_to_mount(i);
        } else if open {
            self.leftcam = Some(i);
            self.focus = Some(Focus::Camera(i));
            self.dirty = true
        }
    }
    pub(crate) fn wall_view(&mut self, ui: &mut Ui, r: Rect) {
        let n = self.state.plan().units.len();
        if n == 0 {
            txt(
                ui.painter(),
                r.center(),
                Align2::CENTER_CENTER,
                "请在布局中添加相机",
                17.,
                SUB,
            );
            return;
        }
        let columns = (((n as f32 * r.aspect_ratio() / 1.6).sqrt()).ceil() as usize).clamp(1, n);
        let rows = n.div_ceil(columns);
        let w = (r.width() + 10.) / columns as f32;
        let h = (r.height() + 10.) / rows as f32;
        for i in 0..n {
            self.tile(
                ui,
                rect(
                    r.left() + w * (i % columns) as f32,
                    r.top() + h * (i / columns) as f32,
                    w - 10.,
                    h - 10.,
                ),
                i,
                true,
            )
        }
    }
    fn transport(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        plate(&p, r, BAR);
        let mid = r.center().y;
        let x = r.left() + 10.;
        let y = mid - 17.;
        let play = self.sim.clock().playing;
        let mode = self.sim.clock().mode;
        let b = rect(x, y, 36., 34.);
        crate::shots::track("play", b);
        let main = ui
            .interact(b, Id::new("play"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("播放 / 暂停   空格");
        p.rect_filled(b, 7, if main.hovered() { FOCUS } else { ACCENT });
        icon(
            &p,
            b.center(),
            if play { Icon::Pause } else { Icon::Play },
            20.,
            Color32::WHITE,
        );
        if main.clicked() {
            if !play
                && mode == Mode::Replay
                && self.sim.clock().replay >= self.sim.clock().trace.len()
            {
                self.sim.reset(Mode::Replay)
            }
            self.sim.control().playing = !play;
            self.dirty = true
        }
        if action(
            ui,
            rect(x + 42., y, 33., 34.),
            "step",
            Icon::Next,
            "",
            false,
        )
        .on_hover_text("单步  1/60 s")
        .clicked()
        {
            self.sim.control().playing = false;
            self.step = true;
            self.dirty = true;
        }
        if action(
            ui,
            rect(x + 80., y, 33., 34.),
            "rewind",
            Icon::Reset,
            "",
            false,
        )
        .on_hover_text("回到起点")
        .clicked()
        {
            self.sim.reset(mode);
            self.dirty = true
        }
        mono(
            &p,
            pos2(x + 129., mid),
            Align2::LEFT_CENTER,
            clock_text(self.sim.clock().t),
            16.,
            TEXT,
        );
        p.vline(x + 224., y + 5.0..=y + 29., Stroke::new(1_f32, EDGE));
        if action(
            ui,
            rect(x + 238., y, 101., 34.),
            "manual",
            Icon::Drive,
            "手动驾驶",
            mode == Mode::Pilot,
        )
        .clicked()
        {
            self.sim.control().mode = Mode::Pilot;
            self.sim.control().playing = true
        }
        if action(
            ui,
            rect(x + 346., y, 106., 34.),
            "route",
            Icon::Wave,
            "巡检航线",
            mode == Mode::Route,
        )
        .on_hover_text("从起点重复 48 秒的演示路线")
        .clicked()
        {
            self.sim.reset(Mode::Route);
            self.sim.control().playing = true;
            self.dirty = true;
        }
        let rec = self.sim.clock().recording;
        if action(
            ui,
            rect(x + 464., y, 102., 34.),
            "record",
            Icon::Record,
            if rec { "停止记录" } else { "记轨迹" },
            rec,
        )
        .on_hover_text("在内存中记录运动轨迹，切换方案后可重放")
        .clicked()
        {
            self.sim.record();
            self.dirty = true;
        }
        if rec {
            p.circle_filled(pos2(x + 480., mid), 5., RED);
        }
        if !self.sim.clock().trace.is_empty()
            && !rec
            && action(
                ui,
                rect(x + 566., y, 79., 34.),
                "replay",
                Icon::Play,
                "回放",
                mode == Mode::Replay,
            )
            .clicked()
        {
            self.sim.reset(Mode::Replay);
            self.sim.control().playing = true;
            self.dirty = true
        }
        let offset = if self.sim.clock().trace.is_empty() || rec {
            573.
        } else {
            652.
        };
        if action(
            ui,
            rect(x + offset, y, 96., 34.),
            "track manager",
            Icon::Adjust,
            "时间轴",
            self.track_popup,
        )
        .on_hover_text("定位航线或录像轨迹，导入或导出轨迹文件")
        .clicked()
        {
            self.track_popup = !self.track_popup;
        }
        let a = rect(r.right() - 97., y, 86., 34.);
        if action(ui, a, "hotkeys", Icon::Help, "按键", false).clicked() {
            self.help = true
        }
        if r.width() > 1225. {
            txt(
                &p,
                pos2(a.left() - 16., mid),
                Align2::RIGHT_CENTER,
                "W A S D   平移      Q E   转向      R F   升沉",
                13.,
                SUB,
            );
        }
    }
    fn track_window(&mut self, ctx: &Context) {
        let mut open = true;
        Window::new("时间轴与轨迹")
            .open(&mut open)
            .default_width(490.)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_BOTTOM, [0., -85.])
            .show(ctx, |ui| {
                let c = self.sim.clock();
                let mode = c.mode;
                let rec = c.recording;
                let length = c.trace.len().saturating_sub(1) as f32 / 60.;
                let current = if mode == Mode::Replay {
                    c.replay.saturating_sub(1) as f32 / 60.
                } else {
                    c.t.rem_euclid(48.)
                };
                ui.horizontal(|ui| {
                    if chip(ui, "巡检航线", mode == Mode::Route)
                        .on_hover_text("跳至 48 秒标准航线起点")
                        .clicked()
                    {
                        self.sim.reset(Mode::Route);
                        self.sim.seek(0.);
                        self.dirty = true;
                    }
                    if ui
                        .add_enabled(length > 0. && !rec, Button::new("定位已录轨迹"))
                        .clicked()
                    {
                        self.sim.reset(Mode::Replay);
                        self.sim.seek(0.);
                        self.dirty = true;
                    }
                    if rec {
                        tag(ui, "正在记录", RED);
                    }
                    sub(ui, format!("已录 {:.2} 秒", length));
                });
                if mode != Mode::Pilot && !rec {
                    let end = if mode == Mode::Route { 48. } else { length };
                    let mut s = current;
                    ui.spacing_mut().slider_width = 317.;
                    if ui
                        .add(
                            Slider::new(&mut s, 0.0..=end.max(0.01))
                                .fixed_decimals(2)
                                .suffix(" s"),
                        )
                        .changed()
                    {
                        self.sim.seek(s);
                        self.dirty = true;
                    }
                    sub(
                        ui,
                        "拖动进度条将暂停。可在同一时刻切换布局，核对各路与融合画面。",
                    );
                } else {
                    sub(
                        ui,
                        "手动驾驶时点“记轨迹”，结束后可复跑或导出。保留最长一小时的位姿。",
                    );
                }
                line(ui);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(length > 0., Button::new("导出轨迹"))
                        .clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .set_file_name("ARV-route.json")
                            .add_filter("轨迹", &["json"])
                            .save_file()
                    {
                        match self.sim.save_track(&path) {
                            Ok(()) => self.note("已保存轨迹，可换机复跑"),
                            Err(e) => self.warn(format!("导出失败 · {e}")),
                        }
                    }
                    if ui
                        .add_enabled(!rec, Button::new("导入轨迹"))
                        .on_hover_text("替换内存中的试验轨迹")
                        .clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("轨迹", &["json"])
                            .pick_file()
                    {
                        match self.sim.load_track(&path) {
                            Ok(()) => {
                                self.dirty = true;
                                self.note("已载入轨迹，按空格播放")
                            }
                            Err(e) => self.warn(format!("导入失败 · {e}")),
                        }
                    }
                    if chip(ui, "回到手动驾驶", false).clicked() {
                        self.sim.control().mode = Mode::Pilot;
                        self.dirty = true;
                    }
                });
                sub(
                    ui,
                    "轨迹只记录机体位姿与时间，场景、相机和灯光沿用当前设置。",
                );
            });
        self.track_popup = open;
    }
    fn environment_dialog(&mut self, ctx: &Context) {
        let mut open = true;
        Window::new("环境与灯光")
            .open(&mut open)
            .default_width(342.)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::RIGHT_TOP, [-20., 115.])
            .show(ctx, |ui| {
                let o = &mut self.ocean;
                ui.horizontal_wrapped(|ui| {
                    for (i, t) in ["管线巡检", "标定场", "礁石海床"].into_iter().enumerate()
                    {
                        if chip(ui, t, o.set == i).clicked() {
                            o.set = i;
                            self.dirty = true;
                        }
                    }
                });
                ui.spacing_mut().slider_width = 154.;
                macro_rules! slider {
                    ($val:expr,$range:expr,$title:expr) => {
                        if ui
                            .add(Slider::new($val, $range).text($title).fixed_decimals(2))
                            .changed()
                        {
                            self.dirty = true;
                        }
                    };
                }
                slider!(&mut o.range, 1.0..=30.0, "可视距离 m");
                slider!(&mut o.sun, 0.0..=1.5, "环境光");
                slider!(&mut o.dust, 0.0..=2.0, "颗粒");
                slider!(&mut o.lights, 0.0..=1.0, "补光总控");
                line(ui);
                title(ui, "镜头与融合");
                slider!(&mut o.zoom, 1.0..=35. / 18., "主视倍率");
                slider!(&mut self.view.radius, 0.2..=25.0, "投影半径 m");
                slider!(&mut self.sim.control().speed, 0.15..=2., "移动速度 m/s");
                let altitude = self.state.project().base().scenario.settings.altitude;
                ui.horizontal(|ui| {
                    sub(ui, format!("当前离底 {:.2} m", self.sim.pose.pos.z));
                    if ui
                        .button(format!("回到分析高度  {altitude:.2} m"))
                        .on_hover_text("恢复起点和水平姿态，暂停并同步分析的离底高度与投影半径")
                        .clicked()
                    {
                        self.align_analysis_scene();
                    }
                });
                sub(
                    ui,
                    "渲染采用简化水体与参考面重投影。补光用于视觉比较，不代表实测照度。",
                );
                if ui.button("恢复默认环境").clicked() {
                    self.ocean = Ocean::default();
                    self.view.radius = 2.4;
                    self.dirty = true
                }
            });
        self.params = open;
    }
}
