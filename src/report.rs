//! Single-file review sheets with real GPU views, surface maps and physical coordinates.
//! Everything, including image data, remains local and works offline.
use crate::{
    analysis::{self, Report, Settings, Surface},
    analysis_ui::{color, coverage_label, per},
    gpu::{Gpu, Images, Inputs, Output},
    model::*,
    sim::{Ocean, Orbit, Stitch, Vehicle, View},
    verify,
    workflow::{fit_label, task_name},
};
use anyhow::{Result, ensure};
use bevy_math::Vec3;
use egui::{Pos2, Rect, vec2};
use std::{fmt::Write, fs, path::Path, sync::Arc};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
/// Use data URIs so that saving or forwarding the single HTML preserves the figures.
fn data_url(raw: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(raw.len().div_ceil(3) * 4 + 22);
    out.push_str("data:image/png;base64,");
    for triple in raw.chunks(3) {
        let v =
            triple.iter().fold(0usize, |n, b| (n << 8) + *b as usize) << ((3 - triple.len()) * 8);
        for i in 0..4 {
            out.push(if i <= triple.len() {
                ABC[(v >> (18 - i * 6)) & 63] as char
            } else {
                '='
            });
        }
    }
    out
}
fn encoded(w: u32, h: u32, rgb: &[u8]) -> Result<String> {
    let mut buf = Vec::new();
    let mut enc = png::Encoder::new(&mut buf, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Balanced);
    let mut stream = enc.write_header()?;
    stream.write_image_data(rgb)?;
    stream.finish()?;
    Ok(data_url(&buf))
}
fn capture(g: &Gpu, src: &Images, index: u32, max_width: u32) -> Result<String> {
    let raw = verify::read(&g.d, &g.q, &src.tex, index)?;
    let step = src.w.div_ceil(max_width);
    let w = src.w / step;
    let h = src.h / step;
    let mut pixels = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut rgb = [0u32; 3];
            for dy in 0..step {
                for dx in 0..step {
                    let i = (((y * step + dy) * src.w + x * step + dx) * 4) as usize;
                    for c in 0..3 {
                        rgb[c] += raw[i + c] as u32;
                    }
                }
            }
            pixels.extend(rgb.map(|c| ((c + step * step / 2) / (step * step)) as u8));
        }
    }
    encoded(w, h, &pixels)
}
fn heat(m: &analysis::Map, filter: usize) -> Result<String> {
    let pixels = m
        .pixels
        .iter()
        .flat_map(|&n| {
            color(n, filter).to_array()[..3]
                .try_into()
                .unwrap_or([0u8; 3])
        })
        .collect::<Vec<_>>();
    encoded(m.w as u32, m.h as u32, &pixels)
}
fn percent(n: f64) -> String {
    esc(&per(n))
}
fn figure(url: &str, title: &str) -> String {
    let label = esc(title);
    format!(r#"<figure><img src="{url}" alt="{label}"><figcaption>{label}</figcaption></figure>"#)
}
struct Sheet<'a> {
    project: &'a Project,
    rep: &'a Report,
    s: Settings,
    craft: Vehicle,
    ocean: Ocean,
}
impl<'a> Sheet<'a> {
    fn new(project: &'a Project, rep: &'a Report, s: Settings) -> Self {
        let craft = Vehicle {
            pos: Vec3::Z * s.altitude,
            ..Default::default()
        };
        let ocean = Ocean {
            zoom: s.zoom,
            lights: if s.lamp_on { 1. } else { 0. },
            ..Default::default()
        };
        Self {
            project,
            rep,
            s,
            craft,
            ocean,
        }
    }
    fn render(&self, g: &mut Gpu, view: &View, output: Output) {
        g.render(Inputs {
            project: self.project,
            craft: self.craft,
            time: 0.,
            ocean: self.ocean,
            view,
            output,
        });
    }
    fn drawing(&self, g: &mut Gpu, a: f32, e: f32, lamps: bool, caption: &str) -> Result<String> {
        let (w, h) = if lamps {
            (800., 342.)
        } else if a == -90. {
            (680., 346.)
        } else {
            (860., 373.)
        };
        let r = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
        let ratio = w / h;
        g.cad_aspect = ratio;
        let plan = self.project.plan();
        let zoom = self.s.zoom;
        let size = self.project.robot.scale();
        let mut orbit = Orbit::new(a, e, size.max_element() * 1.15);
        let mut sensors = vec![];
        if lamps {
            for l in &plan.lamps {
                sensors.push((&l.id, l.pose.pos(), true));
            }
        } else {
            for u in &plan.units {
                sensors.push((&u.id, u.optic(zoom).pos, u.main));
            }
        }
        let base = orbit.camera(ratio, 35.);
        // Frame all eight hull corners and the tips of the selected devices, including external mounts.
        let mut pts: Vec<Vec3> = sensors.iter().map(|(_, p, _)| *p).collect();
        for i in 0..8 {
            pts.push(
                Vec3::new(
                    if i & 1 == 0 { 0.5 } else { -0.5 },
                    if i & 2 == 0 { 0.5 } else { -0.5 },
                    if i & 4 == 0 { 0.5 } else { -0.5 },
                ) * size,
            );
        }
        orbit.distance = pts
            .iter()
            .map(|q| {
                let u = base.right.dot(*q).abs() / (base.tan[0] * 0.83);
                let v = base.up.dot(*q).abs() / (base.tan[1] * 0.89);
                u.max(v) - base.forward.dot(*q)
            })
            .fold(0.08, f32::max);
        let view = View {
            editor: orbit,
            ..Default::default()
        };
        self.render(g, &view, Output::Layout);
        let url = capture(g, &g.cad, 0, 1160)?;
        let eye = g.last_editor;
        let mut svg = format!(
            r#"<figure><svg role="img" aria-label="{}" viewBox="0 0 {w} {h}" xmlns="http://www.w3.org/2000/svg"><image href="{url}" preserveAspectRatio="none" width="{w}" height="{h}"/>"#,
            esc(caption)
        );
        let mut labels = String::new();
        let mut used = Vec::new();
        let mut points = sensors
            .into_iter()
            .filter_map(|(id, p, warm)| {
                let at = crate::editor::projected(eye, r, p)?;
                Some((at, id, warm, self.rep.rig.hull.blocks(eye.pos, p)))
            })
            .collect::<Vec<_>>();
        points.sort_by_key(|v| v.3);
        let anchors = points.iter().map(|v| v.0).collect::<Vec<_>>();
        for (at, id, warm, behind) in points {
            let color = if warm {
                "#ffca66"
            } else if behind {
                "#b9cbe3"
            } else {
                "#e8f7ff"
            };
            let dash = if behind {
                "stroke-dasharray=\"5 4\""
            } else {
                ""
            };
            let size = if a == -90. {
                vec2(60., 30.)
            } else {
                vec2(48., 24.)
            };
            let area = crate::editor::label_box(at, r.shrink(8.), &anchors, &used, size);
            used.push(area);
            let (x, y) = (at.x, at.y);
            let (cx, cy) = (area.center().x, area.center().y);
            write!(
                svg,
                r##"<path d="M{x},{y} L{cx},{cy}" stroke="#101c2b" stroke-width="3.4" {dash}/><path d="M{x},{y} L{cx},{cy}" stroke="{color}" stroke-width="1.6" {dash}/><circle cx="{x}" cy="{y}" fill="{color}" r="4" stroke="#122334" stroke-width="2"/>"##
            )?;
            write!(
                labels,
                r##"<rect x="{}" y="{}" width="{}" height="{}" rx="4" fill="#101c2b" stroke="{color}"/><text fill="{color}" x="{cx}" y="{cy}" font-family="Consolas,monospace" font-size="{}" font-weight="bold" text-anchor="middle" dominant-baseline="central">{}</text>"##,
                area.left(),
                area.top(),
                area.width(),
                area.height(),
                if a == -90. { 20 } else { 15 },
                esc(&crate::app::short(id, 5))
            )?;
        }
        svg.push_str(&labels);
        write!(
            svg,
            "</svg><figcaption>{}</figcaption></figure>",
            esc(caption)
        )?;
        Ok(svg)
    }
    fn metric(out: &mut String, label: &str, value: &str) -> Result<()> {
        write!(
            out,
            "<dl><dt>{}</dt><dd>{}</dd></dl>",
            esc(label),
            esc(value)
        )?;
        Ok(())
    }
    fn overview(&self, g: &mut Gpu) -> Result<String> {
        let project = self.project;
        let plan = project.plan();
        let cfg = &project.base().scenario;
        let s = &self.s;
        let near = &self.rep.near;
        let mut out = format!(
            "<h1>{} · 相机布局评估</h1><p>{}　/　{}　/　{}</p><div class=stats>",
            task_name(s.task),
            esc(&project.name),
            esc(&project.base().name),
            if project.selection().is_some() {
                "候选预览"
            } else {
                "当前安装方案"
            }
        );
        Self::metric(&mut out, "启用的环视相机", &format!("{} 台", plan.count()))?;
        Self::metric(
            &mut out,
            if s.task == Surface::Near {
                "近场全覆盖"
            } else {
                "必达目标采样"
            },
            if self.rep.passes(s.task) {
                "通过"
            } else {
                "有漏点"
            },
        )?;
        Self::metric(&mut out, "近场盲区", &per(near.blind()))?;
        Self::metric(&mut out, "近场双路及以上", &per(near.multi()))?;
        out.push_str("</div>");
        out.push_str(&self.drawing(
            g,
            -56.,
            26.,
            false,
            "相机安装位置　·　虚线表示机身遮挡，金色编号为独立主视相机",
        )?);
        let [l, w, h] = project.robot.mm;
        write!(
            out,
            "<h3>设备与条件</h3><p>{}，{l:.0} × {w:.0} × {h:.0} mm。启用 {} 台主视相机，安装 {} 盏补光灯。机体中心离底 {:.2} m，{}。</p>",
            esc(&project.robot.name),
            plan.units.iter().filter(|u| u.enabled && u.main).count(),
            plan.lamps.len(),
            s.altitude,
            if s.full {
                "计入机体、相机及灯具遮挡"
            } else {
                "简化遮挡，仅计机壳和环视相机"
            }
        )?;
        let faces = Mounts::NAMES
            .into_iter()
            .zip(cfg.mounts.faces)
            .filter_map(|(n, on)| on.then_some(n))
            .collect::<Vec<_>>()
            .join("、");
        write!(
            out,
            "<p>搜索采用{}安装，开放{}，设备净距 {:.1} mm，环视台数上限 {}。{}</p>",
            fit_label(cfg.fit),
            esc(&faces),
            cfg.mounts.clearance_mm,
            cfg.cap,
            match cfg.goal {
                1 => "优先减少台数。".into(),
                2 => "优先降低近场盲区。".into(),
                _ => format!(
                    "{}，近场盲区目标 ≤ {:.2}%。",
                    crate::risk::GOALS[cfg.goal],
                    cfg.tolerance
                ),
            }
        )?;
        write!(
            out,
            "<h3>复核结论</h3><p>距壳 {:.0} cm 内取 {} 个有效采样点，{} 个未被任何环视镜头看到，{} 个仅单路可见，{} 个可见且有直射光。近场网格步长上限 {:.0} mm。</p>",
            s.outer * 100.,
            near.samples,
            near.counts[0],
            near.counts[1],
            near.both_weight as usize,
            s.pitch * 1000.
        )?;
        if let Some(st) = project.study()
            && st.output.min > 0
        {
            write!(
                out,
                "<p>本轮有 {} 个候选位姿。目标采样通过的最少环视台数为 {} 台。{} </p>",
                st.output.candidates,
                st.output.min,
                if st.keep_source(cfg) {
                    "建议保留原布局。".into()
                } else if let Some(k) = st.best(cfg) {
                    format!("当前准则下建议 {} 台。", st.output.rows[k].plan.count())
                } else {
                    "尚未达到近场目标。".into()
                }
            )?;
        }
        if self.rep.issues.is_empty() {
            out.push_str("<p>本次设备包络筛查未发现装配冲突。开孔、内部净空、线缆与耐压仍需结合结构图复核。</p>");
        } else {
            write!(
                out,
                "<p class=warn>装配提示共 {} 项，优先检查{}。</p>",
                self.rep.issues.len(),
                esc(&self.rep.issues[0])
            )?;
        }
        out.push_str("<p class=note>台数结论仅适用于本轮候选和离散采样。目标面通过仍可能存在近场盲区。主视相机独立观测，不参与环视拼接与覆盖统计。</p>");
        Ok(out)
    }

