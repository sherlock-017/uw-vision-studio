//! Frozen-frame diagnostics on the same contributing pixels as the compositor.
//! Alpha encodes the slot *before* a hard seam decision, not a synthetic reference.
use crate::{app::*, model::MAX_CAM, sim::Stitch, theme::*};
use egui::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Tune {
    pub mode: usize,
    pub limit: f32,
    pub water: bool,
    pub gains: [[f32; 3]; MAX_CAM],
}
impl Default for Tune {
    fn default() -> Self {
        Self {
            mode: 0,
            limit: 30.,
            water: false,
            gains: [[1.; 3]; MAX_CAM],
        }
    }
}
#[derive(Default)]
struct Edge {
    count: usize,
    diff: f64,
    bad: usize,
    logs: [f64; 3],
    good: [usize; 3],
}
type Links = BTreeMap<(usize, usize), Edge>;
#[derive(Default)]
pub struct Metrics {
    pub domain: usize,
    pub valid: usize,
    pub multiple: usize,
    pub high: usize,
    mean: f64,
    p95: usize,
    links: Links,
    shift: Option<(usize, f32, f32)>,
}
impl Metrics {
    fn pct(&self, n: usize) -> String {
        pct(n, self.domain)
    }
}
fn pct(n: usize, d: usize) -> String {
    if d == 0 {
        return "—".into();
    }
    format!("{:.2}%", 100. * n as f64 / d as f64)
}
fn gains(links: &Links, start: Tune) -> Option<Tune> {
    let mut after = start;
    let mut any = false;
    for c in 0..3 {
        let mut cur = [0f64; MAX_CAM];
        for _ in 0..60 {
            let mut sum = [0f64; MAX_CAM];
            let mut count = [0f64; MAX_CAM];
            for (&(a, b), v) in links {
                if v.good[c] < 30 {
                    continue;
                }
                any = true;
                let w = (v.good[c] as f64).sqrt().min(220.);
                let d = v.logs[c] / v.good[c] as f64;
                sum[a] += w * (cur[b] - d);
                count[a] += w;
                sum[b] += w * (cur[a] + d);
                count[b] += w;
            }
            for i in 0..MAX_CAM {
                if count[i] > 0. {
                    cur[i] = 0.5 * cur[i] + 0.5 * sum[i] / count[i];
                }
            }
        }
        for (g, factor) in after.gains.iter_mut().zip(cur) {
            g[c] = (g[c] * factor.exp() as f32).clamp(0.65, 1.6);
        }
    }
    any.then_some(after)
}
fn gray(rgb: &[u8; 4]) -> f32 {
    (rgb[0] as f32 + 2. * rgb[1] as f32 + rgb[2] as f32) * 0.25
}
// Sparse local matching on textured 5×5 windows, ±4 output pixels. Require the
// same pair inside each patch; reject repeated patterns and weak texture.
fn parallax(
    a: &[[u8; 4]],
    b: &[[u8; 4]],
    width: usize,
    height: usize,
) -> Option<(usize, f32, f32)> {
    let mut shifts = vec![];
    let stride = (width / 68).max(8);
    for y in (7..height.saturating_sub(7)).step_by(stride) {
        'probe: for x in (7..width.saturating_sub(7)).step_by(stride) {
            let p = y * width + x;
            let (i, j) = (a[p][3], b[p][3]);
            if i == 0 || j == 0 || i == 255 || j == 255 {
                continue;
            }
            let mut ref_patch = [0f32; 25];
            let mut avg = 0.;
            for (h, v) in ref_patch.iter_mut().enumerate() {
                let q = (y + h / 5 - 2) * width + x + h % 5 - 2;
                if a[q][3] != i || b[q][3] != j {
                    continue 'probe;
                }
                *v = gray(&a[q]);
                avg += *v;
            }
            for v in &mut ref_patch {
                *v -= avg / 25.;
            }
            if ref_patch.iter().map(|v| v * v).sum::<f32>() < 25. * 36. {
                continue;
            }
            let mut best = f32::MAX;
            let mut next = f32::MAX;
            let mut distance = 0.;
            for dy in 0..9 {
                'match_pixel: for dx in 0..9 {
                    let mut sum = 0.;
                    let mut energy = 0.;
                    for (h, &v) in ref_patch.iter().enumerate() {
                        let q = (y + dy + h / 5 - 6) * width + x + dx + h % 5 - 6;
                        if b[q][3] != j {
                            continue 'match_pixel;
                        }
                        let t = v - gray(&b[q]);
                        sum += t;
                        energy += t * t;
                    }
                    let score = (energy - sum * sum / 25.).max(0.);
                    if score < best {
                        next = best;
                        best = score;
                        distance = (dx as f32 - 4.).hypot(dy as f32 - 4.);
                    } else if score < next {
                        next = score;
                    }
                }
            }
            if next < f32::MAX && best < next * 0.86 && best < 25. * 225. {
                shifts.push(distance);
            }
        }
    }
    shifts.sort_by(f32::total_cmp);
    let n = shifts.len();
    if n < 4 {
        None
    } else {
        Some((n, shifts[n / 2], shifts[n * 9 / 10]))
    }
}
pub fn evaluate(
    input: &[Vec<u8>; 2],
    w: u32,
    h: u32,
    tune: Tune,
) -> anyhow::Result<(Metrics, ColorImage)> {
    let n = w as usize * h as usize;
    anyhow::ensure!(
        input.iter().all(|v| v.len() == n * 4),
        "融合画面尺寸发生变化，请重新检测"
    );
    let mut result = Metrics::default();
    let mut hist = [0usize; 256];
    let mut img = ColorImage::filled([w as usize, h as usize], BAR);
    let a = input[0].as_chunks::<4>().0;
    let b = input[1].as_chunks::<4>().0;
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if x[3] == 255 {
            img.pixels[i] = rgb(0x56657a);
            continue;
        }
        result.domain += 1;
        if x[3] == 0 {
            img.pixels[i] = rgb(0x11141a);
            continue;
        }
        result.valid += 1;
        if y[3] == 0 {
            img.pixels[i] = rgb(0x335275);
            continue;
        }
        let ix = x[3] as usize - 1;
        let iy = y[3] as usize - 1;
        anyhow::ensure!(ix < MAX_CAM && iy < MAX_CAM && ix != iy, "融合来源编号异常");
        let (x, y) = if ix < iy { (x, y) } else { (y, x) };
        let diff = (0..3).map(|k| x[k].abs_diff(y[k]) as usize).sum::<usize>() as f64 / 3.;
        let t = diff >= tune.limit as f64;
        let age = result.links.entry((ix.min(iy), ix.max(iy))).or_default();
        age.count += 1;
        age.diff += diff;
        age.bad += usize::from(t);
        for k in 0..3 {
            if (14..=241).contains(&x[k]) && (14..=241).contains(&y[k]) {
                let log = (x[k] as f64 / y[k] as f64).ln();
                if log.abs() < 0.62 {
                    age.good[k] += 1;
                    age.logs[k] += log;
                }
            }
        }
        result.multiple += 1;
        result.mean += diff;
        result.high += usize::from(t);
        hist[diff.round() as usize] += 1;
        img.pixels[i] = if t {
            rgb(0xfa625d)
        } else if diff > tune.limit as f64 * 0.5 {
            AMBER
        } else {
            rgb(0x239d93)
        };
    }
    result.mean /= result.multiple.max(1) as f64;
    let mut acc = 0;
    for (d, v) in hist.iter().enumerate() {
        acc += v;
        if acc * 100 >= result.multiple * 95 {
            result.p95 = d;
            break;
        }
    }
    result.shift = parallax(a, b, w as usize, h as usize);
    Ok((result, img))
}
pub struct Review {
    stats: Metrics,
    texture: TextureHandle,
    frame: TextureHandle,
    mode: usize,
    tune: Tune,
    stamp: f32,
    inspect: usize,
    before: Option<(f64, usize)>,
    recheck: bool,
    prior_play: bool,
    warning: String,
}
fn capture(app: &Studio, ctx: &Context) -> anyhow::Result<Review> {
    let g = &app.gpu;
    let raw = g.contributors(app.view.sources)?;
    let tune = app.view.blend;
    let (stats, map) = evaluate(&raw, g.views.w, g.views.h, tune)?;
    let screen = crate::verify::read(&g.d, &g.q, &g.views.tex, 2)?;
    let texture = ctx.load_texture("seam check", map, TextureOptions::LINEAR);
    let frame = ctx.load_texture(
        "fusion reference",
        ColorImage::from_rgba_unmultiplied([g.views.w as usize, g.views.h as usize], &screen),
        TextureOptions::LINEAR,
    );
    Ok(Review {
        stats,
        texture,
        frame,
        mode: 0,
        tune,
        stamp: app.media.frame(app.sim.pose, app.sim.clock().t).1,
        inspect: 0,
        before: None,
        recheck: false,
        prior_play: app.sim.clock().playing,
        warning: String::new(),
    })
}

