//! Device library. A saved template is separate from the copies fitted to a plan.
use crate::{
    app::*,
    editor::optical_setting,
    library::{Confirm, Form, form_name},
    model::*,
    theme::*,
    workflow::Purpose,
};
use egui::*;

fn field(ui: &mut Ui, label: &str, v: &mut f32, min: f32, max: f32, step: f32, suffix: &str) {
    let b = pad_row(ui, 31.);
    let width = (b.width() * 0.44).clamp(111., 177.);
    txt(
        ui.painter(),
        b.left_center(),
        Align2::LEFT_CENTER,
        label,
        13.5,
        SUB,
    );
    ui.put(
        rect(b.right() - width, b.top(), width, 31.),
        DragValue::new(v)
            .range(min..=max)
            .max_decimals(3)
            .speed(step)
            .suffix(suffix),
    );
}
fn name_field(ui: &mut Ui, name: &mut String) {
    let b = pad_row(ui, 34.);
    txt(
        ui.painter(),
        b.left_center(),
        Align2::LEFT_CENTER,
        "型号名称",
        13.5,
        SUB,
    );
    let area = rect(b.left() + 76., b.top(), b.width() - 76., b.height());
    ui.put(
        area,
        TextEdit::singleline(name)
            .hint_text("输入型号名称")
            .margin(Margin::symmetric(9, 6))
            .char_limit(64)
            .desired_width(area.width() - 18.),
    );
}
fn group(ui: &mut Ui, t: &str) {
    let b = pad_row(ui, 27.);
    strong(
        ui.painter(),
        b.left_center(),
        Align2::LEFT_CENTER,
        t,
        15.,
        TEXT,
    );
}
fn camera_form(ui: &mut Ui, c: &mut Camera, read: &mut bool) {
    group(ui, "成像参数");
    name_field(ui, &mut c.name);
    let area = pad_row(ui, 31.);
    let mut boxes = child(ui, area, "lens-mode");
    boxes.horizontal(|ui| {
        ui.checkbox(&mut c.zoom, "18–35 mm 变焦");
        ui.add_enabled(
            c.calibration.is_none(),
            Checkbox::new(&mut c.equidistant, "等距鱼眼近似"),
        );
    });
    ui.add_enabled_ui(c.calibration.is_none(), |ui| {
        let mut flat=c.port.is_some();
        let box_port=ui.checkbox(&mut flat,"从空气视场估算平面舷窗折射");
        crate::shots::track("port-model",box_port.interact_rect);
        if box_port.changed(){
            c.port=flat.then_some(crate::calibration::Port{air:[120.,82.],ratio:1.333});
        }
        if let Some(port)=&mut c.port{
            let hi=if c.equidistant{180.}else{179.};
            for val in &mut port.air{*val=val.min(hi);}
            field(ui,"空气水平视场",&mut port.air[0],1.,hi,0.2,"°");
            field(ui,"空气垂直视场",&mut port.air[1],1.,hi,0.2,"°");
            field(ui,"水 / 舱内折射率",&mut port.ratio,1.001,1.6,0.001,"");
            let f=c.water_fov();
            tag(ui,format!("水下估算  {:.1}° × {:.1}°",f[0],f[1]),BLUE);
            sub(ui,"输入空气值。仅估算平行平窗远场方向，忽略玻璃厚度与光心偏置。已有水下参数时请关闭。");
        }else{
            field(ui, "水下水平视场", &mut c.fov[0], 1., 179., 0.2, "°");
            field(ui, "水下垂直视场", &mut c.fov[1], 1., 179., 0.2, "°");
        }
        let row = pad_row(ui, 31.);
        let w = (row.width() * 0.27).min(105.);
        txt(
            ui.painter(),
            row.left_center(),
            Align2::LEFT_CENTER,
            "分辨率",
            13.5,
            SUB,
        );
        txt(
            ui.painter(),
            row.right_center() - vec2(w + 12., 0.),
            Align2::CENTER_CENTER,
            "×",
            14.,
            DIM,
        );
        ui.put(
            rect(row.right() - w * 2. - 24., row.top(), w, 31.),
            DragValue::new(&mut c.width).range(1..=32768),
        );
        ui.put(
            rect(row.right() - w, row.top(), w, 31.),
            DragValue::new(&mut c.height).range(1..=32768),
        );
    });
    let b = pad_row(ui, 31.);
    let w = (b.width() * 0.44).clamp(111., 177.);
    txt(
        ui.painter(),
        b.left_center(),
        Align2::LEFT_CENTER,
        "额定帧率",
        13.5,
        SUB,
    );
    ui.put(
        rect(b.right() - w, b.top(), w, 31.),
        DragValue::new(&mut c.fps).suffix(" fps").range(1..=32768),
    );
    line(ui);
    group(ui, "镜头标定");
    let row = pad_row(ui, 32.);
    let w = if c.calibration.is_some() {
        row.width() * 0.58
    } else {
        153.
    };
    *read = command(
        ui,
        rect(row.left(), row.top(), w, 32.),
        "load-intrinsics",
        Some(Icon::Import),
        "导入标定或控制点",
        Tone::Secondary,
    )
    .on_hover_text("水下鱼眼 JSON 或已知射线 CSV。CSV 表头为 x,y,z,u,v,check。x 右、y 下、z 前。u 和 v 为像素，check=1 为独立验证。")
    .clicked();
    if c.calibration.is_some()
        && command(
            ui,
            rect(row.left() + w + 8., row.top(), row.width() - w - 8., 32.),
            "forget-intrinsics",
            None,
            "移除标定",
            Tone::Danger,
        )
        .clicked()
    {
        c.calibration = None;
        c.residuals = None;
    }
    if let Some(k) = &c.calibration {
        tag(
            ui,
            format!("标定已启用    fx {:.1}    fy {:.1}", k.fx, k.fy),
            MINT,
        );
        if let Some(stats) = &c.residuals {
            sub(
                ui,
                format!(
                    "拟合 {} 点 · RMS {:.3} px · 最大离轴 {:.1}°",
                    stats.train, stats.rms, stats.max_angle
                ),
            );
            let validation = stats.holdout.map_or("无独立验证点".to_owned(), |e| {
                format!("验证 {} 点 · RMS {e:.3} px", stats.test)
            });
            tag(
                ui,
                format!("{validation}   P95 {:.2} px", stats.p95),
                if stats.holdout.is_some_and(|r| r <= 1.) {
                    MINT
                } else {
                    AMBER
                },
            );
        }
        if ui.button("导出当前内参 JSON").clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_file_name("intrinsics.json")
                .add_filter("JSON", &["json"])
                .save_file()
            && let Err(e) = crate::calibration::save(&path, k, c.residuals.as_ref())
        {
            let _ = rfd::MessageDialog::new()
                .set_title("标定导出失败")
                .set_description(e.to_string())
                .show();
        }
        if c.zoom {
            sub(ui, "内参用于广角端。变焦按焦距比例近似。");
        }
    } else if c.port.is_none() {
        sub(
            ui,
            "当前按标称视场估算。可导入鱼眼 JSON 或已知射线 CSV 拟合水下内参。",
        );
    }
    ui.add_space(5.);
    sub(ui, "来源与备注");
    let rows = if ui.available_height() < 110. { 2 } else { 3 };
    ui.add(
        TextEdit::multiline(&mut c.note)
            .desired_rows(rows)
            .desired_width(f32::INFINITY)
            .margin(Margin::same(8)),
    );
}
fn physical(ui: &mut Ui, form: &mut Form) {
    group(ui, "外形与安装");
    match form {
        Form::Camera(c) => {
            field(ui, "外径", &mut c.diameter, 1., 2000., 0.5, " mm");
            field(ui, "壳长", &mut c.length, 5., 2000., 0.5, " mm");
            field(ui, "重量", &mut c.kg, 0., 1000., 0.05, " kg");
            field(ui, "目标深度", &mut c.depth, 0., 12000., 10., " m");
            optical_setting(ui, c);
        }
        Form::Lamp(l) => {
            field(ui, "外径", &mut l.diameter, 1., 2000., 0.5, " mm");
            field(ui, "壳长", &mut l.length, 1., 2000., 0.5, " mm");
            field(ui, "额定深度", &mut l.depth, 0., 12000., 10., " m");
            sub(ui, "灯具按出光面中心定位，默认外形用于预留安装空间。");
        }
        _ => {}
    }
}