    fn maps(&self) -> Result<String> {
        let s = &self.s;
        let mut out = String::from("<section class=maps><h2>覆盖结果与近场剖面</h2>");
        write!(
            out,
            "<p>柱面与球面从左至右均为机尾、左舷、机首、右舷、机尾。柱面高度 {:.2} m，球面按面积加权，海底面为 6 × 3 m。剖面和海底面向右为机首。</p>",
            s.band
        )?;
        out.push_str("<table><thead><tr><th>评估面</th><th>用途</th><th>采样点</th><th>盲点</th><th>可见</th><th>双路以上</th><th>可见且光达</th></tr></thead><tbody>");
        for m in &self.rep.maps {
            let score = &m.score;
            let rate = |v: f64| {
                if score.samples == 0 {
                    "—".into()
                } else {
                    percent(v)
                }
            };
            write!(
                out,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                m.surface.name(),
                if s.task.list().contains(&m.surface) {
                    "必达"
                } else {
                    "参考"
                },
                score.samples,
                score.counts[0],
                esc(&coverage_label(score)),
                rate(score.multi()),
                rate(score.both_weight / score.total_weight.max(1e-20))
            )?;
        }
        out.push_str("</tbody></table><div class=key>");
        for (k, n) in [
            "盲区",
            "单路",
            "双路",
            "三路及以上",
            "机体或设备",
            "海床以下",
        ]
        .into_iter()
        .enumerate()
        {
            let [r, g, b, _] = color(k as u8, 0).to_array();
            write!(out, "<span style='--swatch:rgb({r},{g},{b})'>{n}</span>")?;
        }
        out.push_str("</div><div class=twocol>");
        for m in &self.rep.maps {
            let title = match m.surface {
                Surface::Wall => format!("水平柱面　半径 {:.2} m　上高下低", s.radius),
                Surface::Sphere => format!("球面　半径 {:.2} m　上极至下极", s.radius),
                Surface::Floor => format!("海底面　离底 {:.2} m　上左舷下右舷", s.altitude),
                Surface::Horizontal => format!("水平剖面　Z = {:.0} mm　上左舷下右舷", s.cut_z),
                Surface::Longitudinal => format!("纵向剖面　Y = {:.0} mm　从右舷观察", s.cut_y),
                _ => continue,
            };
            out.push_str(&figure(&heat(m, 0)?, &title));
        }
        if let Some(m) = self
            .rep
            .maps
            .iter()
            .find(|m| m.surface == Surface::Horizontal)
        {
            out.push_str(&figure(&heat(m, 1)?, "水平剖面补光　浅黄表示光束可达"));
        }
        out.push_str("</div><p class=note>采样面与水体体积分别统计。剖面显示的矩形范围大于近场采样区，灰色和海床以下不参与剖面计数。");
        if s.radius > s.altitude {
            out.push_str("球面下部低于设定海床，按理论方位保留。");
        }
        out.push_str("光束按几何方向和遮挡判断，不估算照度。</p></section>");
        Ok(out)
    }
    fn mounts(&self, g: &mut Gpu, lights: bool, pages: &mut Vec<String>) -> Result<()> {
        let plan = self.project.plan();
        let len = if lights {
            plan.lamps.len()
        } else {
            plan.units.len()
        };
        if len == 0 {
            return Ok(());
        }
        let title = if lights {
            "补光灯安装与光束复核"
        } else {
            "相机位姿与近场贡献"
        };
        let mut start = 0;
        while start < len {
            let end = len.min(
                start
                    + if start == 0 {
                        if lights { 15 } else { 16 }
                    } else {
                        22
                    },
            );
            let mut out = format!(
                "<div class=line><h2>{title}</h2><small>第 {} 至 {end} 项　/　共 {len} 项</small></div>",
                start + 1
            );
            write!(
                out,
                "<p>机体中心为原点，X 向前，Y 向左，Z 向上。位置取{}，单位 mm。角度单位为度，左偏航和下俯为正。</p>",
                if lights {
                    "出光面中心"
                } else {
                    "后端面中心"
                }
            )?;
            if start == 0 {
                if lights {
                    out.push_str("<div class=wide>");
                    out.push_str(&self.drawing(
                        g,
                        -52.,
                        -32.,
                        true,
                        "右舷下方观察　·　金色编号对应下表出光面，虚线表示机身遮挡",
                    )?);
                } else {
                    out.push_str("<div class=twocol>");
                    out.push_str(&self.drawing(
                        g,
                        -90.,
                        89.9,
                        false,
                        "俯视　·　机首向右，左舷在上",
                    )?);
                    out.push_str(&self.drawing(
                        g,
                        -90.,
                        -89.9,
                        false,
                        "仰视　·　机首向右，右舷在上",
                    )?);
                }
                out.push_str("</div>");
            }
            write!(
                out,
                "<table><thead><tr><th>编号</th><th class=left>名称</th><th>X</th><th>Y</th><th>Z</th><th>偏航</th><th>下俯</th><th>滚转</th>{}</tr></thead><tbody>",
                if lights {
                    "<th>调光</th><th>光达</th><th>独占</th>"
                } else {
                    "<th>可见</th><th>独占</th>"
                }
            )?;
            for i in start..end {
                let (id, label, pose) = if lights {
                    let l = &plan.lamps[i];
                    (&l.id, &l.label, &l.pose)
                } else {
                    let u = &plan.units[i];
                    (&u.id, &u.label, &u.pose)
                };
                write!(
                    out,
                    "<tr><td>{}</td><td class=left>{}</td>",
                    esc(id),
                    esc(label)
                )?;
                for v in pose.xyz.into_iter().chain(pose.angles) {
                    write!(out, "<td>{:.1}</td>", if v.abs() < 0.05 { 0. } else { v })?;
                }
                if lights {
                    let info = &self.rep.near_lamps[i];
                    write!(
                        out,
                        "<td>{:.0}%</td><td>{}</td><td>{}</td>",
                        plan.lamps[i].power * 100.,
                        info.reached,
                        info.exclusive
                    )?;
                } else if let Some(k) = self.rep.rig.eye_index(id) {
                    let info = &self.rep.near_eyes[k];
                    write!(out, "<td>{}</td><td>{}</td>", info.visible, info.exclusive)?;
                } else {
                    write!(
                        out,
                        "<td colspan=2>{}</td>",
                        if !plan.units[i].enabled {
                            "停用"
                        } else {
                            "独立主视"
                        }
                    )?;
                }
                out.push_str("</tr>");
            }
            out.push_str("</tbody></table>");
            if lights {
                out.push_str("<p class=note>光达为该灯直射可达的近场采样点数。独占为只由该灯照到的采样点数。整体照明");
                out.push_str(if self.s.lamp_on {
                    "开启。"
                } else {
                    "关闭，调光栏仍保留各灯设定。"
                });
                out.push_str("需通过水池测试复核浑浊度、回散、镜头眩光和照度均匀性。</p>");
            } else {
                out.push_str("<p class=note>可见和独占均为采样点数。独占点只由此机位看到，拆除该机位时应优先复核这些区域。图中编号指向光心，下表坐标按相机后端面定位。</p>");
            }
            pages.push(out);
            start = end;
        }
        Ok(())
    }
    fn parts(&self, pages: &mut Vec<String>) -> Result<()> {
        let plan = self.project.plan();
        let mut parts: Vec<(String, Vec<&str>)> = vec![];
        let mut append = |spec: String, id: &'a str| {
            if let Some((_, ids)) = parts.iter_mut().find(|(key, _)| key == &spec) {
                ids.push(id);
            } else {
                parts.push((spec, vec![id]));
            }
        };
        for u in &plan.units {
            let c = &u.camera;
            let fit = if u.main {
                "主视"
            } else {
                fit_label(u.anchor.unwrap_or(plan.scenario.fit))
            };
            let lens = if c.port.is_some() {
                "平面舷窗远场估算"
            } else if c.calibration.is_some() {
                "鱼眼标定"
            } else if c.equidistant {
                "等距近似"
            } else {
                "矩形近似"
            };
            let s = format!(
                "<b>{}</b>　{}　{} × {} px　{} fps　水下 {:.1}° × {:.1}°　{}<br>外径 {:.1} mm，壳长 {:.1} mm，光心距后端 {:.1} mm（{}），目标深度 {:.0} m。{}",
                esc(&c.name),
                fit,
                c.width,
                c.height,
                c.fps,
                c.water_fov()[0],
                c.water_fov()[1],
                lens,
                c.diameter,
                c.length,
                c.optical_offset(),
                if c.optical_mm.is_none() {
                    "前窗估算"
                } else {
                    "指定"
                },
                c.depth,
                esc(&c.note)
            );
            append(s, &u.id);
        }
        for l in &plan.lamps {
            let lamp = &l.light;
            append(
                format!(
                    "<b>{}</b>　{:.0} W　{:.0} lm　光束角 {:.1}°　目标深度 {:.0} m<br>外径 {:.1} mm，壳长 {:.1} mm。",
                    esc(&lamp.name),
                    lamp.watts,
                    lamp.lumen,
                    lamp.beam,
                    lamp.depth,
                    lamp.diameter,
                    lamp.length
                ),
                &l.id,
            );
        }
        for (page, chunk) in parts.chunks(4).enumerate() {
            let mut out = String::from("<h2>设备清单与分析依据</h2>");
            for (spec, ids) in chunk {
                write!(
                    out,
                    "<h3>{}　·　{} 件</h3><p>{spec}</p>",
                    esc(&ids.join("、")),
                    ids.len()
                )?;
            }
            if page == 0 {
                let weight = plan.units.iter().map(|u| u.camera.kg).sum::<f32>();
                let watts = plan.lamps.iter().map(|l| l.light.watts).sum::<f32>();
                let power = plan
                    .lamps
                    .iter()
                    .map(|l| l.light.watts * l.power)
                    .sum::<f32>();
                write!(
                    out,
                    "<h3>集成估算</h3><p>相机共 {} 台，按设备库参数合计 {:.2} kg。补光灯共 {} 盏，额定功率合计 {:.0} W。按本方案各灯调光百分比线性折算约 {:.1} W。以上未含支架、配电、接口和线缆。</p>",
                    plan.units.len(),
                    weight,
                    plan.lamps.len(),
                    watts,
                    power
                )?;
                out.push_str("<h3>使用边界</h3><p>标称水下视场用于初步排布。具备标定参数时，计算采用导入的鱼眼投影。其余镜头按设定的矩形或等距模型近似。镜窗折射和安装公差应在样机上复测。</p>");
                out.push_str("<p>以机壳三角网格和设备包络进行视线检查。明暗、水体衰减和真实物体距离会影响实际可辨识范围。工程中标注的目标深度需按实际交付规格核定。</p>");
            }
            pages.push(out);
        }
        for chunk in self.rep.issues.chunks(40) {
            let mut out = String::from(
                "<h2>需检查的装配位置</h2><p>在安装布局中展开装配提示，点设备编号可定位到对应机位或灯位。</p><ul class=details>",
            );
            for msg in chunk {
                write!(out, "<li>{}</li>", esc(msg))?;
            }
            out.push_str("</ul>");
            pages.push(out);
        }
        Ok(())
    }

    fn variants(&self, pages: &mut Vec<String>) -> Result<()> {
        let project = self.project;
        let Some(study) = project.study() else {
            return Ok(());
        };
        let cfg = &project.base().scenario;
        let result = &study.output;
        let mut items = vec![(None, &study.source, &study.base_near)];
        items.extend(
            result
                .rows
                .iter()
                .enumerate()
                .map(|(i, row)| (Some(i), &row.plan, &row.near)),
        );
        for chunk in items.chunks(20) {
            let mut out = String::from("<h2>方案对比</h2>");
            write!(
                out,
                "<p>本轮筛选 {} 个候选位姿，目标复核 {} 点。对比使用搜索时的几何条件。高亮为本次导出的方案，主视相机另计。</p>",
                result.candidates, result.tested
            )?;
            out.push_str("<table><thead><tr><th>方案</th><th>环视台数</th><th>近场盲点</th><th>近场盲区</th><th>双路以上</th><th>选择依据</th></tr></thead><tbody>");
            for &(index, p, near) in chunk {
                let mut tags = vec![];
                if index.is_none() && !study.base_pass {
                    tags.push("待核查");
                }
                if index == Some(0) {
                    tags.push("目标最少");
                }
                if index.is_some() && index == study.best(cfg) && !study.keep_source(cfg)
                    || index.is_none() && study.keep_source(cfg)
                {
                    tags.push("建议");
                }
                if index == project.selection() {
                    tags.push("当前");
                }
                write!(
                    out,
                    "<tr{}><td>{}</td><td>{}</td><td>{} / {}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    if index == project.selection() {
                        " class=pick"
                    } else {
                        ""
                    },
                    if index.is_none() {
                        "原方案"
                    } else {
                        "候选"
                    },
                    p.count(),
                    near.counts[0],
                    near.samples,
                    percent(near.blind()),
                    percent(near.multi()),
                    tags.join(" · ")
                )?;
            }
            out.push_str("</tbody></table>");
            if !result.message.is_empty() {
                write!(out, "<p class=note>{}</p>", esc(&result.message))?;
            }
            if chunk.len() <= 12 && result.rows.len() > 1 {
                out.push_str("<h3>各候选方案的近场盲区</h3>");
                let high = result
                    .rows
                    .iter()
                    .map(|r| r.near.blind())
                    .fold(0.0001, f64::max);
                let height = 30 * (chunk.len().min(result.rows.len())) + 12;
                write!(
                    out,
                    r#"<svg width="100%" viewBox="0 0 760 {height}" font-size="15" xmlns="http://www.w3.org/2000/svg">"#
                )?;
                for (k, (index, p, near)) in
                    chunk.iter().filter(|(i, _, _)| i.is_some()).enumerate()
                {
                    let y = k * 30 + 9;
                    let end = 566. * near.blind() / high;
                    let fill = if *index == project.selection() {
                        "#176e69"
                    } else {
                        "#6485a4"
                    };
                    write!(
                        out,
                        r##"<text x="10" y="{}">{} 台</text><rect x="85" y="{y}" width="{end}" height="17" fill="{fill}"/><text x="735" y="{}" text-anchor="end">{}</text>"##,
                        y + 14,
                        p.count(),
                        y + 14,
                        percent(near.blind())
                    )?;
                }
                if cfg.threshold() && cfg.tolerance <= high * 100. {
                    let x = 85. + 566. * cfg.tolerance / (100. * high);
                    write!(
                        out,
                        r##"<path d="M{x},2 V{}" stroke="#a45114" stroke-width="2" stroke-dasharray="5 3"/>"##,
                        height - 4
                    )?;
                }
                out.push_str("</svg>");
                if cfg.threshold() && cfg.tolerance <= high * 100. {
                    write!(
                        out,
                        "<p class=note>虚线为近场盲区阈值 {:.2}%。条形越短，未覆盖比例越低。</p>",
                        cfg.tolerance
                    )?;
                }
            }
            out.push_str("<h3>如何选台数</h3><p>先检查必达目标是否逐点通过，再根据同一布局的近场盲区和重叠程度选台数。最少台数针对离散候选集合，后续的近场调整使用启发式搜索。各行的相机位置可能不同。</p>");
            out.push_str("<p>近场采样仅计距壳范围内的有效水体，剔除机体、计入遮挡的设备与海床以下区域。设备占据的空间会随位置变化，因此每行有效点数可能略有差别。</p>");
            pages.push(out);
        }
        Ok(())
    }
    fn simulation(&self, g: &mut Gpu) -> Result<String> {
        let mut out = String::from("<h2>同一时刻的仿真画面</h2>");
        let p = self.project;
        let plan = p.plan();
        write!(
            out,
            "<p>管线巡检场景，机体处于初始水平姿态，中心离底 {:.2} m。每路仿真纹理 {} × {} px，主视放大倍率 {:.2}。外部场景、融合图和相机画面均取自本次布局。</p>",
            self.s.altitude, g.streams.w, g.streams.h, self.s.zoom
        )?;
        let size = p.robot.scale().max_element();
        let view = View {
            stitch: Stitch::Depth,
            body: true,
            radius: self.s.radius,
            scene: Orbit::new(-130., 36., size * 1.82),
            fusion: Orbit::new(-90., 74., size * 2.45),
            ..Default::default()
        };
        self.render(g, &view, Output::Monitor);
        out.push_str("<div class=twocol>");
        out.push_str(&figure(
            &capture(g, &g.views, 0, 960)?,
            "外部观察　·　机尾方向",
        ));
        out.push_str(&figure(
            &capture(g, &g.views, 2, 960)?,
            "深度融合　·　保留机体",
        ));
        let mut channels = plan
            .units
            .iter()
            .enumerate()
            .filter(|(_, c)| c.enabled)
            .collect::<Vec<_>>();
        channels.sort_by_key(|(_, c)| {
            (
                !c.main,
                std::cmp::Reverse(
                    self.rep
                        .rig
                        .eye_index(&c.id)
                        .map_or(0, |i| self.rep.near_eyes[i].exclusive),
                ),
            )
        });
        for (i, c) in channels.into_iter().take(4) {
            let url = capture(g, &g.streams, i as u32, 920)?;
            let ratio = c.camera.width as f32 / c.camera.height.max(1) as f32;
            write!(
                out,
                r#"<figure><img style="aspect-ratio:{ratio:.5};max-height:204px;width:100%;max-width:min(100%,calc(204px * {ratio:.5}));object-fit:fill" src="{url}" alt="{}"><figcaption>{}　{}　·　{}</figcaption></figure>"#,
                esc(&c.id),
                esc(&c.id),
                esc(&c.label),
                if c.main { "主视" } else { "环视" }
            )?;
        }
        out.push_str("</div><p class=note>最多列出 4 路原图，优先主视及近场独占点较多的环视镜头。深度融合利用仿真深度缓冲区，未观测区域保留为空洞。硬件视频仅有彩色帧时应另行验证投影与拼接。</p>");
        Ok(out)
    }
    fn html(&self, g: &mut Gpu) -> Result<String> {
        let mut pages = vec![self.overview(g)?, self.maps()?];
        self.mounts(g, false, &mut pages)?;
        self.mounts(g, true, &mut pages)?;
        pages.push(self.simulation(g)?);
        self.variants(&mut pages)?;
        self.parts(&mut pages)?;
        let mut text = format!(
            r#"<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'"><title>{} · 相机布局评估</title><style>{}</style></head><body>"#,
            esc(&self.project.name),
            include_str!("assessment.css")
        );
        let count = pages.len();
        for (k, page) in pages.into_iter().enumerate() {
            write!(
                text,
                r#"<article><header><b>UW Vision Studio</b><span>{}　/　{}　·　{} 台环视</span></header>{page}<footer><span>视觉布局评估　·　{}</span><span>{:02}　/　{count:02}</span></footer></article>"#,
                esc(&self.project.robot.name),
                task_name(self.s.task),
                self.project.plan().count(),
                esc(&self.project.name),
                k + 1
            )?;
        }
        text.push_str("</body></html>");
        Ok(text)
    }
}

