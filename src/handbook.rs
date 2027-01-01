//! Focused, offline guide. The system tab describes the actual installation.
use crate::{app::*, gpu::QUALITY, store::data_dir, theme::*};
use egui::*;
const TOPICS: [&str; 5] = ["快速上手", "分析与布置", "视频与录制", "快捷键", "本机环境"];
const START: [(&str, &str); 4] = [
    (
        "新建工程或打开示例",
        "在工程中心选择机体和相机，再选覆盖任务。可选独立主视与补光灯。打开示例可直接比较已经算过的机位。",
    ),
    (
        "设定约束并分析",
        "指定允许安装的面、安装深度、台数上限与近场盲区要求。点“创建并分析”，候选列表、安装图和预览会一起更新。",
    ),
    (
        "从机位检查到成像",
        "选择候选后单击编号看位置、朝向和原图。点“巡检预演”，再点下方画面进入仿真。通过“定位机位”回到模型。",
    ),
    (
        "采用、归档和导出",
        "采用时创建可编辑副本。工程中心可导出 Word 报告。“历史与备份”可命名版本，整库备份包含当前工程和设备库。录像与轨迹另存。",
    ),
];
const DESIGN: [(&str, &str); 4] = [
    (
        "目标通过与近场盲区",
        "最少台数只针对指定采样点和当前候选集合。目标面全部可见时，贴近机壳的水体仍可能有盲点。推荐行还会检查你设置的近场与设备约束。",
    ),
    (
        "复核薄弱位置",
        "点右侧“复核”查看距壳分层、单路断流与重叠矩阵。点“对比方案”看共同水体上的新增和失去区域。双击样点可追查是哪一路看到它。",
    ),
    (
        "修改安装位置",
        "在可编辑布局拖动编号沿机壳移动，按住 Shift 自由移动。精密布置支持四视图、剖切、量距、阵列和禁装区。虚线表示设备被机身挡住。",
    ),
    (
        "补光与装配",
        "打开“补光设计”估算照度和优化灯位。可见且光达只要求几何通视。实际照度、支架、走线和光心以实测为准。",
    ),
];
const MEDIA: [(&str, &str); 4] = [
    (
        "离线体验十路画面",
        "在仿真验证中点“录制”，选“回放 10 路示例”。拖动进度条定位，暂停后可逐帧查看。可用碗面、鸟瞰、环带和球面重新拼接。",
    ),
    (
        "接入本机文件或 RTSP",
        "点“视频源”。同名文件优先按编号分配，未命名的文件依次填入。可设时间偏移与灰度遮罩。网络实况与文件分开使用，网络地址仅留在本次会话。",
    ),
    (
        "查看输入和拼接质量",
        "在“通道状态”悬停查看单路缺失，导出复测记录。组时间允许偏差可设为 ±1 至 ±20 ms，曝光同步需另验。点“拼接质量”查看重叠色差与错位。",
    ),
    (
        "录制与回放",
        "选择输出频率与路径，按当前画质保存逐路原图和融合图。回放打开 recording.uwrec，移动录像时请保留整个目录。仿真深度画面另存于 fusion 文件夹。",
    ),
];
fn topic(ui: &mut Ui, steps: &[(&str, &str)]) {
    for (i, &(label, body)) in steps.iter().enumerate() {
        if i > 0 {
            ui.add_space(10.);
        }
        ui.horizontal_top(|ui| {
            ui.add_space(1.);
            let (r, _) = ui.allocate_exact_size(vec2(34., 27.), Sense::hover());
            ui.painter().rect_filled(r, 5, BLUE_BG);
            strong(
                ui.painter(),
                r.center(),
                Align2::CENTER_CENTER,
                format!("{:02}", i + 1),
                13.,
                BLUE,
            );
            ui.add_space(4.);
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 12.).max(220.));
                ui.spacing_mut().item_spacing.y = 4.;
                title(ui, label);
                ui.add(Label::new(RichText::new(body).size(14.).color(SUB)).wrap());
            });
        });
    }
}
fn keys(ui: &mut Ui) {
    let rows = [
        ("Ctrl + N / O", "新建工程 · 导入工程"),
        ("Ctrl + 1 / 2 / 3", "安装布局 · 仿真验证 · 分析详情"),
        ("Ctrl + S / Z / Y", "保存 · 撤销 · 重做"),
        ("F / B", "布局中定位选中设备 · 切换近场盲区"),
        ("W / S · A / D", "前进、后退 · 向左、向右平移"),
        ("Q / E · R / F", "左转、右转 · 上浮、下潜"),
        ("↑ ↓ · ← →", "抬头、低头 · 左右横滚"),
        ("空格 / Esc", "播放或暂停 · 退出定位或放大"),
        ("拖动 / 滚轮", "旋转观察视角 · 缩放距离"),
        ("单击 / 双击视频", "替换左侧画面 · 放大或还原"),
        ("右键点融合图", "暂停并在原图定位，点来源编号切换"),
        ("F8", "保存同步原图、融合图与工程包"),
    ];
    egui::Grid::new("help-keys")
        .num_columns(2)
        .spacing([40., 9.])
        .show(ui, |ui| {
            for (k, v) in rows {
                tag(ui, k, BLUE);
                ui.label(v);
                ui.end_row();
            }
        });
}
fn system(ui: &mut Ui, app: &Studio) {
    let (label, w, h, hz) = QUALITY[app.quality];
    let folder = data_dir();
    let location = folder.display().to_string();
    let setup = crate::decoder::ffmpeg().ok();
    let decoder = setup
        .as_deref()
        .map(|v| v.display().to_string())
        .unwrap_or_else(|| "未找到 FFmpeg".into());
    let components =
        crate::media_ui::demo_directory().is_some_and(|p| p.join("take/recording.uwrec").is_file());
    for (label, value) in [
        ("图形设备", app.board.as_str()),
        (
            "当前画质",
            &format!("{label}    {w} × {h}    /    {hz} fps"),
        ),
        (
            "随包录像",
            if components {
                "已找到离线示例"
            } else {
                "缺少 examples/videos/take"
            },
        ),
        ("视频解码", &decoder),
        ("数据目录", &location),
    ] {
        ui.horizontal_top(|ui| {
            ui.add_sized(vec2(84., 22.), Label::new(RichText::new(label).color(DIM)));
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 14.).max(214.));
                ui.add(Label::new(RichText::new(value).color(TEXT).size(14.)).wrap());
            });
        });
        ui.add_space(3.);
    }
    line(ui);
    sub(
        ui,
        "外部视频需要带 showinfo 滤镜的 FFmpeg。可将 ffmpeg.exe 放在程序旁的 tools 目录，或设置 UW_VISION_FFMPEG。设备是否支持硬解码以通道状态为准。",
    );
    sub(
        ui,
        "仿真和随包录像可直接使用。换电脑前请在工程中心导出备份，另行保存轨迹和录像。",
    );
    ui.horizontal(|ui| {
        if chip(ui, "复制数据目录", false).clicked() {
            ui.ctx().copy_text(location);
        }
        if chip(ui, "复制运行信息", false)
            .on_hover_text("仅含版本、显卡、画质与解码程序检测状态")
            .clicked()
        {
            ui.ctx().copy_text(format!(
                "UW Vision Studio {}\n{}\n{} × {} / {} fps\nFFmpeg {}",
                env!("CARGO_PKG_VERSION"),
                app.board,
                w,
                h,
                hz,
                if setup.is_some() {
                    "已找到"
                } else {
                    "未找到"
                }
            ));
        }
    });
}
impl Studio {
    pub(crate) fn help_dialog(&mut self, ctx: &Context) {
        let id = Id::new("guide-selected");
        let mut which = ctx
            .data_mut(|d| d.get_temp::<usize>(id))
            .unwrap_or(0)
            .min(TOPICS.len() - 1);
        let w = 636.;
        let h = (ctx.content_rect().height() - 104.).clamp(398., 496.);
        let mut close = false;
        let m = Modal::new(Id::new("handbook"))
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(21.)
                    .corner_radius(10.)
                    .stroke(Stroke::new(1_f32, EDGE)),
            )
            .show(ctx, |ui| {
                ui.set_min_size(vec2(w, h));
                ui.set_max_width(w);
                let p = ui.painter().clone();
                let r = ui.max_rect();
                let x = r.left();
                let y = r.top();
                strong(
                    &p,
                    pos2(x, y + 16.),
                    Align2::LEFT_CENTER,
                    "操作指南",
                    19.,
                    TEXT,
                );
                txt(
                    &p,
                    pos2(x + 104., y + 16.),
                    Align2::LEFT_CENTER,
                    format!("UW Vision Studio    {}", env!("CARGO_PKG_VERSION")),
                    13.,
                    SUB,
                );
                if command(
                    ui,
                    rect(x + w - 32., y, 32., 32.),
                    "guide-close",
                    Some(Icon::Close),
                    "",
                    Tone::Quiet,
                )
                .clicked()
                {
                    close = true;
                }
                if let Some(i) = segment(
                    ui,
                    rect(x, y + 48., w, 38.),
                    "guide-section",
                    &TOPICS,
                    which,
                ) {
                    which = i;
                    ctx.data_mut(|d| d.insert_temp(id, i));
                }
                let mut body = child(ui, rect(x, y + 105., w, h - 107.), "guide-body");
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .id_salt(("guide-scroll", which))
                    .show(&mut body, |ui| match which {
                        1 => topic(ui, &DESIGN),
                        2 => topic(ui, &MEDIA),
                        3 => keys(ui),
                        4 => system(ui, self),
                        _ => topic(ui, &START),
                    });
            });
        if close || m.should_close() {
            self.help = false;
        }
    }
}