fn form_inputs(ui: &mut Ui, form: &mut Form, read: &mut bool) {
    match form {
        Form::Camera(c) => camera_form(ui, c, read),
        Form::Lamp(l) => {
            group(ui, "配光参数");
            name_field(ui, &mut l.name);
            field(ui, "光束全角", &mut l.beam, 1., 179., 0.5, "°");
            field(ui, "光通量", &mut l.lumen, 1., 200000., 10., " lm");
            field(ui, "最大功率", &mut l.watts, 0.1, 5000., 0.5, " W");
            line(ui);
            group(ui, "亮度调节");
            sub(
                ui,
                "添加到布局后，可独立调节每盏灯的亮度，也可同步同名灯组。",
            );
            sub(
                ui,
                "试算采用圆锥光束。实际调光、束角调节能力和水下配光需要按供货资料复核。",
            );
        }
        Form::Robot(v) => {
            group(ui, "机体参数");
            name_field(ui, &mut v.name);
            if !v.asset.starts_with("glb-") {
                let b = pad_row(ui, 35.);
                if let Some(i) = segment(
                    ui,
                    b,
                    "factory-hull",
                    &["标准主壳", "加高主壳"],
                    usize::from(v.asset == "ARV620"),
                ) {
                    v.asset = ["ARV500", "ARV620"][i].into();
                    v.mm[2] = [500., 620.][i];
                }
            } else {
                tag(ui, "已导入 GLB 模型", MINT);
            }
            for (t, x) in ["长度 X", "宽度 Y", "总高 Z"].into_iter().zip(&mut v.mm) {
                field(ui, t, x, 10., 100000., 1., " mm");
            }
            line(ui);
            group(ui, "机体坐标系");
            sub(
                ui,
                "以包围盒中心为原点。X 向前，Y 向左，Z 向上。各轴按输入尺寸缩放。",
            );
            sub(
                ui,
                "导入的 GLB 需内嵌三角网格。源文件以米为单位，X 向前，Y 向上，−Z 向左。",
            );
        }
        Form::None => {}
    }
}