pub fn write(path: &Path, g: &mut Gpu, p: &Project, rep: &Report, s: Settings) -> Result<()> {
    ensure!(p.robot == g.last_robot, "机身渲染尚未更新");
    let prev = g.cad_aspect;
    let data = Sheet::new(p, rep, s).html(g);
    g.cad_aspect = prev;
    crate::archive::write_all(path, data?.as_bytes())?;
    Ok(())
}
pub fn generate(
    out: &Path,
    source: Option<&Path>,
    index: Option<usize>,
    quality: usize,
) -> Result<()> {
    fs::create_dir_all(out)?;
    let mut db = crate::store::Store::open_memory()?;
    let mut project = if let Some(path) = source {
        db.import(path)?
    } else {
        crate::samples::reference()?
    };
    if let Some(i) = index {
        ensure!(i < project.plans.len(), "方案编号不存在");
        project.activate(i);
    }
    let robot = &project.robot;
    let mesh = crate::mesh::read_hull(robot.bytes(&db.assets)?, Some(robot.scale()))?;
    let hull = Arc::new(crate::spatial::Bvh::new(&mesh));
    let s = project.base().scenario.settings;
    let report = analysis::assess(
        hull,
        project.plan(),
        &s,
        robot.scale(),
        &analysis::Flag::default(),
        &|_| {},
    )?;
    let (_, d, q) = verify::device()?;
    let mut g = Gpu::new(d, q, &project, &mesh, quality);
    write(
        &out.join(format!("UW-Assessment-{:02}.html", project.current + 1)),
        &mut g,
        &project,
        &report,
        s,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inline_data_and_untrusted_text() {
        assert!(data_url(b"f").ends_with(",Zg=="));
        assert!(data_url(b"hello").ends_with(",aGVsbG8="));
        assert!(data_url(b"foo").ends_with(",Zm9v"));
        assert_eq!(esc("<&>\"'"), "&lt;&amp;&gt;&quot;&#39;");
    }
}
