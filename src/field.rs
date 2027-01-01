//! Bounded statistics for the aligner and recorded frame groups. Never pass a
//! URL, file path, credential or unrestricted decoder log to a field report.
use crate::{
    decoder::{DECODERS, Session, TOLERANCE},
    gpu::QUALITY,
    model::Plan,
    record::Replay,
};
use anyhow::Result;
use std::{fmt::Write as _, path::Path};

#[derive(Default)]
struct Distribution {
    count: u64,
    upper: Vec<u64>,
    max: u64,
}
impl Distribution {
    fn push(&mut self, dt: u64) {
        if self.upper.is_empty() {
            self.upper
                .resize((TOLERANCE * 2).div_ceil(100) as usize + 1, 0);
        }
        let k = dt.div_ceil(100).min(self.upper.len() as u64 - 1) as usize;
        self.upper[k] += 1;
        self.count += 1;
        self.max = self.max.max(dt);
    }
    fn p95_ms(&self) -> Option<f64> {
        if self.count == 0 {
            return None;
        }
        let mut n = (self.count * 95).div_ceil(100);
        for (i, &v) in self.upper.iter().enumerate() {
            if n <= v {
                // A bin upper bound must never exceed the observed maximum.
                return Some(((i as u64 * 100).min(self.max)) as f64 / 1000.);
            }
            n -= v;
        }
        None
    }
    fn max_ms(&self) -> Option<f64> {
        (self.count > 0).then_some(self.max as f64 * 0.001)
    }
}
#[derive(Default)]
struct Line {
    valid: u64,
    run: u64,
    worst: u64,
    gaps: u64,
    delta: Distribution,
}
impl Line {
    fn accept(&mut self, t: u64, stamp: Option<u64>) {
        if let Some(pts) = stamp {
            self.valid += 1;
            self.run = 0;
            self.delta.push(pts.abs_diff(t));
        } else {
            self.gaps += u64::from(self.run == 0);
            self.run += 1;
            self.worst = self.run.max(self.worst);
        }
    }
}
#[derive(Default)]
pub struct Audit {
    tolerance_ms: Option<u64>,
    lines: Vec<Option<Line>>,
    groups: u64,
    complete: u64,
    empty: u64,
    between: Distribution,
    start: Option<u64>,
    last: u64,
}
fn ms(v: Option<f64>) -> String {
    v.map_or_else(|| "—".into(), |x| format!("{x:.1} ms"))
}
impl Audit {
    pub fn new(active: impl Iterator<Item = bool>) -> Self {
        Self {
            lines: active.map(|a| a.then(Line::default)).collect(),
            ..Default::default()
        }
    }
    pub fn with_tolerance(mut self, tolerance_ms: u64) -> Self {
        self.tolerance_ms = Some(tolerance_ms);
        self
    }
    pub fn tolerance_ms(&self) -> u64 {
        self.tolerance_ms.unwrap_or(TOLERANCE / 1000)
    }
    pub fn observe(&mut self, group: u64, stamps: impl Iterator<Item = Option<u64>>, elapsed: u64) {
        let mut selected = 0;
        let mut available = 0;
        let mut lo = u64::MAX;
        let mut hi = 0;
        self.start.get_or_insert(elapsed);
        self.last = elapsed;
        for (line, stamp) in self.lines.iter_mut().zip(stamps) {
            let Some(c) = line else {
                continue;
            };
            selected += 1;
            c.accept(group, stamp);
            if let Some(t) = stamp {
                lo = lo.min(t);
                hi = hi.max(t);
                available += 1;
            }
        }
        self.groups += 1;
        self.complete += u64::from(available > 0 && selected == available);
        self.empty += u64::from(available == 0);
        if available >= 2 {
            self.between.push(hi - lo);
        }
    }
    pub fn replay(a: &Replay, p: &Plan) -> Self {
        let mut ledger = Self::new(
            p.units
                .iter()
                .enumerate()
                .map(|(i, u)| u.enabled && a.included(i)),
        );
        ledger.tolerance_ms = Some(a.tolerance_ms);
        for r in &a.rows {
            ledger.observe(r.position_us, r.camera_pts.iter().copied(), r.t_us);
        }
        ledger
    }
    pub fn active_count(&self) -> usize {
        self.lines.iter().flatten().count()
    }
    pub fn headline(&self, replay: bool) -> String {
        if self.groups == 0 {
            return "等待第一组时间戳".into();
        }
        let scope = if replay {
            "整段录像"
        } else {
            "本次接入"
        };
        format!(
            "{scope}    {} 组    ·    齐帧 {}/{}    ·    路间时差 P95 {}    最大 {}",
            self.groups,
            self.complete,
            self.groups,
            ms(self.between.p95_ms()),
            ms(self.between.max_ms())
        )
    }
    pub fn tip(&self, i: usize) -> Option<String> {
        let ch = self.lines.get(i)?.as_ref()?;
        Some(format!(
            "有效 {} 组    缺失 {} 组\n连续缺失最长 {} 组    时差绝对值 P95 {}",
            ch.valid,
            self.groups - ch.valid,
            ch.worst,
            ms(ch.delta.p95_ms())
        ))
    }
    pub fn summary(&self, session: Option<&Session>, p: &Plan, q: usize) -> Summary {
        let (_, w, h, hz) = QUALITY[q];
        let mode = session.map_or("录像索引", |s| if s.live { "RTSP" } else { "视频文件" });
        let span = self.last.saturating_sub(self.start.unwrap_or(0));
        let channels = self
            .lines
            .iter()
            .enumerate()
            .filter_map(|(i, line)| {
                let line = line.as_ref()?;
                let status = session.and_then(|s| s.info(i));
                let binding = session.and_then(|s| s.binding(i));
                Some(Channel {
                    id: p.units.get(i)?.id.clone(),
                    offset_ms: binding.map(|b| b.offset),
                    backend: status
                        .as_ref()
                        .map_or_else(|| "录像".to_owned(), |s| s.backend.clone()),
                    decoded: status.as_ref().map(|s| s.count),
                    skipped: status.as_ref().map(|s| s.dropped),
                    reconnects: status.as_ref().map(|s| s.restarts),
                    valid_groups: line.valid,
                    missing_groups: self.groups - line.valid,
                    gaps: line.gaps,
                    longest_gap_groups: line.worst,
                    abs_error_p95_ms: line.delta.p95_ms(),
                    abs_error_max_ms: line.delta.max_ms(),
                })
            })
            .collect();
        Summary {
            version: env!("CARGO_PKG_VERSION"),
            mode,
            output: [w, h],
            output_cap_fps: hz,
            decoder_requested: session.map(|s| DECODERS[s.backend]),
            network_buffer_ms: session.filter(|s| s.live).map(|s| s.late_ms),
            tolerance_ms: self.tolerance_ms(),
            groups: self.groups,
            complete_groups: self.complete,
            empty_groups: self.empty,
            first_to_last_ms: span as f64 * 0.001,
            observed_groups_per_second: if self.groups > 1 && span > 0 {
                Some((self.groups - 1) as f64 * 1e6 / span as f64)
            } else {
                None
            },
            groups_with_two_or_more: self.between.count,
            spread_p95_ms: self.between.p95_ms(),
            spread_max_ms: self.between.max_ms(),
            channels,
            scope: if session.is_none() {
                "仅统计录制时选中的输入，缺少选择信息的旧录像按布局启用的机位计数。输出上限为所选画质上限。"
            } else {
                "自接入或上次文件定位起，统计已绑定并启用的机位，包括启动和缺帧。计时包含中途暂停。"
            },
            definition: "组误差按各路修正时间与组时间的绝对差统计。路间时差为至少两路有效时的最大时间减最小时间。P95 按 0.1 ms 向上分箱。软件时间差不能验证曝光同步。",
        }
    }
}

