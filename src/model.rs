//! One body frame for rendering, placement, analysis and export.
//! X forward, Y port, Z up. Local storage in mm / deg; scene in m / rad.
use anyhow::{Result, ensure};
use bevy_math::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

pub const MAX_CAM: usize = 32;
pub const MAX_LAMP: usize = 32;
pub const STD_MODEL: &[u8] = include_bytes!("../assets/models/auv-2500.glb");
pub const HIGH_MODEL: &[u8] = include_bytes!("../assets/models/auv-2500-tall.glb");

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Robot {
    pub name: String,
    pub mm: [f32; 3],
    pub asset: String,
}
impl Robot {
    pub fn scale(&self) -> Vec3 {
        Vec3::from_array(self.mm) * 0.001
    }
    pub fn bytes<'a>(
        &self,
        assets: &'a std::collections::BTreeMap<String, Vec<u8>>,
    ) -> Result<&'a [u8]> {
        match self.asset.as_str() {
            "ARV500" => Ok(STD_MODEL),
            "ARV620" => Ok(HIGH_MODEL),
            s => assets
                .get(s)
                .map(Vec::as_slice)
                .ok_or_else(|| anyhow::anyhow!("缺少机身模型 {}", s)),
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Calibration {
    pub width: u32,
    pub height: u32,
    pub fx: f32,
    pub fy: f32,
    pub cx: f32,
    pub cy: f32,
    pub k: [f32; 4],
}
impl Calibration {
    pub fn validate(&self, w: u32, h: u32) -> Result<()> {
        ensure!(
            self.width == w && self.height == h && w > 0 && h > 0,
            "标定分辨率必须与设备的采集分辨率一致"
        );
        ensure!(
            self.fx.is_finite() && self.fy.is_finite() && self.fx > 0. && self.fy > 0.,
            "焦距需要用正的像素值表示"
        );
        ensure!(
            (0.0..w as f32).contains(&self.cx) && (0.0..h as f32).contains(&self.cy),
            "主点在图像之外"
        );
        let mut prev = 0.;
        for j in 1..=1024 {
            let a = std::f32::consts::FRAC_PI_2 * j as f32 / 1024.;
            let r = angular_radius(a, self.k);
            ensure!(
                r.is_finite() && r > prev,
                "鱼眼径向映射在前半球上不单调，请复核标定系数"
            );
            prev = r;
        }
        Ok(())
    }
}
pub fn angular_radius(theta: f32, k: [f32; 4]) -> f32 {
    let t = theta * theta;
    theta * (1. + t * (k[0] + t * (k[1] + t * (k[2] + t * k[3]))))
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Camera {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<crate::calibration::Port>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub residuals: Option<crate::calibration::Residuals>,
    pub name: String,
    pub fov: [f32; 2],
    pub diameter: f32,
    pub length: f32,
    /// Measured distance along the axis from the rear mounting datum, in mm.
    /// Older projects have no measurement and use the window center.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optical_mm: Option<f32>,
    pub depth: f32,
    pub kg: f32,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub zoom: bool,
    #[serde(default)]
    pub equidistant: bool,
    #[serde(default)]
    pub calibration: Option<Calibration>,
    #[serde(default)]
    pub note: String,
}
impl Camera {
    pub fn optical_offset(&self) -> f32 {
        self.optical_mm.unwrap_or(self.length)
    }
    pub fn warped(&self) -> bool {
        self.equidistant || self.calibration.is_some() || self.port.is_some()
    }
    pub fn water_fov(&self) -> [f32; 2] {
        if !self.warped() {
            return self.fov;
        }
        let mut u = Unit::new("", "", Pose::default());
        u.camera = self.clone();
        let o = u.optic(1.);
        let x = o.center[0] * 2. - 1.;
        let y = 1. - o.center[1] * 2.;
        let angle = |a: f32, b: f32| {
            o.forward
                .dot(o.edge(a, b))
                .clamp(-1., 1.)
                .acos()
                .to_degrees()
        };
        [angle(-1., y) + angle(1., y), angle(x, -1.) + angle(x, 1.)]
    }
    fn check_offset(&self) -> Result<()> {
        ensure!(
            self.port
                .as_ref()
                .is_none_or(|port| port.valid() && self.calibration.is_none()),
            "空气折射估计和水下标定不能同时启用"
        );
        ensure!(
            (0.0..=self.length).contains(&self.optical_offset()),
            "光心沿轴线的距离应在后端面和前窗之间"
        );
        Ok(())
    }
    pub fn wide() -> Self {
        Self {
            name: "SW-S97K8-2D6X10-WJ-500".into(),
            fov: [140., 88.],
            diameter: 97.,
            length: 155.,
            optical_mm: None,
            depth: 500.,
            kg: 2.5,
            width: 3840,
            height: 2160,
            fps: 60,
            zoom: false,
            equidistant: false,
            port: None,
            residuals: None,
            calibration: None,
            note: "霸乐思 · 水下标称视场，未标定".into(),
        }
    }
    pub fn main() -> Self {
        Self {
            name: "GY-H12Z-1835DHX10".into(),
            fov: [42.9, 32.1],
            diameter: 96.,
            length: 260.,
            optical_mm: None,
            depth: 500.,
            kg: 5.,
            width: 4096,
            height: 3000,
            fps: 60,
            zoom: true,
            equidistant: false,
            port: None,
            residuals: None,
            calibration: None,
            note: "霸乐思 · 500 m 定制待验，18 mm 视场估算".into(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Light {
    pub name: String,
    pub watts: f32,
    pub beam: f32,
    pub lumen: f32,
    pub depth: f32,
    pub diameter: f32,
    pub length: f32,
}
impl Default for Light {
    fn default() -> Self {
        Self {
            name: "SUBLAB 10030201-0001".into(),
            watts: 17.,
            beam: 90.,
            lumen: 1500.,
            depth: 800.,
            diameter: 42.,
            length: 58.,
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
pub struct Pose {
    pub xyz: [f32; 3],
    pub angles: [f32; 3],
}
impl Pose {
    pub fn new(x: f32, y: f32, z: f32, a: f32, b: f32) -> Self {
        Self {
            xyz: [x, y, z],
            angles: [a, b, 0.],
        }
    }
    pub fn rotation(&self) -> Quat {
        let [a, b, c] = self.angles.map(f32::to_radians);
        Quat::from_rotation_z(a) * Quat::from_rotation_y(b) * Quat::from_rotation_x(c)
    }
    pub fn pos(&self) -> Vec3 {
        Vec3::from_array(self.xyz) * 0.001
    }
    pub fn dir(&self) -> Vec3 {
        self.rotation() * Vec3::X
    }
    pub fn mirror(&mut self) {
        self.xyz[1] *= -1.;
        self.angles[0] *= -1.;
        self.angles[2] *= -1.;
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Unit {
    pub id: String,
    pub label: String,
    pub camera: Camera,
    pub pose: Pose,
    pub main: bool,
    pub enabled: bool,
    pub locked: bool,
    /// A manually chosen housing can use a different anchor than newly solved stations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<crate::solver::Fit>,
}
#[derive(Clone, Copy, Debug)]
pub struct Optical {
    pub pos: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub tan: [f32; 2],
    pub fish: bool,
    pub ratio: f32,
    pub center: [f32; 2],
    pub k: [f32; 4],
}
impl Optical {
    /// Return the boundary ray for an image coordinate in [-1,1] from the
    /// centre nominal pixel, with positive image Y upwards. The contour of a
    /// hemispherical lens stops at 90 degrees, even for a wider corner pixel.
    pub fn edge(&self, x: f32, y: f32) -> Vec3 {
        let sx = (x + 1. - 2. * self.center[0]) * self.tan[0];
        let sy = (y - 1. + 2. * self.center[1]) * self.tan[1];
        let radial = sx.hypot(sy);
        if radial < 1e-6 {
            return self.forward;
        }
        if !self.fish && self.ratio == 1. {
            return (self.forward + self.right * sx + self.up * sy).normalize();
        }
        let angle = if !self.fish {
            radial.atan()
        } else if self.k == [0.; 4] {
            radial.min(std::f32::consts::FRAC_PI_2)
        } else {
            let (mut lo, mut hi) = (0., std::f32::consts::FRAC_PI_2);
            for _ in 0..24 {
                let mid = (lo + hi) * 0.5;
                if angular_radius(mid, self.k) < radial {
                    lo = mid
                } else {
                    hi = mid
                }
            }
            lo
        };
        let wet = if self.ratio == 1. {
            angle
        } else {
            (angle.sin() / self.ratio).asin()
        };
        self.forward * wet.cos() + (self.right * sx + self.up * sy) * (wet.sin() / radial)
    }
    pub fn project(&self, p: Vec3) -> Option<[f32; 2]> {
        let d = p - self.pos;
        let f = d.dot(self.forward);
        if f <= 0.00001 {
            return None;
        }
        let x = d.dot(self.right) / f;
        let y = d.dot(self.up) / f;
        let s = if self.ratio > 1. {
            let k = x.hypot(y);
            let sine = self.ratio * k / (1. + k * k).sqrt();
            if sine >= 1. {
                return None;
            }
            if k < 1e-6 {
                self.ratio
            } else if self.fish {
                angular_radius(sine.asin(), self.k) / k
            } else {
                sine / ((1. - sine * sine).sqrt() * k)
            }
        } else if self.fish {
            let k = x.hypot(y);
            if k < 0.0001 {
                1.
            } else {
                angular_radius(k.atan(), self.k) / k
            }
        } else {
            1.
        };
        let u = x * s / self.tan[0];
        let v = y * s / self.tan[1];
        let uv = [self.center[0] + 0.5 * u, self.center[1] - 0.5 * v];
        if self.center == [0.5; 2] {
            (u.abs() <= 1.0 && v.abs() <= 1.0).then_some(uv)
        } else {
            uv.iter().all(|v| (0.0..=1.0).contains(v)).then_some(uv)
        }
    }
}
impl Unit {
    pub fn window_center(&self) -> Vec3 {
        self.pose.pos() + Mat3::from_quat(self.pose.rotation()).x_axis * self.camera.length * 0.001
    }
    pub fn new(id: &str, label: &str, pose: Pose) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            camera: Camera::wide(),
            pose,
            main: false,
            enabled: true,
            locked: false,
            anchor: None,
        }
    }
    pub fn optic(&self, zoom: f32) -> Optical {
        let basis = Mat3::from_quat(self.pose.rotation());
        let cal = self.camera.calibration.as_ref();
        let fish = self.camera.equidistant || cal.is_some();
        let mag = if self.camera.zoom { zoom } else { 1. };
        Optical {
            pos: self.pose.pos() + basis.x_axis * self.camera.optical_offset() * 0.001,
            forward: basis.x_axis,
            right: -basis.y_axis,
            up: basis.z_axis,
            tan: if let Some(c) = cal {
                [
                    c.width as f32 / (2. * c.fx * mag),
                    c.height as f32 / (2. * c.fy * mag),
                ]
            } else {
                self.camera
                    .port
                    .as_ref()
                    .map_or(self.camera.fov, |p| p.air)
                    .map(|x| {
                        let a = x.to_radians() * 0.5;
                        let f = if fish { a } else { a.tan() };
                        f / mag
                    })
            },
            center: cal.map_or([0.5; 2], |c| {
                [c.cx / c.width as f32, c.cy / c.height as f32]
            }),
            k: cal.map_or([0.; 4], |c| c.k),
            fish,
            ratio: self.camera.port.as_ref().map_or(1., |p| p.ratio),
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Lamp {
    pub id: String,
    pub label: String,
    pub light: Light,
    pub pose: Pose,
    pub power: f32,
}
/// Additional mechanical limits on newly proposed ring cameras.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub struct Mounts {
    pub faces: [bool; 6],
    pub clearance_mm: f32,
    /// For a clean rebuild ignore existing movable half-embedded stations.
    #[serde(default)]
    pub fresh: bool,
}
impl Default for Mounts {
    fn default() -> Self {
        Self {
            faces: [true; 6],
            clearance_mm: 0.,
            fresh: false,
        }
    }
}
impl Mounts {
    pub const NAMES: [&'static str; 6] = ["机首", "机尾", "左舷", "右舷", "顶部", "腹部"];
    pub fn contact_mm(unit: &Unit, fit: crate::solver::Fit) -> Vec3 {
        // Use the shell contact point, not the lens aim. An oblique lens
        // on the port side may look forward without being a bow mount.
        Vec3::from(unit.pose.xyz) + unit.pose.dir() * fit.inset_mm(unit.camera.length)
    }
    pub fn face(unit: &Unit, robot: &Robot, fit: crate::solver::Fit) -> usize {
        let mut q = Self::contact_mm(unit, fit);
        let mut size = Vec3::from(robot.mm);
        if robot.asset.starts_with("ARV") {
            let off = size.z * 60. / if robot.asset == "ARV620" { 620. } else { 500. };
            q.z += off;
            size.z -= 2. * off;
        }
        let xyz = q / size.max(Vec3::splat(0.01));
        let a = xyz.abs();
        let axis = if a.x >= a.y.max(a.z) {
            0
        } else if a.y >= a.z {
            1
        } else {
            2
        };
        axis * 2 + usize::from(xyz[axis] < 0.)
    }
    pub fn active(&self) -> usize {
        self.faces.iter().filter(|x| **x).count()
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Scenario {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub illumination: Option<crate::lighting::Design>,
    #[serde(default, skip_serializing_if = "crate::risk::Rules::empty")]
    pub rules: crate::risk::Rules,
    #[serde(default)]
    pub mounts: Mounts,
    pub settings: crate::analysis::Settings,
    pub fit: crate::solver::Fit,
    pub cap: usize,
    pub tolerance: f64,
    pub goal: usize,
    pub camera: String,
    /// Frozen lens specification for this search, independent of later template edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<Camera>,
}
impl Default for Scenario {
    fn default() -> Self {
        Self {
            illumination: None,
            settings: Default::default(),
            rules: Default::default(),
            fit: crate::solver::Fit::Half,
            cap: 16,
            mounts: Mounts::default(),
            tolerance: 5.,
            goal: 0,
            camera: Camera::wide().name,
            lens: None,
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Plan {
    pub name: String,
    pub units: Vec<Unit>,
    pub lamps: Vec<Lamp>,
    #[serde(default)]
    pub scenario: Scenario,
}
impl Plan {
    pub fn count(&self) -> usize {
        self.units.iter().filter(|u| !u.main && u.enabled).count()
    }
    pub fn uid(&self) -> String {
        (1..1000)
            .map(|v| format!("C{v:02}"))
            .find(|s| {
                self.units.iter().all(|u| u.id != *s) && self.lamps.iter().all(|l| l.id != *s)
            })
            .unwrap()
    }
    pub fn preset(all: bool) -> Self {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Data {
            rear_mm: [f32; 3],
            yaw_left_deg: f32,
            pitch_down_deg: f32,
            roll_deg: f32,
        }
        #[derive(Deserialize)]
        struct Layout {
            poses: Vec<Data>,
        }
        let rows: Layout =
            serde_json::from_str(include_str!("../assets/models/auv-cross-ten.json"))
                .expect("built-in layout");
        let labels = [
            "顶部前",
            "机尾",
            "机首",
            "顶部后",
            "腹部前",
            "腹部后",
            "左前舷",
            "右前舷",
            "左后舷",
            "右后舷",
        ];
        let mut units = vec![];
        for (i, d) in rows.poses.into_iter().enumerate() {
            if !all && [0, 3, 4, 5].contains(&i) {
                continue;
            }
            let pitch = if !all && i == 2 { 0. } else { d.pitch_down_deg };
            units.push(Unit::new(
                &format!("C{:02}", i + 1),
                labels[i],
                Pose {
                    xyz: d.rear_mm,
                    angles: [d.yaw_left_deg, pitch, d.roll_deg],
                },
            ));
        }
        let mut main = Unit::new("M01", "前向变焦", Pose::new(1050., 0., 70., 0., 0.));
        main.camera = Camera::main();
        main.main = true;
        main.locked = true;
        units.push(main);
        let mut lamps = vec![];
        let mut pair = |t: &str, x: f32, y: f32, z: f32, a: f32, b: f32, ends: bool| {
            for s in [1., -1.] {
                let pose = if ends {
                    Pose::new(x * s, y, z, if s > 0. { 180. } else { 0. }, b)
                } else {
                    Pose::new(x, s * y, z, s * a, b)
                };
                let id = format!("L{:02}", lamps.len() + 1);
                lamps.push(Lamp {
                    id,
                    label: t.into(),
                    light: Light::default(),
                    pose,
                    power: 0.65,
                });
            }
        };
        pair("机首", 1280., 260., 0., -8., 4., false);
        if all {
            pair("腹前", 680., 205., -285., 70., 20., false);
            pair("腹后", -680., 205., -285., 110., 20., false);
            pair("腹中", 400., 0., -285., 0., 45., true);
            pair("机尾", -1280., 245., -60., 155., -20., false);
            pair("两舷", 100., 435., -60., 105., -15., false);
            pair("顶部", 550., 10., 182., 0., -40., true);
        } else {
            pair("前舷", 600., 435., -60., 65., 0., false);
            pair("后舷", -600., 435., -60., 115., 0., false);
            pair("机尾", -1280., 245., -60., 155., 0., false);
        }
        let mut scenario = Scenario::default();
        if all {
            scenario.settings.task = crate::analysis::Surface::All;
        }
        Self {
            name: if all {
                "全方向观测"
            } else {
                "水平环视"
            }
            .into(),
            units,
            lamps,
            scenario,
        }
    }
    pub fn resize(&mut self, from: &Robot, to: &Robot) {
        let s = to.scale() / from.scale();
        for u in &mut self.units {
            let offset = u.pose.dir() * u.camera.length * 0.5;
            u.pose.xyz = ((Vec3::from_array(u.pose.xyz) + offset) * s - offset).to_array();
        }
        for l in &mut self.lamps {
            l.pose.xyz = (Vec3::from_array(l.pose.xyz) * s).to_array()
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Project {
    pub name: String,
    pub robot: Robot,
    pub plans: Vec<Plan>,
    pub current: usize,
    /// One verified search per source layout. Sharing keeps history and autosave cheap.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub studies: std::collections::BTreeMap<usize, std::sync::Arc<Study>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<usize>,
    /// Last inspected candidate for each inactive saved source.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub viewed: std::collections::BTreeMap<usize, usize>,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Study {
    pub source: Plan,
    pub base_near: crate::analysis::Score,
    pub base_pass: bool,
    pub output: crate::solver::Proposals,
}
impl Study {
    pub fn from_result(
        robot: &Robot,
        source: &Plan,
        report: &crate::analysis::Report,
        mut output: crate::solver::Proposals,
    ) -> Self {
        let cfg = &source.scenario;
        let fits = source
            .units
            .iter()
            .filter(|u| !u.main && !u.locked && u.enabled)
            .all(|u| {
                cfg.mounts.faces[Mounts::face(u, robot, cfg.fit)]
                    && cfg.lens.as_ref().is_none_or(|c| u.camera == *c)
                    && report
                        .rig
                        .hull
                        .within(Mounts::contact_mm(u, cfg.fit) * 0.001, 0.006)
            });
        let base_pass = report.issues.is_empty() && fits && report.passes(cfg.settings.task);
        for row in &mut output.rows {
            row.plan.scenario = cfg.clone();
            row.plan.name = format!("候选 · {} 台", row.plan.count());
        }
        Self {
            source: source.clone(),
            base_pass,
            base_near: report.near.clone(),
            output,
        }
    }
    pub fn recommended(&self, cfg: &Scenario) -> Option<usize> {
        if self.keep_source(cfg) {
            None
        } else {
            self.best(cfg)
                .or_else(|| self.output.rows.len().checked_sub(1))
        }
    }
    pub fn matches(&self, plan: &Plan) -> bool {
        let a = &self.source;
        let (s, t) = (&a.scenario, &plan.scenario);
        let mut current = t.settings;
        current.cut_z = s.settings.cut_z;
        current.cut_y = s.settings.cut_y;
        a.units == plan.units
            && a.lamps == plan.lamps
            && s.rules == t.rules
            && s.fit == t.fit
            && s.mounts == t.mounts
            && s.cap == t.cap
            && s.camera == t.camera
            && s.lens == t.lens
            && s.settings == current
    }
    pub fn best(&self, cfg: &Scenario) -> Option<usize> {
        self.output
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| cfg.rejection(&r.plan, &r.near).is_none())
            .min_by(|(_, a), (_, b)| {
                let x = cfg.rank(&a.plan, &a.near);
                let y = cfg.rank(&b.plan, &b.near);
                x.0.total_cmp(&y.0).then(x.1.total_cmp(&y.1))
            })
            .map(|(i, _)| i)
    }
    pub fn keep_source(&self, cfg: &Scenario) -> bool {
        if !self.base_pass
            || cfg.mounts.fresh
            || self.source.count() > cfg.cap
            || self.source.count() == 0
        {
            return false;
        }
        if cfg.rejection(&self.source, &self.base_near).is_some() {
            return false;
        }
        let Some(i) = self.best(cfg) else { return true };
        let row = &self.output.rows[i];
        cfg.rank(&self.source, &self.base_near) <= cfg.rank(&row.plan, &row.near)
    }
}
impl Project {
    pub fn base(&self) -> &Plan {
        &self.plans[self.current]
    }
    pub fn study(&self) -> Option<&Study> {
        self.studies
            .get(&self.current)
            .map(|x| x.as_ref())
            .filter(|s| s.matches(self.base()))
    }
    pub fn selection(&self) -> Option<usize> {
        let i = self.preview?;
        self.study()?.output.rows.get(i).map(|_| i)
    }
    pub fn plan(&self) -> &Plan {
        self.preview
            .and_then(|i| self.study()?.output.rows.get(i))
            .map_or_else(|| self.base(), |r| &r.plan)
    }
    pub fn viewed_row(&self, i: usize) -> Option<&crate::solver::OptionRow> {
        let picked = if self.current == i {
            self.preview
        } else {
            self.viewed.get(&i).copied()
        }?;
        self.studies
            .get(&i)
            .filter(|s| self.plans.get(i).is_some_and(|p| s.matches(p)))?
            .output
            .rows
            .get(picked)
    }
    pub fn activate(&mut self, i: usize) {
        if i == self.current {
            return;
        }
        if let Some(n) = self.selection() {
            self.viewed.insert(self.current, n);
        } else {
            self.viewed.remove(&self.current);
        }
        self.current = i;
        self.preview = self.viewed.remove(&i);
        if self.preview.is_some() && self.selection().is_none() {
            self.preview = None;
        }
    }
    pub fn accept(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(self.plans.len() < 100, "工程最多保存 100 个方案");
        anyhow::ensure!(self.selection().is_some(), "请先选择候选方案");
        let mut p = self.plan().clone();
        p.scenario = self.base().scenario.clone();
        let title = format!(
            "{} · {} 台",
            crate::workflow::task_name(p.scenario.settings.task),
            p.count()
        );
        p.name = self.unique_name(&title);
        self.activate(self.plans.len());
        self.plans.push(p);
        Ok(())
    }
    pub fn unique_name(&self, title: &str) -> String {
        let mut new = title.to_owned();
        let mut index = 2;
        while self.plans.iter().any(|p| p.name == new) {
            new = format!("{title} ({index})");
            index += 1;
        }
        new
    }
    pub fn remove(&mut self, i: usize) {
        if i >= self.plans.len() || self.plans.len() <= 1 {
            return;
        }
        self.plans.remove(i);
        self.studies = std::mem::take(&mut self.studies)
            .into_iter()
            .filter(|(j, _)| *j != i)
            .map(|(j, s)| (if j > i { j - 1 } else { j }, s))
            .collect();
        self.viewed = std::mem::take(&mut self.viewed)
            .into_iter()
            .filter(|(j, _)| *j != i)
            .map(|(j, s)| (if j > i { j - 1 } else { j }, s))
            .collect();
        let removed_active = self.current == i;
        if self.current > i {
            self.current -= 1;
        }
        self.current = self.current.min(self.plans.len() - 1);
        if removed_active {
            self.preview = self.viewed.remove(&self.current);
        }
    }
    pub fn plan_mut(&mut self) -> &mut Plan {
        &mut self.plans[self.current]
    }
    pub fn new(name: String, robot: Robot) -> Self {
        let mut plans = vec![Plan::preset(false), Plan::preset(true)];
        if robot != Robot::default() {
            for p in &mut plans {
                p.resize(&Robot::default(), &robot)
            }
        }
        Self {
            name,
            robot,
            plans,
            current: 0,
            studies: Default::default(),
            preview: None,
            viewed: Default::default(),
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.plans.len() <= 100 && self.current < self.plans.len(),
            "方案索引或数量错误"
        );
        ensure!(
            self.robot.mm.iter().all(|x| (10.0..=100000.).contains(x)),
            "机身尺寸错误"
        );
        ensure!(
            self.preview.is_none() || self.selection().is_some(),
            "预览索引错误"
        );
        for (k, s) in &self.studies {
            ensure!(
                self.plans.get(*k).is_some_and(|p| s.matches(p))
                    && s.output.rows.len() <= MAX_CAM
                    && s.base_near
                        .risk
                        .as_deref()
                        .is_none_or(|a| a.valid(&s.base_near, &s.source)),
                "分析记录与方案不一致"
            );
            ensure!(
                s.output.rows.iter().all(|r| r.near.samples > 0
                    && r.near.samples <= 20_000_000
                    && r.near.counts.iter().all(|v| *v <= r.near.samples)
                    && r.near.counts.iter().sum::<usize>() == r.near.samples
                    && r.near
                        .risk
                        .as_deref()
                        .is_none_or(|a| a.valid(&r.near, &r.plan))),
                "结果采样数量无效"
            );
        }
        for p in self.plans.iter().chain(
            self.studies
                .values()
                .flat_map(|s| s.output.rows.iter().map(|r| &r.plan)),
        ) {
            if let Some(camera) = &p.scenario.lens {
                camera.check_offset()?;
                ensure!(
                    camera.width > 0
                        && camera.height > 0
                        && camera.fps > 0
                        && camera.fov.iter().all(|v| (1.0..=179.).contains(v))
                        && (1.0..=2000.).contains(&camera.length)
                        && (1.0..=2000.).contains(&camera.diameter),
                    "方案相机参数无效"
                );
                if let Some(cal) = &camera.calibration {
                    cal.validate(camera.width, camera.height)?;
                }
            }
            ensure!(
                p.units.len() <= MAX_CAM && p.lamps.len() <= MAX_LAMP,
                "超出单方案实时资源上限"
            );
            let s = p.scenario.settings;
            p.scenario.rules.check(&s)?;
            ensure!(
                p.scenario.illumination.as_ref().is_none_or(|d| d.valid()),
                "照度估算参数无效"
            );
            ensure!(
                p.scenario.cap > 0
                    && p.scenario.cap <= MAX_CAM
                    && p.scenario.goal < crate::risk::GOALS.len()
                    && p.scenario.mounts.active() > 0
                    && (0.0..=500.).contains(&p.scenario.mounts.clearance_mm)
                    && (0.0..=100.).contains(&p.scenario.tolerance),
                "分析约束错误"
            );
            ensure!(
                !s.task.cut()
                    && (0.2..=25.).contains(&s.radius)
                    && (0.1..=15.).contains(&s.band)
                    && (0.1..=20.).contains(&s.altitude)
                    && (0.05..=5.).contains(&s.outer)
                    && (0.02..=0.2).contains(&s.pitch)
                    && s.cut_z.is_finite()
                    && s.cut_y.is_finite(),
                "无效的分析区域"
            );
            let valid = |p: &Pose| {
                p.xyz
                    .iter()
                    .chain(&p.angles)
                    .all(|v| v.is_finite() && v.abs() <= 200000.)
            };
            let mut ids = std::collections::HashSet::new();
            for u in &p.units {
                u.camera.check_offset()?;
                if let Some(cal) = &u.camera.calibration {
                    cal.validate(u.camera.width, u.camera.height)?;
                }
                ensure!(
                    !u.id.is_empty()
                        && valid(&u.pose)
                        && ids.insert(&u.id)
                        && u.camera.width > 0
                        && u.camera.height > 0
                        && u.camera.fps > 0
                        && u.camera.fov.iter().all(|x| (1.0..=179.).contains(x))
                        && (1.0..=2000.).contains(&u.camera.length)
                        && (1.0..=2000.).contains(&u.camera.diameter),
                    "无效的镜头参数或重复的编号"
                )
            }
            for l in &p.lamps {
                ensure!(
                    !l.id.is_empty()
                        && valid(&l.pose)
                        && ids.insert(&l.id)
                        && (1.0..=2000.).contains(&l.light.length)
                        && (1.0..=2000.).contains(&l.light.diameter)
                        && (0.0..=1e8).contains(&l.light.lumen)
                        && (0.0..=1e6).contains(&l.light.watts)
                        && l.light.beam > 0.
                        && l.light.beam < 180.
                        && (0.0..=1.0).contains(&l.power),
                    "灯具参数错误"
                )
            }
        }
        Ok(())
    }
}
impl Default for Robot {
    fn default() -> Self {
        Self {
            name: "ARV 2500".into(),
            mm: [2500., 800., 500.],
            asset: "ARV500".into(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Library {
    pub robots: Vec<Robot>,
    pub cameras: Vec<Camera>,
    pub lights: Vec<Light>,
}
impl Default for Library {
    fn default() -> Self {
        Self {
            robots: vec![
                Robot::default(),
                Robot {
                    name: "ARV 2500 高机身".into(),
                    mm: [2500., 800., 620.],
                    asset: "ARV620".into(),
                },
            ],
            cameras: vec![Camera::wide(), Camera::main()],
            lights: vec![Light::default()],
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Workspace {
    pub projects: Vec<Project>,
    pub active: usize,
    pub library: Library,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            projects: vec![Project::new("ARV 2500 视觉方案".into(), Robot::default())],
            active: 0,
            library: Library::default(),
        }
    }
}
impl Workspace {
    pub fn project(&self) -> &Project {
        &self.projects[self.active]
    }
    pub fn project_mut(&mut self) -> &mut Project {
        &mut self.projects[self.active]
    }
    pub fn plan(&self) -> &Plan {
        self.project().plan()
    }
    pub fn plan_mut(&mut self) -> &mut Plan {
        self.project_mut().plan_mut()
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(self.active < self.projects.len(), "没有可打开的工程");
        for p in &self.projects {
            p.validate()?
        }
        for robot in &self.library.robots {
            ensure!(
                robot.mm.iter().all(|v| (10.0..=100000.).contains(v)) && !robot.asset.is_empty(),
                "设备库机身参数错误"
            );
        }
        for l in &self.library.lights {
            ensure!(
                (1.0..=2000.).contains(&l.length)
                    && (1.0..=2000.).contains(&l.diameter)
                    && (0.0..=1e8).contains(&l.lumen)
                    && (0.0..=1e6).contains(&l.watts)
                    && l.beam > 0.
                    && l.beam < 180.,
                "设备库灯具参数错误"
            );
        }
        for c in &self.library.cameras {
            ensure!(
                c.width > 0
                    && c.height > 0
                    && c.fps > 0
                    && c.fov.iter().all(|x| (1.0..=179.).contains(x))
                    && (1.0..=2000.).contains(&c.length)
                    && (1.0..=2000.).contains(&c.diameter),
                "设备库镜头参数错误"
            );
            c.check_offset()?;
            if let Some(k) = &c.calibration {
                k.validate(c.width, c.height)?;
            }
        }
        Ok(())
    }
}
