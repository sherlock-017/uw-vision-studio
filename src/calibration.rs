//! In-water intrinsics from independently known rays and observed pixels.
//! The optical frame is right/down/forward; x,y,z are NOT vehicle coordinates.
use crate::model::Calibration;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Port {
    pub air: [f32; 2],
    pub ratio: f32,
}
impl Port {
    pub fn valid(&self) -> bool {
        self.air.iter().all(|a| (1.0..=180.).contains(a)) && (1.001..=1.6).contains(&self.ratio)
    }
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Residuals {
    pub train: usize,
    pub test: usize,
    pub rms: f32,
    pub holdout: Option<f32>,
    pub p95: f32,
    pub max: f32,
    pub max_angle: f32,
}
#[derive(Deserialize)]
struct Point {
    x: f64,
    y: f64,
    z: f64,
    u: f64,
    v: f64,
    #[serde(default)]
    check: u8,
}
#[derive(Clone, Copy)]
struct Obs {
    dir: [f64; 2],
    a: f64,
    p: [f64; 2],
    held: bool,
}
type Params = [f64; 8];
fn invert(mut a: [[f64; 8]; 8], mut b: Params) -> Option<Params> {
    for k in 0..8 {
        let i = (k..8).max_by(|&x, &y| a[x][k].abs().total_cmp(&a[y][k].abs()))?;
        a.swap(i, k);
        b.swap(i, k);
        let pivot = a[k][k];
        if pivot.abs() < 1e-13 {
            return None;
        }
        for x in &mut a[k][k..] {
            *x /= pivot;
        }
        b[k] /= pivot;
        for j in 0..8 {
            if j == k {
                continue;
            }
            let f = a[j][k];
            let mut s = k;
            while s < 8 {
                a[j][s] -= f * a[k][s];
                s += 1;
            }
            b[j] -= f * b[k];
        }
    }
    Some(b)
}
fn residual(data: Obs, c: Params) -> ([f64; 2], [Params; 2]) {
    let a = data.a;
    let t = a * a;
    let powers = [a * t, a * t * t, a * t * t * t, a * t * t * t * t];
    let r = a + (0..4).map(|k| powers[k] * c[4 + k]).sum::<f64>();
    let mut jac = [[0.; 8]; 2];
    let mut diff = [0.; 2];
    for axis in 0..2 {
        let dir = data.dir[axis];
        let focal = c[axis];
        jac[axis][axis] = r * dir;
        jac[axis][axis + 2] = 1.;
        for j in 0..4 {
            jac[axis][j + 4] = focal * dir * powers[j];
        }
        let v = c[2 + axis] + focal * dir * r;
        diff[axis] = data.p[axis] - v;
    }
    (diff, jac)
}
fn error(obs: Obs, c: Params) -> f64 {
    let (v, _) = residual(obs, c);
    v[0].hypot(v[1])
}
fn fit(data: &[Obs], w: u32, h: u32) -> Result<(Calibration, Residuals)> {
    let obs: Vec<_> = data.iter().copied().filter(|v| !v.held).collect();
    ensure!(
        obs.len() >= 20,
        "至少需要 20 个拟合点，独立验证点不计入其中"
    );
    let max_a = obs.iter().map(|v| v.a).fold(0., f64::max);
    let mut span = [0f64; 4];
    for v in &obs {
        for i in 0..2 {
            let q = v.dir[i] * v.a;
            let j = i * 2 + usize::from(q > 0.);
            span[j] = span[j].max(q.abs());
        }
    }
    ensure!(
        span.iter().all(|&v| v > 0.04) && max_a > 0.22,
        "已知方向应覆盖光轴四周和多个离轴角度"
    );
    let mut c = [
        w as f64 * 0.5,
        h as f64 * 0.5,
        w as f64 * 0.5,
        h as f64 * 0.5,
        0.,
        0.,
        0.,
        0.,
    ];
    // Estimate each scale from the observed rays first.
    for j in 0..2 {
        let mut ratios: Vec<_> = obs
            .iter()
            .filter_map(|v| {
                let q = v.dir[j] * v.a;
                (q.abs() > 0.08).then_some((v.p[j] - c[j + 2]) / q)
            })
            .filter(|v| v.is_finite() && *v > 0.)
            .collect();
        ratios.sort_unstable_by(f64::total_cmp);
        ensure!(
            ratios.len() >= 4,
            "点位不足或方向错误。相机坐标要求右、下、前为正"
        );
        c[j] = ratios[ratios.len() / 2];
    }
    let mut lambda = 1e-5;
    let cost = |c: Params| {
        obs.iter()
            .map(|&v| {
                let e = error(v, c);
                if e <= 3. { e * e } else { 6. * e - 9. }
            })
            .sum::<f64>()
    };
    for _ in 0..80 {
        let mut mat = [[0.; 8]; 8];
        let mut rhs = [0.; 8];
        for &v in &obs {
            let (diff, jac) = residual(v, c);
            let scale = 3. / diff[0].hypot(diff[1]).max(3.);
            for j in 0..8 {
                rhs[j] += scale * (jac[0][j] * diff[0] + jac[1][j] * diff[1]);
                for k in 0..8 {
                    mat[j][k] += scale * (jac[0][j] * jac[0][k] + jac[1][j] * jac[1][k]);
                }
            }
        }
        // Reject unobservable directions even when damping hides the singularity.
        let normalized = std::array::from_fn(|i| {
            std::array::from_fn(|j| mat[i][j] / (mat[i][i] * mat[j][j]).sqrt().max(1e-16))
        });
        ensure!(
            invert(normalized, [1.; 8]).is_some(),
            "点位退化，请增加不同半径和方向的测量"
        );
        for (i, row) in mat.iter_mut().enumerate() {
            row[i] += lambda * row[i].max(1.);
        }
        let d = invert(mat, rhs).ok_or_else(|| anyhow::anyhow!("标定矩阵退化"))?;
        let next = std::array::from_fn(|i| c[i] + d[i]);
        let improve = cost(c) - cost(next);
        if improve >= 0. {
            c = next;
            lambda = (lambda * 0.25).max(1e-13);
            if improve < 1e-12 {
                break;
            }
        } else {
            lambda *= 10.;
            if lambda > 1e10 {
                break;
            }
        }
    }
    let k = Calibration {
        width: w,
        height: h,
        fx: c[0] as f32,
        fy: c[1] as f32,
        cx: c[2] as f32,
        cy: c[3] as f32,
        k: std::array::from_fn(|i| c[i + 4] as f32),
    };
    k.validate(w, h)?;
    let fitted = [k.fx, k.fy, k.cx, k.cy, k.k[0], k.k[1], k.k[2], k.k[3]].map(|x| x as f64);
    let rms = |held: bool| {
        let vals: Vec<_> = data
            .iter()
            .filter(|v| v.held == held)
            .map(|&v| error(v, fitted).powi(2))
            .collect();
        (!vals.is_empty()).then(|| (vals.iter().sum::<f64>() / vals.len() as f64).sqrt() as f32)
    };
    let mut all: Vec<_> = data.iter().map(|&v| error(v, fitted)).collect();
    all.sort_unstable_by(f64::total_cmp);
    Ok((
        k,
        Residuals {
            train: obs.len(),
            test: data.len() - obs.len(),
            rms: rms(false).unwrap(),
            holdout: rms(true),
            p95: all[(all.len() * 95).div_ceil(100) - 1] as f32,
            max: *all.last().unwrap() as f32,
            max_angle: max_a.to_degrees() as f32,
        },
    ))
}
pub fn from_csv(bytes: &[u8], w: u32, h: u32) -> Result<(Calibration, Residuals)> {
    ensure!(w > 0 && h > 0, "请先设置采集分辨率");
    let mut input = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(bytes);
    let mut data = vec![];
    for (j, row) in input.deserialize::<Point>().enumerate() {
        ensure!(j < 20000, "每次最多导入 20000 组射线");
        let Point {
            x,
            y,
            z,
            u,
            v,
            check,
        } = row?;
        ensure!(
            [x, y, z, u, v].iter().all(|q| q.is_finite())
                && z > 0.
                && check < 2
                && (0.0..w as f64).contains(&u)
                && (0.0..h as f64).contains(&v),
            "第 {} 行的方向、像素或验证标记无效",
            j + 2
        );
        let d = x.hypot(y);
        data.push(Obs {
            dir: if d > 1e-15 { [x / d, y / d] } else { [0., 0.] },
            a: d.atan2(z),
            p: [u, v],
            held: check != 0,
        });
    }
    fit(&data, w, h)
}
pub fn save(path: &std::path::Path, k: &Calibration, stats: Option<&Residuals>) -> Result<()> {
    let mut value = serde_json::to_value(k)?;
    if let Some(r) = stats {
        value["residuals"] = serde_json::to_value(r)?;
    }
    std::fs::write(path, serde_json::to_vec_pretty(&value)?)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use std::fmt::Write;
    #[test]
    fn calibrate_from_rays_and_holdout() {
        let mut csv = String::from("x,y,z,u,v,check\n");
        for iy in -5..=5 {
            for ix in -7..=7 {
                let x = ix as f64 * 0.30;
                let y = iy as f64 * 0.15;
                let r = x.hypot(y);
                let a = r.atan();
                let m = a * (1. + 0.035 * a * a - 0.002 * a.powi(4)) / r.max(1e-15);
                writeln!(
                    csv,
                    "{x},{y},1,{},{},{}",
                    325. + x * m * 236.,
                    181. + y * m * 238.,
                    u8::from((iy + ix) % 5 == 0)
                )
                .unwrap();
            }
        }
        let (fit, report) = from_csv(csv.as_bytes(), 640, 360).unwrap();
        assert!(report.rms < 0.001 && report.holdout.is_some_and(|x| x < 0.001));
        assert!((fit.fx - 236.).abs() < 0.001 && (fit.k[0] - 0.035).abs() < 0.0001);
        assert!(from_csv(csv.as_bytes(), 300, 200).is_err());
        assert!(from_csv(b"x,y,z,u,v\n0,0,1,320,240\n", 640, 480).is_err());
    }
    #[test]
    fn port_projection_is_reversible() {
        let mut u = Unit::new("T", "", Pose::default());
        assert_eq!(u.camera.water_fov(), [140., 88.]);
        let nominal = u.camera.fov;
        u.camera.port = Some(Port {
            air: [155., 102.],
            ratio: 1.338,
        });
        for fish in [false, true] {
            u.camera.equidistant = fish;
            let o = u.optic(1.);
            assert!(u.camera.water_fov()[0] < 98.);
            for (x, y) in [(0.39, 0.26), (0., 0.77), (-0.75, -0.6)] {
                let ray = o.edge(x, y);
                let uv = o.project(o.pos + ray * 3.).unwrap();
                assert!(
                    (uv[0] * 2. - 1. - x).abs() < 0.0001 && (1. - uv[1] * 2. - y).abs() < 0.0001
                );
            }
        }
        u.camera.port = None;
        assert_eq!(u.camera.fov, nominal);
    }
}