impl Review {
    fn show(&mut self, app: &mut Studio, ctx: &Context) -> (bool, Option<[f32; 2]>) {
        let w = (ctx.content_rect().width() - 84.).clamp(805., 1160.);
        let h = (ctx.content_rect().height() - 86.).clamp(422., 766.);
        let mut close = false;
        let mut seek = None;
        let m=Modal::new(Id::new("seams")).frame(Frame::new().fill(PANEL).inner_margin(19.).corner_radius(10.).stroke(Stroke::new(1_f32,EDGE))).show(ctx,|ui|{
            ui.set_width(w);
            let head=pad_row(ui,35.);
            strong(ui.painter(),head.left_center(),Align2::LEFT_CENTER,"拼接质量",18.,TEXT);
            let name=match app.view.stitch{Stitch::Depth=>"深度",Stitch::Bowl=>"碗面",Stitch::Flat=>"鸟瞰",Stitch::Sphere=>"球面",Stitch::Ring=>"环带"};
            txt(ui.painter(),head.left_center()+vec2(120.,0.),Align2::LEFT_CENTER,format!("{name}  ·  {:.2} s  ·  {} × {}  ·  单帧复核",self.stamp,self.texture.size()[0],self.texture.size()[1]),13.,SUB);
            if command(ui,rect(head.right()-32.,head.top(),32.,32.),"seam-close",Some(Icon::Close),"",Tone::Quiet).clicked(){close=true;}
            let stats=&self.stats;
            let gutter=pad_row(ui,63.);
            let mean=if stats.multiple>0{format!("{:.1} / {}",stats.mean,stats.p95)}else{"—".into()};
            let shift=stats.shift.map_or("样本不足".into(),|(_,p,q)|format!("{p:.1} / {q:.1} px"));
            for (i,(t,v,c)) in [
                ("有输入",stats.pct(stats.valid),MINT),
                ("双路及以上",stats.pct(stats.multiple),BLUE),
                ("重叠区高色差",pct(stats.high,stats.multiple),AMBER),
                ("色差均值 / P95",mean,TEXT),
                ("位移中位 / P90",shift,TEXT)
            ].into_iter().enumerate(){
                let at=gutter.left_top()+vec2(gutter.width()*i as f32/5.,6.);
                txt(ui.painter(),at,Align2::LEFT_TOP,t,12.5,SUB);
                strong(ui.painter(),at+vec2(0.,22.),Align2::LEFT_TOP,v,17.,c);
            }
            let center=pad_row(ui,h-145.);
            let side=rect(center.right()-302.,center.top(),302.,center.height());
            let left=Rect::from_min_max(center.min,pos2(side.left()-16.,side.bottom()));
            let bar=rect(left.left(),left.top(),left.width(),32.);
            if let Some(i)=segment(ui,bar,"seam-tab",&["色差分布","当前融合","相机配对","指标说明"],self.mode){self.mode=i;}
            let main=Rect::from_min_max(left.min+vec2(0.,40.),left.max);
            let mut area=child(ui,main,"seam-body");
            if self.mode<2{
                let preview=Rect::from_min_max(main.min,main.max-vec2(0.,69.));
                area.painter().rect_filled(preview,6,BAR);
                let fit=image_rect(preview,app.gpu.views.aspect());
                pic(area.painter(),fit,if self.mode==0{self.texture.id()}else{self.frame.id()});
                let hit=hit(&mut area,fit,"seam-find").on_hover_text("单击返回融合画面并定位这一个像素的原图来源");
                if hit.clicked()&&let Some(pos)=hit.interact_pointer_pos(){
                    let q=(pos-fit.min)/fit.size();seek=Some([q.x,q.y]);close=true;
                }
                let mut legend=child(ui,Rect::from_min_max(preview.left_bottom()+vec2(0.,6.),left.max),"legend");legend.spacing_mut().item_spacing.y=3.;
                if self.mode==0{
                    legend.horizontal_wrapped(|row|{for (c,t) in [(0x56657a,"机身"),(0x11141a,"无输入"),(0x335275,"单路"),(0x239d93,"接近"),(0xffbf69,"有差异"),(0xfa625d,"高色差")]{
                        let (m,_)=row.allocate_exact_size(vec2(11.,11.),Sense::hover());row.painter().rect_filled(m,2,rgb(c));row.label(t);
                    }});
                }
                sub(&mut legend,"单击像素查看来源。高色差可能来自视差、照明或标定偏差。");
            }else if self.mode==2{
                let mut links:Vec<_>=stats.links.iter().collect();
                links.sort_by_key(|(_,v)|std::cmp::Reverse(v.bad));
                ScrollArea::vertical().id_salt("pairs").show(&mut area,|ui|{
                    if links.is_empty(){sub(ui,"本帧没有可比较的双路输入。");}
                    for (i,(&(a,b),link)) in links.into_iter().enumerate(){
                        let row=pad_row(ui,31.);
                        if i%2==0{ui.painter().rect_filled(row,3,BAR);}
                        let p=app.state.plan();
                        let name=|slot:usize|p.units.get(slot).map_or("?",|u|u.id.as_str());
                        for (j,t) in [format!("{} × {}",name(a),name(b)),format!("{} px",link.count),format!("均差 {:.1}",link.diff/link.count as f64),format!("高差 {}",pct(link.bad,link.count))].into_iter().enumerate(){
                            txt(ui.painter(),row.left_center()+vec2(row.width()*[0.012,0.24,0.5,0.736][j],0.),Align2::LEFT_CENTER,t,12.,if j==3{AMBER}else{TEXT});
                        }
                    }
                });
            }else{
                ScrollArea::vertical().id_salt("notes").show(&mut area,|ui|{
                    title(ui,"如何解读当前帧");
                    sub(ui,format!("共 {} 个非机身像素，其中 {} 个有有效来源，{} 个可比较两路。重叠按接缝处理前的两路最高投影权重计算。",stats.domain,stats.valid,stats.multiple));
                    sub(ui,format!("色差为两路校色后 R、G、B 绝对差的均值，量程 0 至 255。当前阈值 {:.0}。高色差占比的分母是重叠像素。",self.tune.limit));
                    sub(ui,format!("局部匹配使用去均值 5 × 5 灰度窗口，在同一对输入内搜索 ±4 像素，保留 {} 个可信样本。仅提示屏幕局部平移，远处大视差和弱纹理可能漏检。",stats.shift.map_or(0,|v|v.0)));
                    sub(ui,"校色时剔除过暗、过曝和差异过大的通道，在每对镜头的剩余重叠像素上估计相对增益，限制在 0.65 到 1.60 倍。自动校色不改变原始输入。");
                    sub(ui,"自适应模式在高差处优先取主视图，可能暴露切缝。增强水体增加灯路消光、机身包络遮光和近镜亮雾，仅影响三维光照。");
                });
            }
            plate(ui.painter(),side,BAR);
            let mut side_ui=child(ui,side.shrink(12.),"sync-color");
            ScrollArea::vertical().id_salt("gain-controls").auto_shrink([false,false]).show(&mut side_ui,|ui|{
                title(ui,"融合设置");
                let s=pad_row(ui,32.);
                if let Some(i)=segment(ui,s,"seam-algo",&["加权","自适应","主路优先"],app.view.blend.mode){app.view.blend.mode=i;}
                ui.horizontal(|ui|{ui.label("色差阈值");ui.add(DragValue::new(&mut app.view.blend.limit).speed(0.25).range(1.0..=180.));});
                ui.checkbox(&mut app.view.blend.water,"增强水体与灯光衰减");
                line(ui);title(ui,"重叠区校色");
                let b=pad_row(ui,33.);
                if command(ui,b,"auto-gain",Some(Icon::Spark),"计算增益并复测",Tone::Secondary).clicked(){
                    if let Some(next)=gains(&stats.links,self.tune){
                        app.view.blend.gains=next.gains;self.warning.clear();self.recheck=true;
                    }else{self.warning="可用重叠像素不足，未改变增益".into();}
                }
                let units=&app.state.plan().units;
                if !units.is_empty(){
                    let cameras:Vec<usize>=units.iter().enumerate().filter_map(|(i,u)|(u.enabled&&!u.main).then_some(i)).collect();
                    if !cameras.is_empty(){
                        if !cameras.contains(&self.inspect){self.inspect=cameras[0];}
                        ComboBox::from_id_salt("adjust-color").width(ui.available_width()).selected_text(format!("{}  {}",units[self.inspect].id,short(&units[self.inspect].label,12))).show_ui(ui,|ui|{
                            for i in cameras {ui.selectable_value(&mut self.inspect,i,format!("{}  {}",units[i].id,short(&units[i].label,12)));}
                        });
                        let values=&mut app.view.blend.gains[self.inspect];
                        for (v,label) in values.iter_mut().zip(["R","G","B"]){
                            ui.horizontal(|ui|{ui.label(label);ui.add(Slider::new(v,0.65..=1.6).fixed_decimals(3));});
                        }
                    }
                }
                if ui.button("所有通道恢复原色").clicked(){app.view.blend.gains=[[1.;3];MAX_CAM];}
                if !self.warning.is_empty(){tag(ui,&self.warning,AMBER);}
                if let Some((prev,n))=self.before && n>0 && stats.multiple>0{
                    tag(ui,format!("平均色差   {prev:.1} → {:.1}",stats.mean),if prev>=stats.mean{MINT}else{AMBER});
                }
            });
            let foot=pad_row(ui,33.);
            if command(ui,rect(foot.right()-136.,foot.top(),136.,32.),"seam-apply",Some(Icon::Check),"应用并复测",Tone::Primary).clicked(){self.recheck=true;}
            let label=if self.tune!=app.view.blend{"参数已修改，点击复测刷新冻结帧。"}else{"设置应用于当前画面和导出。机位切换后重新校色。"};
            txt(ui.painter(),foot.left_center(),Align2::LEFT_CENTER,label,12.5,SUB);
        });
        (close || m.should_close(), seek)
    }
}
impl Studio {
    pub fn quality_start(&mut self, ctx: &Context) {
        if self.flow.frame_pair.is_some() {
            self.note("请先关闭双方案对比，再检查单帧拼接质量");
            return;
        }
        match capture(self, ctx) {
            Ok(r) => {
                self.sim.control().playing = false;
                self.seams = Some(r);
            }
            Err(e) => self.warn(e.to_string()),
        }
    }
    pub fn seam_dialog(&mut self, ctx: &Context) {
        let Some(mut review) = self.seams.take() else {
            return;
        };
        if review.recheck {
            match capture(self, ctx) {
                Ok(mut fresh) => {
                    fresh.before = Some((review.stats.mean, review.stats.multiple));
                    fresh.mode = review.mode;
                    fresh.prior_play = review.prior_play;
                    fresh.inspect = review.inspect;
                    review = fresh;
                }
                Err(e) => {
                    review.warning = e.to_string();
                    review.recheck = false;
                }
            }
        }
        let (close, inspect) = review.show(self, ctx);
        if close {
            if let Some(uv) = inspect {
                self.inspect_source(uv);
            } else {
                self.sim.control().playing = review.prior_play;
            }
            self.dirty = true;
        } else {
            if review.recheck {
                self.dirty = true;
                ctx.request_repaint();
            }
            self.seams = Some(review);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matching_pairs_exclude_hull_and_singletons() {
        let mut x = [100, 100, 100, 1].repeat(105);
        let mut y = [72, 72, 72, 2].repeat(105);
        x[3] = 255;
        y[3] = 255;
        x[7] = 0;
        y[7] = 0;
        y[11] = 0;
        let (m, _) = evaluate(&[x, y], 15, 7, Tune::default()).unwrap();
        assert_eq!((m.domain, m.valid, m.multiple), (104, 103, 102));
        assert_eq!(m.p95, 28);
        let t = gains(&m.links, Tune::default()).unwrap();
        assert!((t.gains[0][1] * 100. - t.gains[1][1] * 72.).abs() < 0.01);
        assert_eq!(t.gains[2], [1.; 3]);
    }
}