fn preview_angles(c: &Camera, vertical: bool) -> [f32; 2] {
    if c.calibration.is_none() && c.port.is_none() {
        return [c.fov[usize::from(vertical)] * 0.5; 2];
    }
    let mut unit = Unit::new("", "", Pose::default());
    unit.camera = c.clone();
    let o = unit.optic(1.);
    let x = o.center[0] * 2. - 1.;
    let y = 1. - o.center[1] * 2.;
    [-1., 1.].map(|t| {
        let edge = if vertical { o.edge(x, t) } else { o.edge(t, y) };
        o.forward.dot(edge).clamp(-1., 1.).acos().to_degrees()
    })
}

fn optical_drawing(ui: &mut Ui, r: Rect, form: &Form, axis: &mut usize, distance: &mut f32) {
    let p = ui.painter().with_clip_rect(r);
    p.rect_filled(r, 7, BAR);
    let (label, angles, color) = match form {
        Form::Camera(c) => {
            let s = rect(r.right() - 150., r.top() + 9., 140., 31.);
            if let Some(k) = segment(ui, s, "lens-drawing", &["水平", "垂直"], *axis) {
                *axis = k;
            }
            ("水下视场", preview_angles(c, *axis == 1), BLUE)
        }
        Form::Lamp(l) => ("光束截面", [l.beam * 0.5; 2], AMBER),
        _ => return,
    };
    strong(
        &p,
        r.min + vec2(14., 24.),
        Align2::LEFT_CENTER,
        label,
        14.,
        TEXT,
    );
    let g = rect(
        r.left() + 12.,
        r.top() + 42.,
        r.width() - 24.,
        r.height() - 94.,
    );
    let c = pos2(g.left() + g.width() * 0.24, g.center().y);
    let radius = (g.height() * 0.44 / angles[0].max(angles[1]).to_radians().sin().max(0.01))
        .min(g.width() * 0.76 - 34.);
    for k in 1..=4 {
        let v = radius * (k as f32 * 0.25);
        let path = (0..=48)
            .map(|j| c + Vec2::angled((j as f32 / 48. - 0.5) * std::f32::consts::PI) * v)
            .collect();
        p.with_clip_rect(g).add(Shape::line(
            path,
            Stroke::new(1_f32, EDGE.gamma_multiply(0.8)),
        ));
    }
    let polar =
        |t: f32| c + Vec2::angled((angles[0] * t - angles[1] * (1. - t)).to_radians()) * radius;
    let mut outline = vec![c];
    for k in 0..=48 {
        outline.push(polar(k as f32 / 48.));
    }
    p.add(Shape::convex_polygon(
        outline,
        color.gamma_multiply(0.16),
        Stroke::new(1.4_f32, color),
    ));
    for a in [polar(0.), polar(1.)] {
        p.circle_filled(a, 2.8, color);
    }
    for line in Shape::dashed_line(&[c, pos2(g.right(), c.y)], Stroke::new(1_f32, DIM), 5., 5.) {
        p.add(line);
    }
    let body = rect(c.x - 48., c.y - 12., 42., 24.);
    p.rect_filled(body, 4, rgb(0x354659));
    p.rect_stroke(body, 4, Stroke::new(1_f32, SUB), StrokeKind::Inside);
    p.rect_filled(rect(c.x - 12., c.y - 14., 10., 28.), 2, rgb(0x677b90));
    p.rect_filled(rect(c.x - 4., c.y - 10., 4., 20.), 1, color);
    p.vline(body.left() + 8., body.y_range(), Stroke::new(2_f32, DIM));
    let at = pos2((c.x + radius + 41.).min(g.right() - 28.), c.y);
    p.rect_filled(Rect::from_center_size(at, vec2(60., 24.)), 3, BAR);
    strong(
        &p,
        at,
        Align2::CENTER_CENTER,
        format!("{:.1}°", angles[0] + angles[1]),
        14.,
        color,
    );
    let row = rect(r.left() + 12., r.bottom() - 42., r.width() - 24., 31.);
    txt(
        &p,
        row.left_center(),
        Align2::LEFT_CENTER,
        "轴向距离",
        12.,
        SUB,
    );
    ui.put(
        rect(row.left() + 57., row.top(), 83., 31.),
        DragValue::new(distance)
            .range(0.1..=50.)
            .speed(0.05)
            .fixed_decimals(1)
            .suffix(" m"),
    );
    let width = *distance * (angles[0].to_radians().tan() + angles[1].to_radians().tan());
    let t = if angles.iter().any(|a| *a >= 89.99) {
        "截面超出平面".to_string()
    } else {
        format!(
            "理论{}  {:.2} m",
            if matches!(form, Form::Lamp(_)) {
                "直径"
            } else if *axis == 0 {
                "宽度"
            } else {
                "高度"
            },
            width
        )
    };
    txt(&p, row.right_center(), Align2::RIGHT_CENTER, t, 12.5, color);
    ui.interact(g, ui.id().with("projection-caveat"), Sense::hover())
        .on_hover_text(
            "由截面视角与轴向距离换算。示意图不按器件尺寸绘制，未计入遮挡、水体衰减与照度。",
        );
}