#[derive(serde::Serialize)]
pub struct Summary {
    version: &'static str,
    mode: &'static str,
    output: [u32; 2],
    output_cap_fps: u32,
    decoder_requested: Option<&'static str>,
    network_buffer_ms: Option<u64>,
    tolerance_ms: u64,
    groups: u64,
    complete_groups: u64,
    empty_groups: u64,
    first_to_last_ms: f64,
    observed_groups_per_second: Option<f64>,
    groups_with_two_or_more: u64,
    spread_p95_ms: Option<f64>,
    spread_max_ms: Option<f64>,
    channels: Vec<Channel>,
    scope: &'static str,
    definition: &'static str,
}
#[derive(serde::Serialize)]
struct Channel {
    id: String,
    offset_ms: Option<i64>,
    backend: String,
    decoded: Option<usize>,
    skipped: Option<usize>,
    reconnects: Option<usize>,
    valid_groups: u64,
    missing_groups: u64,
    gaps: u64,
    longest_gap_groups: u64,
    abs_error_p95_ms: Option<f64>,
    abs_error_max_ms: Option<f64>,
}
fn csv_text(s: &str) -> String {
    let raw = s.replace(['\n', '\r', '\t'], " ").replace('"', "\"\"");
    let guard = if raw.trim_start().starts_with(['@', '=', '+', '-']) {
        "'"
    } else {
        ""
    };
    format!("\"{guard}{raw}\"")
}
fn number<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(String::new, |v| v.to_string())
}
fn dec(v: Option<f64>) -> String {
    v.map_or_else(String::new, |x| format!("{x:.3}"))
}
impl Summary {
    fn csv(&self) -> String {
        let mut out = String::from(
            "\u{feff}UW Vision Studio,来源,宽,高,画质上限fps,解码设置,缓存ms,容差ms,组数,齐帧组,空组,采集跨度ms,实测组每秒,至少两路有效组,路间时差P95毫秒,路间时差最大毫秒\r\n",
        );
        writeln!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{:.3},{},{},{},{}\r",
            self.version,
            self.mode,
            self.output[0],
            self.output[1],
            self.output_cap_fps,
            self.decoder_requested.unwrap_or(""),
            number(self.network_buffer_ms),
            self.tolerance_ms,
            self.groups,
            self.complete_groups,
            self.empty_groups,
            self.first_to_last_ms,
            dec(self.observed_groups_per_second),
            self.groups_with_two_or_more,
            dec(self.spread_p95_ms),
            dec(self.spread_max_ms)
        )
        .unwrap();
        out.push_str("\r\n机位,偏移ms,实际解码,已解码,跳过,重连,有效组,缺失组,缺失段数,最长连续缺失组,相对组时间误差P95毫秒,最大绝对误差毫秒\r\n");
        for ch in &self.channels {
            writeln!(
                out,
                "{},{},{},{},{},{},{},{},{},{},{},{}\r",
                csv_text(&ch.id),
                number(ch.offset_ms),
                csv_text(&ch.backend),
                number(ch.decoded),
                number(ch.skipped),
                number(ch.reconnects),
                ch.valid_groups,
                ch.missing_groups,
                ch.gaps,
                ch.longest_gap_groups,
                dec(ch.abs_error_p95_ms),
                dec(ch.abs_error_max_ms)
            )
            .unwrap();
        }
        writeln!(
            out,
            "\r\n统计范围,{}\r\n指标说明,{}\r",
            csv_text(self.scope),
            csv_text(self.definition)
        )
        .unwrap();
        out
    }
    pub fn write(&self, file: &Path) -> Result<()> {
        let data = if file
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            serde_json::to_vec_pretty(self)?
        } else {
            self.csv().into_bytes()
        };
        crate::archive::write_all(file, &data)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn group_error_and_intercamera_span_are_distinct() {
        let mut log = Audit::new([true, false, true].into_iter());
        for (i, arr) in [
            [Some(20_000), None, Some(60_000)],
            [Some(80_000), None, None],
            [None, None, None],
            [Some(159_999), None, Some(160_000)],
        ]
        .into_iter()
        .enumerate()
        {
            let t = (i as u64 + 1) * 40000;
            log.observe(t, arr.into_iter(), t);
        }
        let p = crate::samples::reference().unwrap();
        let s = log.summary(None, p.plan(), 1);
        assert_eq!(
            (s.complete_groups, s.empty_groups, s.groups_with_two_or_more),
            (2, 1, 2)
        );
        assert_eq!(s.spread_max_ms, Some(40.0));
        assert_eq!(s.spread_p95_ms, Some(40.0));
        assert_eq!(s.channels.len(), 2);
        assert_eq!(s.channels[0].abs_error_max_ms, Some(20.0));
        assert_eq!(s.channels[1].longest_gap_groups, 2);
        assert_eq!(s.observed_groups_per_second, Some(25.0));
        assert!(s.csv().contains("40.000"));
        assert_eq!(csv_text(" =1+1"), "\"' =1+1\"");
    }
    #[test]
    fn percentile_never_exceeds_a_non_round_maximum() {
        let mut measured = Distribution::default();
        measured.push(37178);
        assert_eq!(measured.p95_ms(), Some(37.178));
        for i in 0..110 {
            measured.push(i * 101);
        }
        assert!(measured.p95_ms() < measured.max_ms());
    }
    #[test]
    fn unavailable_is_not_zero_and_dropouts_count_runs() {
        let mut log = Audit::new([true].into_iter());
        for (i, v) in [None, None, Some(20000), None].into_iter().enumerate() {
            log.observe(20000, std::iter::once(v), i as u64);
        }
        assert!(log.between.p95_ms().is_none());
        let line = log.lines[0].as_ref().unwrap();
        assert_eq!(line.delta.p95_ms(), Some(0.0));
        assert_eq!((line.gaps, line.run, line.worst), (2, 1, 2));
    }
}
