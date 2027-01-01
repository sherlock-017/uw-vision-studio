//! The Word report runs independently of the interactive render state.
use crate::{
    analysis::{self, Flag, Report, Score, Settings, Surface},
    docx::{Doc, Picture},
    gpu::*,
    mesh::Mesh,
    model::*,
    plate::{self, Direction},
    risk,
    sim::*,
    verify,
    workflow::{fit_label, task_name},
};
use anyhow::{Context, Result, ensure};
use bevy_math::Vec3;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::Ordering},
    thread,
    time::Duration,
};
fn plain(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn pct(x: f64) -> String {
    if x > 0. && x < 0.00005 {
        "<0.01%".into()
    } else if x < 1. && x > 0.99995 {
        ">99.99%".into()
    } else {
        format!("{:.2}%", 100. * x)
    }
}
fn rate(x: usize, n: usize) -> String {
    if n == 0 {
        "—".into()
    } else {
        pct(x as f64 / n as f64)
    }
}
fn joint(a: &Score) -> f64 {
    a.both_weight / a.total_weight.max(1e-20)
}
fn value(v: f32) -> String {
    if v.abs() < 0.05 {
        "0".into()
    } else if (v - v.round()).abs() < 0.05 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}
fn datum(pos: &Pose) -> Vec<String> {
    pos.xyz.into_iter().chain(pos.angles).map(value).collect()
}
fn name(s: &str) -> String {
    crate::app::short(s, 16)
}
fn main_count(p: &Plan) -> usize {
    p.units.iter().filter(|u| u.enabled && u.main).count()
}
fn proof(p: &Project, s: Settings) -> Option<&Study> {
    p.study().filter(|stu| {
        let mut conditions = stu.source.scenario.settings;
        conditions.cut_y = s.cut_y;
        conditions.cut_z = s.cut_z;
        conditions == s
    })
}
#[derive(Default)]
struct Overview {
    lines: Vec<Vec<String>>,
    devices: Vec<Vec<String>>,
    tasks: Vec<&'static str>,
    caveats: Vec<String>,
    passed: usize,
    gaps: usize,
    blocked: usize,
    custom_depth: bool,
}
impl Overview {
    fn add(&mut self, idx: usize, q: &Project, r: &Report, s: Settings) {
        let plan = q.plan();
        let a = &r.near;
        let task = task_name(s.task);
        let pass = r.passes(s.task);
        let status = if pass { "通过" } else { "有漏点" };
        let min = proof(q, s)
            .filter(|st| !st.output.rows.is_empty())
            .map_or_else(|| "—".into(), |st| st.output.min.to_string());
        self.lines.push(vec![
            format!("{}  {task}", idx + 1),
            min,
            plan.count().to_string(),
            main_count(plan).to_string(),
            plan.lamps.len().to_string(),
            status.into(),
            pct(a.blind()),
            pct(a.multi()),
        ]);
        self.passed += usize::from(pass);
        self.gaps += usize::from(a.counts[0] > 0);
        self.blocked += usize::from(!r.issues.is_empty());
        if !self.tasks.contains(&task) {
            self.tasks.push(task);
        }
        for u in &plan.units {
            let c = &u.camera;
            let fov = c.water_fov();
            let projection = if c.calibration.is_some() {
                "标定"
            } else if c.port.is_some() {
                "折射估计"
            } else if c.equidistant {
                "等距近似"
            } else {
                "矩形近似"
            };
            let custom = c.name.contains("GY-H12Z-1835DHX10") && c.depth == 500.;
            self.custom_depth |= custom;
            let row = vec![
                if u.main { "主视" } else { "环视" }.into(),
                c.name.clone(),
                format!(
                    "{}° × {}°，{projection}，{} × {}，{} fps",
                    value(fov[0]),
                    value(fov[1]),
                    c.width,
                    c.height,
                    c.fps
                ),
                format!("Φ{} × {}", value(c.diameter), value(c.length)),
                format!("{}{}", value(c.depth), if custom { " 定制" } else { "" }),
            ];
            if !self.devices.contains(&row) {
                self.devices.push(row);
            }
            if !c.note.is_empty() && !self.caveats.contains(&c.note) {
                self.caveats.push(c.note.clone());
            }
        }
        for l in &plan.lamps {
            let a = &l.light;
            let row = vec![
                "补光".into(),
                a.name.clone(),
                format!(
                    "{} lm，{} W，光束角 {}°",
                    value(a.lumen),
                    value(a.watts),
                    value(a.beam)
                ),
                format!("Φ{} × {}", value(a.diameter), value(a.length)),
                value(a.depth),
            ];
            if !self.devices.contains(&row) {
                self.devices.push(row);
            }
        }
    }
    fn front(&self, p: &Project) -> Doc {
        let mut d = Doc::default();
        d.cover(
            "水下机器人视觉布局评估报告",
            &plain(&self.tasks.join("与")),
            &plain(&crate::app::short(&p.name, 25)),
        );
        d.page("设计结论与设备选型");
        let robot = &p.robot;
        let results = if self.passed == self.lines.len() {
            "各方案的必达目标采样均通过".to_owned()
        } else {
            format!(
                "共评估 {} 个方案，其中 {} 个的必达目标采样通过",
                self.lines.len(),
                self.passed
            )
        };
        let remaining = if self.gaps == self.lines.len() {
            "各方案在贴近机身的水域仍有盲点，定型前应优先复核贴壳区域和单路故障。".to_owned()
        } else if self.gaps == 0 {
            "本轮近场网格无漏点，仍需加密采样并通过水池试验复核。".to_owned()
        } else {
            format!("其中 {} 个方案仍有近场盲点。", self.gaps)
        };
        d.para(&format!(
            "{} 的外形尺寸为 {} × {} × {} mm。{results}。{remaining}",
            robot.name,
            value(robot.mm[0]),
            value(robot.mm[1]),
            value(robot.mm[2])
        ));
        if self.passed == self.lines.len()
            && self.tasks.contains(&"水平环视")
            && self.tasks.contains(&"全方向覆盖")
        {
            d.para("侧向巡检可先试装水平环视方案。需要同时观察上方、下方与海底时，优先试装全方向方案。前向变焦主相机用于识别细节，独立于环视计数。");
        }
        d.table(
            &[
                "评估方案",
                "目标最少",
                "所选",
                "主视",
                "灯具",
                "必达点",
                "近场盲区",
                "双路以上",
            ],
            &[18, 12, 8, 8, 8, 12, 13, 13],
            &self.lines,
            &[0],
        );
        d.note("“目标最少”只要求候选集内的必达采样全部通过。“所选”为报告采用的环视台数。近场盲区和双路以上均以可评估水体点为分母。");
        d.sub("设备参数与适用条件");
        d.table(
            &["用途", "工程型号", "视场或配光参数", "外形 mm", "深度 m"],
            &[9, 28, 30, 20, 13],
            &self.devices,
            &[1, 2],
        );
        if self.custom_depth {
            d.para("霸乐思 GY-H12Z-1835DHX10 按 500 m 定制版纳入方案。供方已反馈可定制深度，交付前仍需核对定制壳体、密封件、接插件及耐压试验记录。18 至 35 mm 为电动变焦范围，表中列出工程采用的基准视场。");
        }
        if self
            .devices
            .iter()
            .any(|row| row[1].starts_with("SW-S97K8"))
        {
            d.para("环视相机选用霸乐思 SW-S97K8 系列，按水下视场核算。大水平视场有利于相邻机位重叠，近距离盲区仍受光心位置、垂直视场和机壳遮挡影响。");
        }
        if self
            .devices
            .iter()
            .any(|row| row[1] == "SUBLAB 10030201-0001" && row[3] == "Φ42 × 58")
        {
            d.para("SUBLAB 灯具按可调亮度、支架调角布置。灯壳直径 42 mm、长 58 mm 为估算占位尺寸，定型前需以供方图纸复核。水下电动变角能力待确认。");
        }
        if self.blocked > 0 {
            d.para(&format!(
                "有 {} 个方案存在装配提示，详细位置见各方案复核页。",
                self.blocked
            ));
        }
        d
    }
}
struct Section<'a> {
    idx: usize,
    project: &'a Project,
    s: Settings,
    r: &'a Report,
}
impl Section<'_> {
    fn title(&self, d: &mut Doc, what: &str) {
        d.page(&format!(
            "方案 {}　{}　{what}",
            self.idx + 1,
            task_name(self.s.task)
        ));
    }
    fn decision(&self, d: &mut Doc) {
        let p = self.project;
        let plan = p.plan();
        let s = self.s;
        let cfg = &p.base().scenario;
        let n = &self.r.near;
        self.title(d, "台数与盲区");
        let pick = if p.selection().is_some() {
            "所选候选布局"
        } else {
            "当前安装布局"
        };
        let status = if !self.r.passes(s.task) {
            "必达目标尚有漏点".to_owned()
        } else if let Some(issue) = cfg.rejection(plan, n) {
            format!("必达目标通过，{issue}")
        } else {
            "必达采样和当前覆盖约束通过".into()
        };
        d.para(&format!("“{}”的{pick}含 {} 台环视相机、{} 台主视相机和 {} 盏补光灯。{status}。在距壳 {:.0} cm 内，{} 个水体点中有 {} 个盲点，占 {}。",p.base().name,plan.count(),main_count(plan),plan.lamps.len(),s.outer*100.,n.samples,n.counts[0],pct(n.blind())));
        let threshold = if cfg.threshold() {
            format!("，近场盲区上限 {:.2}%", cfg.tolerance)
        } else {
            String::new()
        };
        if let Some(study) = proof(p, s) {
            let result = &study.output;
            let shadow = if s.full {
                "计入主相机和灯具遮挡"
            } else {
                "忽略主相机和灯具的遮挡，装机前应按完整装配复核"
            };
            d.para(&format!(
                "在{}安装的 {} 个候选位姿中搜索，上限 {} 台，按“{}”排序{threshold}。本轮{shadow}。",
                fit_label(cfg.fit),
                result.candidates,
                cfg.cap,
                risk::GOALS[cfg.goal]
            ));
            let mut items = vec![(None, &study.source, &study.base_near)];
            items.extend(
                result
                    .rows
                    .iter()
                    .enumerate()
                    .map(|(i, r)| (Some(i), &r.plan, &r.near)),
            );
            let mut rows = vec![];
            let best = if study.keep_source(cfg) {
                Some(None)
            } else {
                study.best(cfg).map(Some)
            };
            for (k, plan, score) in items {
                let mut tags = vec![];
                if k == Some(0) {
                    tags.push("目标最少");
                }
                if best == Some(k) {
                    tags.push("建议");
                }
                if k == p.selection() {
                    tags.push("当前");
                }
                if k.is_none() && !study.base_pass {
                    tags.push("待复核");
                }
                rows.push(vec![
                    if k.is_none() {
                        "原方案".into()
                    } else {
                        "候选".into()
                    },
                    plan.count().to_string(),
                    score.counts[0].to_string(),
                    pct(score.blind()),
                    pct(score.multi()),
                    format!("{:.2} kg", risk::mass(plan)),
                    tags.join("、"),
                ]);
            }
            d.table(
                &[
                    "来源",
                    "环视台数",
                    "盲点",
                    "盲区",
                    "双路以上",
                    "相机质量",
                    "判定",
                ],
                &[12, 12, 10, 13, 13, 14, 21],
                &rows,
                &[],
            );
            d.note(
                "各行可评估的水体点数随设备位置有所变化。相机质量含主相机，不计支架、线缆及浮力。",
            );
            let mut chosen = study.best(cfg).map(|i| &result.rows[i]);
            if study.keep_source(cfg) {
                chosen = None;
            }
            if let Some(row) = result.rows.first() {
                if let Some(pick) = chosen
                    && row.plan.count() != pick.plan.count()
                {
                    let msg = if let Some(reason) = cfg.rejection(&row.plan, &row.near) {
                        format!("{} 台通过必达采样，但{reason}。", row.plan.count())
                    } else {
                        format!(
                            "{} 台方案的近场盲区为 {}。",
                            row.plan.count(),
                            pct(row.near.blind())
                        )
                    };
                    d.para(&format!(
                        "{msg}按本轮条件建议采用 {} 台，近场盲区为 {}，双路及以上覆盖为 {}。",
                        pick.plan.count(),
                        pct(pick.near.blind()),
                        pct(pick.near.multi())
                    ));
                } else if chosen.is_none() && !study.keep_source(cfg) {
                    d.para("本轮没有同时满足全部筛选条件的方案。表中候选可用于定位问题，不宜直接作为安装依据。");
                }
            } else {
                d.para(
                    "该轮搜索未获得通过必达采样的候选。请检查可安装面、视场、约束条件和搜索上限。",
                );
            }
            if !study.base_pass {
                let rig =
                    crate::spatial::Rig::new(self.r.rig.hull.clone(), &study.source, true, s.zoom);
                let issues = analysis::installation_issues(&rig, &study.source, &s);
                if issues.is_empty() {
                    d.note("原方案未通过必达采样或安装条件检查，未列入推荐范围。");
                } else {
                    d.note(&format!(
                        "原方案有 {} 项装配提示，包括{}。",
                        issues.len(),
                        issues
                            .iter()
                            .take(3)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("、")
                    ));
                }
            }
        } else {
            d.para(
                "本页复核当前机位。没有同一组条件下的有效台数搜索记录，不能据此确定最少相机数量。",
            );
        }
        d.sub("距壳分层与单路故障");
        if let Some(risk) = &n.risk {
            let mut rows = vec![];
            for (i, b) in risk.layers.iter().enumerate() {
                if b.n == 0 {
                    continue;
                }
                let lo = [0., 10., 30., 50.][i];
                let hi = [10_f32, 30., 50., 500.][i].min(s.outer * 100.);
                rows.push(vec![
                    format!("{lo:.0} 至 {hi:.0} cm"),
                    b.n.to_string(),
                    b.blind.to_string(),
                    rate(b.blind, b.n),
                    rate(b.dual, b.n),
                    rate(b.joint, b.n),
                ]);
            }
            if let Some(b) = risk.zone.as_ref() {
                rows.push(vec![
                    "作业区".into(),
                    b.n.to_string(),
                    b.blind.to_string(),
                    rate(b.blind, b.n),
                    rate(b.dual, b.n),
                    rate(b.joint, b.n),
                ]);
            }
            d.table(
                &[
                    "距壳范围",
                    "水体点",
                    "盲点",
                    "盲区",
                    "双路以上",
                    "可见且光达",
                ],
                &[20, 14, 12, 14, 16, 20],
                &rows,
                &[],
            );
            if let Some(loss) = risk.worst() {
                d.para(&format!("保持安装件不动，仅中断 {} 的图像输入，近场新增 {} 个盲点，盲区比例升至 {:.2}%。该机位的独占范围应优先安排断流复测。",loss.id,loss.lost,risk.outage_pct(n)));
            }
        }
        if let Some(reg) = &cfg.rules.zone {
            d.note(&format!(
                "另设作业区中心 {:?} mm，尺寸 {:?} mm。作业区与距壳分层独立计数。",
                reg.center, reg.size
            ));
        }
    }
    fn cameras(&self, d: &mut Doc, hull: &Mesh) -> Result<()> {
        let p = self.project.plan();
        self.title(d, "相机安装");
        d.para("原点取机体中心，X 向前、Y 向左、Z 向上。表中坐标取相机后端面中心，单位为毫米。偏航向左为正，俯仰向下为正，三个角度均以度计。");
        if p.units.is_empty() {
            d.para("本方案没有安装相机。");
            return Ok(());
        }
        let top = plate::mount(hull, p, Direction::Top, false)?;
        let bottom = plate::mount(hull, p, Direction::Bottom, false)?;
        let side = plate::mount(hull, p, Direction::Side, false)?;
        let quarter = plate::mount(hull, p, Direction::FrontQuarter, false)?;
        d.pictures(
            &[(&top, "相机俯视安装图"), (&bottom, "相机仰视安装图")],
            222.,
            "左图为俯视，右图为仰视。机首均朝右",
        )?;
        d.pictures(
            &[(&side, "右舷方向"), (&quarter, "右前上方")],
            222.,
            "右舷侧视与右前上方斜视。虚线指向机身背面的镜头",
        )?;
        let mut rows = vec![];
        for c in &p.units {
            let mut row = vec![c.id.clone(), crate::app::short(&c.label, 7)];
            row.extend(datum(&c.pose));
            let lost = if !c.enabled {
                "停用".into()
            } else if c.main {
                "主视".into()
            } else {
                self.r
                    .rig
                    .eye_index(&c.id)
                    .map_or_else(|| "—".into(), |i| self.r.near_eyes[i].exclusive.to_string())
            };
            row.push(lost);
            rows.push(row);
        }
        d.table(
            &[
                "编号",
                "位置",
                "X",
                "Y",
                "Z",
                "偏航",
                "俯仰",
                "滚转",
                "独占点",
            ],
            &[9, 18, 12, 11, 11, 10, 10, 9, 11],
            &rows,
            &[],
        );
        d.note("图中引线指向镜头前窗。独占点仅由该环视机位看到，停用和独立主视通道不计入覆盖。安装放样前应按实测光心偏移和支架基准换算。");
        Ok(())
    }
    fn maps(&self, d: &mut Doc) -> Result<()> {
        self.title(d, "目标面与近场剖面");
        let s = self.s;
        d.para(&format!("柱面与球面半径 {:.2} m，柱高 {:.2} m。海底面 6 m × 3 m，机体中心离底 {:.2} m。近场网格间距 {:.0} mm，剖面只反映切面上的可见性。",s.radius,s.band,s.altitude,s.pitch*1000.));
        let mut rows = vec![];
        for m in &self.r.maps {
            let q = &m.score;
            let role = if s.task.list().contains(&m.surface) {
                "必达"
            } else {
                "参考"
            };
            let scale = |v| if q.samples == 0 { "—".into() } else { pct(v) };
            rows.push(vec![
                m.surface.name().into(),
                role.into(),
                q.samples.to_string(),
                q.counts[0].to_string(),
                scale(q.coverage()),
                scale(q.multi()),
                scale(joint(q)),
            ]);
        }
        d.table(
            &[
                "评估面",
                "用途",
                "样点",
                "盲点",
                "可见",
                "双路以上",
                "可见且光达",
            ],
            &[16, 10, 12, 12, 14, 16, 18],
            &rows,
            &[],
        );
        d.note("红色为盲区，黄色、绿色和蓝色分别为单路、双路和至少三路可见。深灰为实体，浅灰为水域外。球面比例按面积加权。");
        let get = |f: Surface, lit: bool| -> Result<Picture> {
            plate::map(
                self.r
                    .maps
                    .iter()
                    .find(|m| m.surface == f)
                    .context("缺少评估图层")?,
                lit,
            )
        };
        let a = get(Surface::Horizontal, false)?;
        let b = get(Surface::Longitudinal, false)?;
        d.pictures(
            &[(&a, "水平切面可见路数"), (&b, "纵向切面可见路数")],
            201.,
            &format!(
                "水平剖面 Z = {} mm 与纵向剖面 Y = {} mm，机首均朝右",
                value(s.cut_z),
                value(s.cut_y)
            ),
        )?;
        let a = get(Surface::Wall, false)?;
        let b = get(Surface::Sphere, false)?;
        d.pictures(
            &[(&a, "水平柱面展开"), (&b, "球面展开")],
            201.,
            "柱面与球面展开。从左到右为机尾、左舷、机首、右舷、机尾",
        )?;
        let a = get(Surface::Floor, false)?;
        let b = get(Surface::Floor, true)?;
        d.pictures(
            &[(&a, "海底面可见路数"), (&b, "海底面可见与光达交集")],
            201.,
            "海底面覆盖与补光。右图中绿色为可见且光达，黄色为可见但无直射光",
        )?;
        Ok(())
    }
    fn lamps(&self, d: &mut Doc, hull: &Mesh, stop: &Flag) -> Result<()> {
        self.title(d, "补光灯布局");
        let p = self.project.plan();
        if p.lamps.is_empty() {
            d.para("本方案未安装补光灯。后续需结合浑浊度和工作距离复核照明需求。");
            return Ok(());
        }
        let a = &self.r.near;
        let watts: f64 = p.lamps.iter().map(|l| l.light.watts as f64).sum();
        let light = if self.s.lamp_on {
            format!(
                "按调光设定线性折算约 {:.1} W。近场可见且有直射光的水体点占 {}。",
                risk::watts(p),
                pct(joint(a))
            )
        } else {
            "本轮分析关闭了补光，表中保留各路的调光预设。".into()
        };
        d.para(&format!("共 {} 盏灯，额定总功率 {watts:.1} W。{light}下表为出光面中心坐标，单位为毫米，角度定义同相机。",p.lamps.len()));
        let lower = plate::mount(hull, p, Direction::Under, true)?;
        d.pictures(
            &[(&lower, "补光灯出光面中心位置")],
            425.,
            "从右前下方观察灯位。实线为近侧，虚线表示机体遮挡",
        )?;
        let mut rows = vec![];
        for (i, l) in p.lamps.iter().enumerate() {
            let mut row = vec![l.id.clone(), crate::app::short(&l.label, 7)];
            row.extend(datum(&l.pose));
            row.push(format!("{:.0}%", l.power * 100.));
            row.push(self.r.near_lamps[i].exclusive.to_string());
            rows.push(row);
        }
        d.table(
            &[
                "编号",
                "位置",
                "X",
                "Y",
                "Z",
                "偏航",
                "俯仰",
                "滚转",
                "调光",
                "独照点",
            ],
            &[9, 17, 11, 10, 10, 10, 9, 9, 9, 11],
            &rows,
            &[],
        );
        d.note("独照点只受该灯直射。光达仅指几何可达。需实测配光、调光、调角范围及峰值电流。");
        if self.s.lamp_on && self.s.full {
            let design = p.scenario.illumination.clone().unwrap_or_default();
            let mut active = p.clone();
            active.scenario.settings = self.s;
            match crate::lighting::print_sample(
                &self.r.rig,
                &active,
                self.project.robot.scale(),
                &design,
                stop,
            ) {
                Ok((good, n)) if n > 0 => {
                    let limit = if p.scenario.illumination.is_some() {
                        "设计条件"
                    } else {
                        "示例条件"
                    };
                    d.note(&format!("按{limit}估算，{}取 {:.1} lx、消光系数 {:.2} 每米，{} 个样点中有 {} 个可见且照度达标，占 {}。",crate::lighting::AREAS[design.domain],design.lux,design.extinction,n,good,rate(good,n)));
                }
                Ok(_) => d.note("照度区域没有有效水体点，未计算照度达标比例。"),
                Err(e) => {
                    analysis::cancelled(stop)?;
                    d.note(&format!("本轮无法估算照度。{e}"))
                }
            }
        }
        Ok(())
    }
    fn video(&self, d: &mut Doc, g: &mut Gpu) -> Result<()> {
        self.title(d, "仿真与装配复核");
        let p = self.project;
        let s = self.s;
        let size = p.robot.scale().max_element();
        let pose = Vehicle {
            pos: Vec3::Z * s.altitude,
            ..Default::default()
        };
        let ocean = Ocean {
            zoom: s.zoom,
            lights: if s.lamp_on { 1. } else { 0. },
            ..Default::default()
        };
        let mut view = View {
            stitch: Stitch::Depth,
            body: true,
            radius: s.radius,
            scene: Orbit::new(-130., 36., size * 1.82),
            fusion: Orbit::new(-90., 74., size * 2.45),
            ..Default::default()
        };
        let draw = |g: &mut Gpu, v: &View| {
            g.render(Inputs {
                project: p,
                craft: pose,
                time: 0.,
                ocean,
                view: v,
                output: Output::Monitor,
            })
        };
        draw(g, &view);
        let outside = plate::frame(g, &g.views, 0)?;
        let depth = plate::frame(g, &g.views, 2)?;
        view.stitch = Stitch::Bowl;
        draw(g, &view);
        let bowl = plate::frame(g, &g.views, 2)?;
        view.stitch = Stitch::Flat;
        view.fusion = Orbit::new(-90., 89.85, size * 2.16);
        draw(g, &view);
        let flat = plate::frame(g, &g.views, 2)?;
        d.para(&format!("管线巡检场景中，机体水平悬停，各路相机以 {} × {} 像素同步生成画面。融合图保留机体，斜纹为缺少有效输入的区域。",g.streams.w,g.streams.h));
        d.pictures(
            &[(&outside, "仿真外部视角"), (&depth, "仿真深度辅助拼接")],
            215.,
            "外部观察与深度辅助融合。右图使用仿真深度",
        )?;
        d.pictures(
            &[(&bowl, "碗面投影"), (&flat, "鸟瞰投影")],
            215.,
            "碗面投影与海底平面鸟瞰。离开参考面的物体可能重影",
        )?;
        let units = &p.plan().units;
        let first = units
            .iter()
            .position(|u| u.enabled && u.main)
            .or_else(|| units.iter().position(|u| u.enabled));
        if let Some(i) = first
            && let Some(j) = units
                .iter()
                .enumerate()
                .filter(|(k, u)| *k != i && u.enabled && !u.main)
                .max_by_key(|(_, u)| {
                    self.r
                        .rig
                        .eye_index(&u.id)
                        .map_or(0, |k| self.r.near_eyes[k].exclusive)
                })
                .map(|a| a.0)
        {
            let raw = |k: usize| -> Result<Picture> {
                let c = &units[k].camera;
                Ok(plate::frame(g, &g.streams, k)?.aspect(c.width, c.height))
            };
            let a = raw(i)?;
            let b = raw(j)?;
            d.pictures(
                &[(&a, "第一路相机原图"), (&b, "第二路相机原图")],
                211.,
                &format!(
                    "同步原图。左为 {} {}，右为 {} {}",
                    units[i].id,
                    name(&units[i].label),
                    units[j].id,
                    name(&units[j].label)
                ),
            )?;
        }
        if self.r.issues.is_empty() {
            d.note("本轮几何检查未发现装配冲突。仍需按支架实物复核出线、接口、密封和水动力外形。");
        } else {
            d.note(&format!(
                "装配检查提示 {} 项，试装前应逐一确认。",
                self.r.issues.len()
            ));
            for t in &self.r.issues {
                d.note(t);
            }
        }
        Ok(())
    }
}
fn endnotes(d: &mut Doc, options: &Overview) {
    d.page("计算范围与实机验证");
    d.sub("覆盖判定");
    d.para("在工程选定的目标面和机壳外水体上逐点计算。对每个采样点，先按镜头投影和视场裁剪，再检查光心到该点的视线是否被机体和参与计算的设备挡住。系统按能看见该点的有效环视相机台数统计盲区、单路区和重叠区。");
    d.para("目标面通过只表示所选面上的离散检查点均可见。距离机壳更近的点、任意两个检查点之间的空间，以及受实际能见度限制的区域仍需复核。近场计算排除被机体和参与计算的设备占用的实体点。");
    d.para("台数搜索先在离散安装候选内求解覆盖，再按照同一组近场约束比较位置和朝向。表中最少台数只适用于本次候选集与采样密度。视场误差、支架变更或安装偏移都可能改变结论。");
    d.sub("装机与水池复测");
    let rows = vec![
        vec![
            "机械安装".into(),
            "实测后端面与光心偏移，检查禁装区、线缆和出线方向".into(),
            "机位偏差、干涉清单".into(),
        ],
        vec![
            "水下标定".into(),
            "在工作介质中覆盖视场中心与边缘，保留独立验证点".into(),
            "内外参、验证误差".into(),
        ],
        vec![
            "贴壳检查".into(),
            "沿机首、机尾和两舷放置标靶，优先复测独占区和盲点".into(),
            "标靶坐标、可见路数".into(),
        ],
        vec![
            "同步拼接".into(),
            "移动标靶，检查重叠区同步、色差、视差及断流恢复".into(),
            "各路时间、错位与空洞".into(),
        ],
        vec![
            "补光验证".into(),
            "按水质、距离和亮度分组，观察明暗、眩光及回散".into(),
            "照度、图像与实测功耗".into(),
        ],
    ];
    d.table(
        &["复测项目", "实施方法", "留存依据"],
        &[16, 54, 30],
        &rows,
        &[1, 2],
    );
    d.para("报告中的水下画面来自三维仿真。实际曝光同步、耐压、图像清晰度及长时间运行稳定性需由实机试验确认。");
    if !options.caveats.is_empty() {
        d.sub("工程中的参数来源");
        for t in &options.caveats {
            d.note(t);
        }
    }
}
fn build(
    path: &Path,
    mut p: Project,
    hull: Arc<Mesh>,
    quality: usize,
    which: &[(usize, Settings)],
    stop: &Flag,
    status: &dyn Fn(String),
) -> Result<()> {
    p.validate()?;
    ensure!(
        !which.is_empty() && quality < QUALITY.len(),
        "请选择至少一个有效方案"
    );
    let mut pages = Doc::default();
    let mut overview = Overview::default();
    let body = Arc::new(crate::spatial::Bvh::new(&hull));
    let (_, device, queue) = verify::device()?;
    for (index, &(slot, s)) in which.iter().enumerate() {
        analysis::cancelled(stop)?;
        ensure!(slot < p.plans.len(), "方案编号无效");
        p.activate(slot);
        let update =
            |label: String| status(format!("{} / {}    {}", index + 1, which.len(), label));
        update("复核布局".to_string());
        let r = analysis::assess(body.clone(), p.plan(), &s, p.robot.scale(), stop, &update)
            .with_context(|| format!("{} 无法评估", p.base().name))?;
        overview.add(index, &p, &r, s);
        let sec = Section {
            idx: index,
            project: &p,
            s,
            r: &r,
        };
        update("整理台数和风险".to_string());
        sec.decision(&mut pages);
        analysis::cancelled(stop)?;
        update("绘制相机安装图".to_string());
        sec.cameras(&mut pages, &hull)?;
        sec.maps(&mut pages)?;
        analysis::cancelled(stop)?;
        update("绘制灯位图".to_string());
        sec.lamps(&mut pages, &hull, stop)?;
        update("渲染各路画面和融合投影".to_string());
        let mut g = Gpu::new(device.clone(), queue.clone(), &p, &hull, quality);
        sec.video(&mut pages, &mut g)?;
    }
    analysis::cancelled(stop)?;
    status("写入 Word 文件".into());
    endnotes(&mut pages, &overview);
    pages.prepend(overview.front(&p));
    pages.save(path)
}
fn select(p: &Project, slot: Option<usize>) -> Result<Vec<(usize, Settings)>> {
    if let Some(i) = slot {
        ensure!(i < p.plans.len(), "未找到第 {} 个方案", i + 1);
    }
    Ok(p.plans
        .iter()
        .enumerate()
        .filter(|(k, _)| slot.is_none_or(|s| s == *k))
        .map(|(k, plan)| (k, plan.scenario.settings))
        .collect())
}
pub fn generate(
    out: &Path,
    source: Option<&Path>,
    slot: Option<usize>,
    quality: usize,
) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let mut store = crate::store::Store::open_memory()?;
    let project = if let Some(f) = source {
        store.import(f)?
    } else {
        crate::samples::reference()?
    };
    let hull = Arc::new(crate::mesh::read_hull(
        project.robot.bytes(&store.assets)?,
        Some(project.robot.scale()),
    )?);
    let filename = slot.map_or_else(
        || "UW-Vision-Report.docx".to_string(),
        |i| format!("UW-Vision-{:02}.docx", i + 1),
    );
    let settings = select(&project, slot)?;
    build(
        &out.join(filename),
        project,
        hull,
        quality,
        &settings,
        &Default::default(),
        &|_| {},
    )
}
pub struct Export {
    worker: thread::JoinHandle<Result<PathBuf>>,
    progress: Arc<Mutex<String>>,
    stop: Flag,
}
impl Export {
    pub fn cancel(self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.worker.join();
    }
}
impl crate::app::Studio {
    pub fn word_report(&mut self, all: bool) {
        if self.word.is_some() {
            self.note("正在生成另一份报告");
            return;
        }
        let proj = self.state.project().clone();
        if proj.robot != self.gpu.last_robot {
            self.note("机体更新中，请稍后重试");
            return;
        }
        let name = if all {
            "UW-工程评估报告.docx".to_string()
        } else {
            format!(
                "UW-{}-{}台环视.docx",
                task_name(self.analysis.settings.task),
                proj.plan().count()
            )
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Word 文档", &["docx"])
            .set_file_name(name)
            .save_file()
        else {
            return;
        };
        let path = path.with_extension("docx");
        let sources = if all {
            select(&proj, None).unwrap_or_default()
        } else {
            vec![(proj.current, self.analysis.settings)]
        };
        let mesh = self.hull.clone();
        let quality = self.quality.min(1);
        let progress = Arc::new(Mutex::new("准备报告".to_owned()));
        let stop = Flag::default();
        let flag = stop.clone();
        let notify = progress.clone();
        let task =
            thread::Builder::new()
                .name("report".to_string())
                .spawn(move || -> Result<PathBuf> {
                    build(&path, proj, mesh, quality, &sources, &flag, &|msg| {
                        if let Ok(mut current) = notify.lock() {
                            *current = msg;
                        }
                    })?;
                    Ok(path)
                });
        match task {
            Ok(worker) => {
                self.word = Some(Export {
                    worker,
                    progress,
                    stop,
                })
            }
            Err(e) => self.warn(e.to_string()),
        }
    }
    pub fn word_status(&mut self, ctx: &egui::Context) {
        let Some(task) = self.word.as_ref() else {
            return;
        };
        if task.worker.is_finished() {
            let Some(report) = self.word.take() else {
                return;
            };
            match report.worker.join() {
                Ok(Ok(path)) => self.note(format!("已导出 Word 报告    {}", path.display())),
                Ok(Err(_)) if report.stop.load(Ordering::Relaxed) => self.note("已取消报告导出"),
                Ok(Err(e)) => self.warn(format!("报告未写入 · {e:#}")),
                Err(_) => self.warn("报告生成中断，原文件未更改"),
            }
        } else {
            let msg = task.progress.lock().map(|v| v.clone()).unwrap_or_default();
            let cancel = task.stop.load(Ordering::Relaxed);
            egui::Area::new(egui::Id::new("export-word"))
                .anchor(egui::Align2::CENTER_BOTTOM, [0., -18.])
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(crate::theme::BAR)
                        .stroke(egui::Stroke::new(1_f32, crate::theme::EDGE))
                        .corner_radius(7.)
                        .inner_margin(10.)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                crate::theme::sub(ui, format!("Word 报告     {msg}"));
                                if !cancel && crate::theme::chip(ui, "取消", false).clicked() {
                                    task.stop.store(true, Ordering::Relaxed);
                                }
                            });
                        });
                });
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }
}