fn instances(k: usize, name: &str, plan: &Plan) -> usize {
    if k == 1 {
        plan.units.iter().filter(|c| c.camera.name == name).count()
    } else {
        plan.lamps.iter().filter(|c| c.light.name == name).count()
    }
}
impl Studio {
    pub(crate) fn catalog(&mut self, k: usize) {
        self.switch(Page::Devices);
        if k != self.category || self.draft.form == Form::None {
            let l = &self.state.library;
            let n = [l.robots.len(), l.cameras.len(), l.lights.len()][k];
            self.choose_draft(k, (n != 0).then_some(0));
        }
    }
    fn uses(&mut self, ui: &mut Ui, r: Rect, k: usize) {
        let p = ui.painter().clone();
        divider(&p, r);
        let name = form_name(&self.draft.form);
        let mut targets = vec![];
        for (i, pr) in self.state.projects.iter().enumerate() {
            for (j, plan) in pr.plans.iter().enumerate() {
                let count = if k == 0 {
                    usize::from(pr.robot.name == name)
                } else {
                    instances(k, name, plan)
                };
                let lens = k == 1 && name == plan.scenario.camera;
                if count > 0 || lens {
                    let desc = if k == 0 {
                        "机体".to_owned()
                    } else if count == 0 {
                        "分析镜头".to_owned()
                    } else if k == 1 {
                        format!("{} 台", count)
                    } else {
                        format!("{} 盏", count)
                    };
                    targets.push((i, j, desc));
                }
            }
        }
        strong(
            &p,
            r.min + vec2(0., 24.),
            Align2::LEFT_CENTER,
            "引用此型号",
            14.,
            TEXT,
        );
        txt(
            &p,
            r.right_top() + vec2(0., 24.),
            Align2::RIGHT_CENTER,
            format!("{} 个方案", targets.len()),
            12.5,
            SUB,
        );
        let b = rect(r.left(), r.top() + 48., r.width(), r.height() - 48.);
        if targets.is_empty() {
            txt(&p, b.min, Align2::LEFT_TOP, "当前没有同名设备", 13., DIM);
            return;
        }
        let mut list = child(ui, b, "references");
        let mut goto = None;
        let lock = self.flow.before_library == Page::Setup;
        list.spacing_mut().item_spacing.y = 2.;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("use", k, self.draft.at))
            .show(&mut list, |ui| {
                for (i, j, count) in targets {
                    let project = &self.state.projects[i];
                    let title = format!("{}  /  {}", project.name, project.plans[j].name);
                    let row = pad_row(ui, 34.);
                    let p = ui.painter().clone();
                    let hot = if lock {
                        false
                    } else {
                        let a = hit(ui, row, ("usage", i, j))
                            .on_hover_text(format!("{}\n打开对应布局", title));
                        if a.clicked() {
                            goto = Some((i, j));
                        }
                        a.hovered()
                    };
                    if hot {
                        p.rect_filled(row, 5, RAISED);
                    }
                    let col = if hot { BLUE } else { SUB };
                    icon(
                        &p,
                        row.left_center() + vec2(11., 0.),
                        Icon::Folder,
                        15.,
                        col,
                    );
                    fit_text(
                        &p,
                        rect(row.left() + 28., row.top(), row.width() - 95., 34.),
                        title,
                        FontId::proportional(12.5),
                        col,
                    );
                    txt(
                        &p,
                        row.right_center() - vec2(4., 0.),
                        Align2::RIGHT_CENTER,
                        count,
                        12.,
                        col,
                    );
                }
            });
        if let Some((i, j)) = goto {
            self.device_action(crate::library::DeviceAction::Inspect(i, j));
        }
    }
    fn catalog_list(&mut self, ui: &mut Ui, r: Rect, k: usize, rows: &[(String, String, String)]) {
        let p = ui.painter().clone();
        plate(&p, r, PANEL);
        let x = r.left() + 15.;
        let y = r.top() + 14.;
        let w = r.width() - 30.;
        strong(
            &p,
            pos2(x, y + 16.),
            Align2::LEFT_CENTER,
            "设备库",
            17.,
            TEXT,
        );
        if command(
            ui,
            rect(x + w - 100., y, 100., 32.),
            "create-device",
            Some(Icon::Plus),
            "新建型号",
            Tone::Secondary,
        )
        .clicked()
        {
            self.choose_draft(k, None);
        }
        let bar = rect(x, y + 47., w, 37.);
        if let Some(i) = segment(
            ui,
            bar,
            "device-types",
            &["水下机器人", "相机", "补光灯"],
            k,
        ) && i != k
        {
            self.catalog(i);
            return;
        }
        let filter = rect(x, y + 96., w, 34.);
        let has_filter = !self.draft.search.is_empty();
        p.rect_filled(filter, 6, BG);
        p.rect_stroke(filter, 6, Stroke::new(1_f32, EDGE), StrokeKind::Inside);
        icon(
            &p,
            filter.left_center() + vec2(17., 0.),
            Icon::Search,
            16.,
            DIM,
        );
        let mut search = child(
            ui,
            rect(filter.left() + 33., filter.top() + 5., w - 73., 27.),
            "filter-devices",
        );
        search.add(
            TextEdit::singleline(&mut self.draft.search)
                .frame(false)
                .hint_text("搜索型号或参数")
                .desired_width(w - 73.),
        );
        if has_filter
            && command(
                ui,
                rect(filter.right() - 32., filter.top() + 2., 29., 29.),
                "clear-filter",
                Some(Icon::Close),
                "",
                Tone::Quiet,
            )
            .clicked()
        {
            self.draft.search.clear();
        }
        let footer = rect(
            x,
            r.bottom() - (r.height() * 0.28).clamp(160., 238.),
            w,
            (r.height() * 0.28).clamp(160., 238.) - 15.,
        );
        let mut top = filter.bottom() + 12.;
        if k == 0 {
            if command(
                ui,
                rect(x, top, w, 32.),
                "import-glb",
                Some(Icon::Import),
                "导入机体模型  GLB",
                Tone::Secondary,
            )
            .clicked()
            {
                if self.model_pending() && !rows.is_empty() {
                    self.warn("请先保存当前型号或撤回草稿");
                } else {
                    self.add_model();
                }
            }
            top += 44.;
        }
        let mut body = child(
            ui,
            rect(x, top, w, footer.top() - top - 13.),
            "library-list",
        );
        body.spacing_mut().item_spacing.y = 6.;
        let query = self.draft.search.trim().to_lowercase();
        let mut choice = None;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("device-index", k, &query))
            .show(&mut body, |ui| {
                let mut shown = 0;
                for (i, (name, desc, kind)) in rows.iter().enumerate() {
                    if !format!("{name} {desc} {kind}")
                        .to_lowercase()
                        .contains(&query)
                    {
                        continue;
                    }
                    shown += 1;
                    let b = pad_row(ui, 76.);
                    let on = self.draft.at == Some(i);
                    let a = hit(ui, b, ("template", k, i))
                        .on_hover_text(format!("{name}   ·   {kind}\n{desc}"));
                    let p = ui.painter();
                    p.rect_filled(
                        b,
                        6,
                        if on {
                            BLUE_BG
                        } else if a.hovered() {
                            HOVER
                        } else {
                            BAR
                        },
                    );
                    if on {
                        p.rect_stroke(b, 6, Stroke::new(1_f32, rgb(0x4577af)), StrokeKind::Inside);
                    }
                    let c = if on { BLUE } else { SUB };
                    icon(
                        p,
                        b.min + vec2(22., 25.),
                        [Icon::Layout, Icon::Camera, Icon::Light][k],
                        18.,
                        c,
                    );
                    fit_text(
                        p,
                        rect(b.left() + 42., b.top() + 10., b.width() - 52., 29.),
                        name,
                        heavy(13.5),
                        if on { BLUE } else { TEXT },
                    );
                    fit_text(
                        p,
                        rect(b.left() + 12., b.top() + 39., b.width() - 25., 27.),
                        desc,
                        FontId::proportional(12.),
                        SUB,
                    );
                    if a.clicked() && !on {
                        choice = Some(i)
                    }
                }
                if shown == 0 {
                    sub(ui, "没有匹配的型号");
                }
            });
        if let Some(i) = choice {
            self.choose_draft(k, Some(i));
        }
        self.uses(ui, footer, k);
    }
    fn template_apply(&mut self) {
        let batch = self.draft.batch;
        if self.model_pending() && !self.save_model() {
            return;
        }
        self.draft.batch = batch;
        if self.flow.before_library != Page::Setup {
            self.apply_draft();
            return;
        }
        if let Some(w) = &mut self.flow.setup {
            match &self.draft.form {
                Form::Camera(c) => {
                    if c.zoom && w.purpose != Purpose::Settings {
                        w.primary = Some(c.clone());
                    } else {
                        w.lens = c.clone();
                    }
                    w.step = if w.purpose == Purpose::Settings { 2 } else { 1 };
                }
                Form::Lamp(l) if w.purpose != Purpose::Settings => {
                    w.lamp = Some(l.clone());
                    w.step = 1;
                }
                Form::Robot(r) if w.purpose == Purpose::Project => {
                    w.robot = r.clone();
                    w.step = 0;
                }
                _ => {
                    self.warn("配置已有方案时可更换分析用相机，其他设备请在布局中调整。");
                    return;
                }
            }
            self.view.editor = crate::wizard::setup_orbit(w);
        }
        self.switch(Page::Setup);
    }
    fn catalog_footer(&mut self, ui: &mut Ui, r: Rect, k: usize) {
        let p = ui.painter().clone();
        divider(&p, r);
        let x = r.left() + 20.;
        let y = r.center().y;
        let end = r.right() - 19.;
        let setup = self.flow.before_library == Page::Setup;
        let draft = self.model_pending();
        let pr = self.state.project();
        let mut left = end;
        if !setup && k != 0 && pr.selection().is_some() {
            txt(
                &p,
                pos2(x, y),
                Align2::LEFT_CENTER,
                "当前正在预览候选，采用后可添加设备。",
                13.,
                SUB,
            );
            if command(
                ui,
                rect(end - 146., y - 17., 146., 34.),
                "go-accept",
                Some(Icon::Back),
                "返回查看候选",
                Tone::Secondary,
            )
            .clicked()
            {
                self.switch(Page::Layout);
            }
            return;
        }
        let label = if setup {
            match &self.draft.form {
                Form::Robot(_) => "选择此机体",
                Form::Camera(c)
                    if c.zoom
                        && self
                            .flow
                            .setup
                            .as_ref()
                            .is_some_and(|w| w.purpose != Purpose::Settings) =>
                {
                    "用作主视相机"
                }
                Form::Camera(_) => "用作环视相机",
                _ => "选择此灯具",
            }
        } else if k == 0 {
            "复制工程并更换机体"
        } else {
            "添加到布局"
        };
        let label = if draft {
            format!("保存并{label}")
        } else {
            label.to_owned()
        };
        let width = (label.chars().count() as f32 * 14. + 44.).max(141.);
        left -= width;
        let b = rect(left, y - 18., width, 36.);
        let use_template = command(
            ui,
            b,
            "apply",
            Some(if setup { Icon::Check } else { Icon::Plus }),
            &label,
            Tone::Secondary,
        )
        .clicked();
        let mut update = false;
        if !setup && k != 0 {
            let n = instances(k, form_name(&self.draft.form), pr.plan());
            left -= 82.;
            let mut batch = child(ui, rect(left, y - 16., 78., 33.), "batch");
            batch.add_sized(
                [72., 32.],
                DragValue::new(&mut self.draft.batch)
                    .suffix(if k == 1 { " 台" } else { " 盏" })
                    .range(1..=32),
            );
            if n > 0 {
                left -= 146.;
                update = command(
                    ui,
                    rect(left, y - 17., 134., 34.),
                    "update",
                    None,
                    &format!("更新同型号  × {n}"),
                    Tone::Secondary,
                )
                .on_hover_text("把此处的型号参数复制到当前布局中的同名设备，保留安装位置")
                .clicked();
            }
        }
        if setup {
            fit_text(
                &p,
                rect(x, y - 12., left - x - 8., 24.),
                "返回后将继续配置工程",
                FontId::proportional(13.),
                SUB,
            );
        } else {
            fit_text(
                &p,
                rect(x, y - 23., left - x - 8., 23.),
                format!("{}   /   {}", pr.name, pr.base().name),
                heavy(13.5),
                TEXT,
            );
            fit_text(
                &p,
                rect(x, y + 1., left - x - 8., 23.),
                "仅保存型号不会更改已安装的设备",
                FontId::proportional(12.5),
                DIM,
            );
        }
        if update {
            if !self.model_pending() || self.save_model() {
                self.update_instances();
                self.note("当前布局中的同名设备已更新");
            }
        } else if use_template {
            self.template_apply();
        }
    }
    pub fn library(&mut self, ui: &mut Ui, r: Rect) {
        let k = self.category;
        let lib = &self.state.library;
        let rows: Vec<_> = match k {
            0 => lib
                .robots
                .iter()
                .map(|a| {
                    (
                        a.name.clone(),
                        format!("{:.0} × {:.0} × {:.0} mm", a.mm[0], a.mm[1], a.mm[2]),
                        if a.asset.starts_with("glb-") {
                            "导入模型"
                        } else {
                            "参数化简模"
                        }
                        .into(),
                    )
                })
                .collect(),
            1 => lib
                .cameras
                .iter()
                .map(|a| {
                    (
                        a.name.clone(),
                        format!(
                            "{:.1}° × {:.1}°    /    {} × {}    {} fps",
                            a.water_fov()[0],
                            a.water_fov()[1],
                            a.width,
                            a.height,
                            a.fps
                        ),
                        if a.calibration.is_some() {
                            "已标定"
                        } else if a.zoom {
                            "变焦"
                        } else {
                            "定焦"
                        }
                        .into(),
                    )
                })
                .collect(),
            _ => lib
                .lights
                .iter()
                .map(|a| {
                    (
                        a.name.clone(),
                        format!("{} lm    /    {} W    /    {}°", a.lumen, a.watts, a.beam),
                        format!("{} m", a.depth),
                    )
                })
                .collect(),
        };
        if matches!(self.draft.form, Form::None)
            || k != match &self.draft.form {
                Form::Robot(_) => 0,
                Form::Camera(_) => 1,
                _ => 2,
            }
            || self.draft.at.is_some_and(|i| i >= rows.len())
        {
            self.set_draft(k, (!rows.is_empty()).then_some(0));
        }

        let wide = r.width() > 1200.;
        let width = (r.width() * 0.266).clamp(310., 410.);
        let left = rect(r.left(), r.top(), width, r.height());
        let right = rect(
            left.right() + 12.,
            r.top(),
            r.width() - width - 12.,
            r.height(),
        );
        self.catalog_list(ui, left, k, &rows);
        if self.category != k || self.page != Page::Devices {
            return;
        }
        let p = ui.painter().clone();
        plate(&p, right, PANEL);
        let top = right.top() + 33.;
        let x = right.left() + 20.;
        let edit = self.model_pending();
        let mut end = right.right() - 17.;
        let save = command(
            ui,
            rect(end - 110., top - 17., 110., 34.),
            "save-template",
            Some(Icon::Save),
            "保存型号",
            Tone::Primary,
        )
        .clicked();
        end -= 117.;
        let duplicate = command(
            ui,
            rect(end - 87., top - 17., 87., 34.),
            "duplicate",
            Some(Icon::Copy),
            "复制",
            Tone::Secondary,
        )
        .clicked();
        end -= 93.;
        if let Some(i) = self.draft.at {
            if command(
                ui,
                rect(end - 35., top - 17., 35., 34.),
                "remove",
                Some(Icon::Trash),
                "",
                Tone::Danger,
            )
            .on_hover_text("从设备库移除型号")
            .clicked()
            {
                self.ask = Some(Confirm::DeleteDevice(k, i));
            }
            end -= 40.;
        }
        if edit {
            if command(
                ui,
                rect(end - 40., top - 17., 36., 34.),
                "discard",
                Some(Icon::Reset),
                "",
                Tone::Quiet,
            )
            .on_hover_text("撤回未保存的修改")
            .clicked()
            {
                self.set_draft(k, self.draft.at.or((!rows.is_empty()).then_some(0)));
            }
            end -= 42.;
        }
        let tag = if edit {
            "未保存"
        } else if let Some(i) = self.draft.at {
            &rows[i].2
        } else {
            "新型号"
        };
        let label_w = tag.chars().count() as f32 * 13. + 18.;
        badge(&p, pos2(x, top), tag, if edit { AMBER } else { BLUE });
        fit_text(
            &p,
            rect(x + label_w + 8., top - 17., end - x - label_w - 22., 34.),
            form_name(&self.draft.form),
            heavy(if wide { 18. } else { 15. }),
            TEXT,
        );
        divider(&p, rect(right.left(), right.top() + 66., right.width(), 1.));
        let footer = rect(right.left(), right.bottom() - 78., right.width(), 78.);
        let b = Rect::from_min_max(
            right.min + vec2(20., 85.),
            footer.right_top() - vec2(20., 15.),
        );
        let space = if wide { 25. } else { 17. };
        let split = b.left() + b.width() * if k == 0 { 0.43 } else { 0.5 };
        let fit = rect(b.left(), b.top(), split - b.left() - space, b.height());
        let side = rect(
            split + space,
            b.top(),
            b.right() - split - space,
            b.height(),
        );
        separator(&p, split, b.center().y, b.height());
        let mut input = child(ui, fit, "template-input");
        let before = self.draft.form.clone();
        let mut read = false;
        input.spacing_mut().item_spacing.y = if b.height() > 580. { 10. } else { 7. };
        ScrollArea::vertical()
            .id_salt(("template", k, self.draft.at))
            .auto_shrink([false, false])
            .show(&mut input, |ui| {
                form_inputs(ui, &mut self.draft.form, &mut read)
            });
        if read
            && let Form::Camera(c) = &mut self.draft.form
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("水下标定或控制点", &["json", "csv"])
                .pick_file()
        {
            let load =
                || -> anyhow::Result<(Calibration, Option<crate::calibration::Residuals>)> {
                    let data = crate::store::read_limited(&path)?;
                    if path
                        .extension()
                        .is_some_and(|p| p.eq_ignore_ascii_case("csv"))
                    {
                        let (k, stats) = crate::calibration::from_csv(&data, c.width, c.height)?;
                        return Ok((k, Some(stats)));
                    }
                    let value: Calibration = serde_json::from_slice(&data)?;
                    value.validate(c.width, c.height)?;
                    let report: serde_json::Value = serde_json::from_slice(&data)?;
                    let stats = report
                        .get("residuals")
                        .map(|x| serde_json::from_value(x.clone()))
                        .transpose()?;
                    Ok((value, stats))
                };
            match load() {
                Ok((value, stats)) => {
                    c.calibration = Some(value);
                    c.residuals = stats;
                    c.port = None;
                    self.notice = Some((
                        "已读入内参，请保存型号或应用到实例".into(),
                        std::time::Instant::now(),
                        false,
                    ));
                }
                Err(e) => {
                    self.notice =
                        Some((format!("内参未载入 · {e}"), std::time::Instant::now(), true))
                }
            }
        }
        if let Form::Robot(rob) = &self.draft.form {
            let b = rect(
                side.left(),
                side.top(),
                side.width(),
                (side.height() - 116.).min(side.width() * 0.91),
            );
            p.rect_filled(b, 6, BAR);
            if self.gpu.last_robot == *rob {
                let fit = image_rect(b, self.gpu.cad.aspect());
                let zoom = (b.height() / fit.height()).min(1.17);
                pic(
                    &p.with_clip_rect(b),
                    Rect::from_center_size(fit.center(), fit.size() * zoom),
                    self.gpu.cad.ids[0],
                );
            } else {
                txt(
                    &p,
                    b.center(),
                    Align2::CENTER_CENTER,
                    "正在更新几何模型",
                    14.,
                    SUB,
                );
            }
            let v = b.bottom() + 26.;
            strong(
                &p,
                pos2(b.left(), v),
                Align2::LEFT_CENTER,
                "外形尺寸",
                14.,
                TEXT,
            );
            for (i, key) in ["长", "宽", "高"].into_iter().enumerate() {
                let x = side.left() + side.width() * i as f32 / 3.;
                txt(&p, pos2(x, v + 30.), Align2::LEFT_CENTER, key, 12., DIM);
                mono(
                    &p,
                    pos2(x, v + 55.),
                    Align2::LEFT_CENTER,
                    format!("{:.0} mm", rob.mm[i]),
                    13.,
                    TEXT,
                );
            }
        } else {
            let mut specs = child(ui, side, "specs");
            specs.spacing_mut().item_spacing.y = input.spacing().item_spacing.y;
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .id_salt(("phys", k, self.draft.at))
                .show(&mut specs, |ui| {
                    let b = pad_row(ui, (side.height() - 286.).clamp(208., 348.));
                    optical_drawing(
                        ui,
                        b,
                        &self.draft.form,
                        &mut self.draft.axis,
                        &mut self.draft.range,
                    );
                    ui.add_space(6.);
                    physical(ui, &mut self.draft.form);
                });
        }
        if self.draft.form != before {
            self.dirty = true;
        }
        if save && self.save_model() {
            self.save_data(false);
        }
        if duplicate {
            self.draft.at = None;
            let name = form_name(&self.draft.form).to_string();
            let mut value = format!("{name} 副本");
            let mut index = 2;
            while rows.iter().any(|row| row.0 == value) {
                value = format!("{name} 副本 {index}");
                index += 1;
            }
            match &mut self.draft.form {
                Form::Robot(v) => v.name = value,
                Form::Camera(v) => v.name = value,
                Form::Lamp(v) => v.name = value,
                Form::None => {}
            }
        }
        self.catalog_footer(ui, footer, k);
    }
}
