//! Bevy owns the time-stepped simulation. All image sources read one frozen pose per frame.
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_math::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Component, Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Vehicle {
    pub pos: Vec3,
    pub angles: Vec3,
}
impl Default for Vehicle {
    fn default() -> Self {
        Self {
            pos: Vec3::new(0., 0., 1.25),
            angles: Vec3::ZERO,
        }
    }
}
impl Vehicle {
    pub fn transform(self) -> Mat4 {
        Mat4::from_rotation_translation(
            Quat::from_rotation_z(self.angles.x)
                * Quat::from_rotation_y(self.angles.y)
                * Quat::from_rotation_x(self.angles.z),
            self.pos,
        )
    }
    pub fn route(t: f32) -> Self {
        // A 48 s inspection loop returning to the original pose.
        let a = t * std::f32::consts::TAU / 48.;
        Vehicle {
            pos: Vec3::new(
                4.3 * a.sin(),
                1.7 * (a.cos() - 1.),
                1.25 + 0.52 * (2. * a).sin(),
            ),
            angles: Vec3::new(-a, 0.12 * a.sin(), 0.05 * (2. * a).sin()),
        }
    }
}
#[derive(Serialize, Deserialize)]
struct Track {
    version: u32,
    rate: u32,
    first_time: f32,
    poses: Vec<Vehicle>,
}
#[derive(PartialEq, Clone, Copy, Default, Debug)]
pub enum Mode {
    #[default]
    Pilot,
    Route,
    Replay,
}
#[derive(Resource, Default)]
pub struct Clock {
    pub mode: Mode,
    pub playing: bool,
    pub recording: bool,
    pub t: f32,
    pub speed: f32,
    pub steps: u32,
    pub axis: Vec3,
    pub turn: Vec3,
    pub trace: Vec<Vehicle>,
    pub replay: usize,
    pub first_time: f32,
}
const STEP: f32 = 1. / 60.;
fn advance(mut c: ResMut<Clock>, mut craft: Single<&mut Vehicle>) {
    for _ in 0..c.steps {
        c.t += STEP;
        match c.mode {
            Mode::Route => **craft = Vehicle::route(c.t),
            Mode::Replay => {
                if let Some(p) = c.trace.get(c.replay) {
                    **craft = *p;
                    c.t = c.first_time + c.replay as f32 * STEP;
                    c.replay += 1;
                    if c.replay == c.trace.len() {
                        c.playing = false;
                        break;
                    }
                } else {
                    c.t = c.first_time + c.trace.len().saturating_sub(1) as f32 * STEP;
                    c.playing = false;
                    break;
                }
            }
            Mode::Pilot => {
                let v = Quat::from_rotation_z(craft.angles.x) * c.axis;
                craft.pos = (craft.pos + v * c.speed * STEP)
                    .clamp(Vec3::new(-13., -13., 0.10), Vec3::new(13., 13., 20.));
                craft.angles += c.turn * STEP * 0.86;
                craft.angles.y = craft.angles.y.clamp(-1.52, 1.52);
                craft.angles.z = craft.angles.z.clamp(-1.52, 1.52);
            }
        }
        if c.recording && c.mode != Mode::Replay {
            if c.trace.len() < 60 * 3600 {
                c.trace.push(**craft);
            } else {
                c.recording = false
            }
        }
    }
    c.steps = 0;
}
pub struct Simulation {
    app: App,
    vehicle: Entity,
    acc: f32,
    pub pose: Vehicle,
}
impl Simulation {
    pub fn new() -> Self {
        let mut app = App::new();
        let vehicle = app.world_mut().spawn(Vehicle::default()).id();
        app.insert_resource(Clock {
            speed: 0.8,
            playing: true,
            ..Default::default()
        })
        .add_systems(Update, advance);
        Self {
            app,
            vehicle,
            acc: 0.,
            pose: Vehicle::default(),
        }
    }
    pub fn clock(&self) -> &Clock {
        self.app.world().resource::<Clock>()
    }
    pub fn control(&mut self) -> Mut<'_, Clock> {
        self.app.world_mut().resource_mut::<Clock>()
    }
    pub fn set_pose(&mut self, p: Vehicle) {
        self.pose = p;
        self.app.world_mut().entity_mut(self.vehicle).insert(p);
    }
    pub fn record(&mut self) {
        let at = self.pose;
        let mut c = self.control();
        if c.recording {
            c.recording = false;
            return;
        }
        if c.mode == Mode::Replay {
            c.mode = Mode::Pilot
        }
        c.trace.clear();
        c.trace.push(at);
        c.first_time = c.t;
        c.recording = true;
        c.playing = true;
    }
    pub fn seek(&mut self, seconds: f32) {
        let mode = self.clock().mode;
        if mode == Mode::Pilot {
            return;
        }
        self.acc = 0.;
        let pose = {
            let mut c = self.control();
            c.playing = false;
            c.recording = false;
            if mode == Mode::Route {
                c.t = seconds.clamp(0., 48.);
                Vehicle::route(c.t)
            } else {
                let i = ((seconds / STEP).round() as usize).min(c.trace.len().saturating_sub(1));
                c.replay = i + 1;
                c.t = c.first_time + i as f32 * STEP;
                c.trace.get(i).copied().unwrap_or_default()
            }
        };
        self.set_pose(pose);
    }
    pub fn save_track(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let c = self.clock();
        anyhow::ensure!(!c.trace.is_empty(), "还没有记录的轨迹");
        let data = Track {
            version: 1,
            rate: 60,
            first_time: c.first_time,
            poses: c.trace.clone(),
        };
        std::fs::write(path, serde_json::to_vec(&data)?)?;
        Ok(())
    }
    pub fn load_track(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        let data: Track = serde_json::from_slice(&crate::store::read_limited(path)?)?;
        anyhow::ensure!(
            data.version == 1
                && data.rate == 60
                && data.first_time.is_finite()
                && !data.poses.is_empty()
                && data.poses.len() <= 216000,
            "轨迹为空、过长或采样率不受支持"
        );
        anyhow::ensure!(
            data.poses.iter().all(|p| p.pos.is_finite()
                && p.angles.is_finite()
                && p.pos.abs().max_element() < 1000.),
            "轨迹坐标异常"
        );
        {
            let mut c = self.control();
            c.first_time = data.first_time;
            c.trace = data.poses;
        }
        self.reset(Mode::Replay);
        self.seek(0.);
        Ok(())
    }
    pub fn reset(&mut self, mode: Mode) {
        self.acc = 0.;
        let pose = if mode == Mode::Replay {
            self.clock().trace.first().copied().unwrap_or_default()
        } else {
            Vehicle::default()
        };
        self.set_pose(pose);
        let mut c = self.control();
        c.t = 0.;
        c.replay = 0;
        c.recording = false;
        c.mode = mode;
        if mode == Mode::Replay {
            c.t = c.first_time;
            c.playing = !c.trace.is_empty();
            c.replay = 1;
        }
    }
    pub fn match_altitude(&mut self, height: f32) {
        self.reset(Mode::Pilot);
        self.control().playing = false;
        let mut at = Vehicle::default();
        at.pos.z = height.clamp(0.1, 20.);
        self.set_pose(at);
    }
    pub fn step(&mut self, dt: f32, once: bool) {
        if self.clock().playing {
            self.acc += dt.clamp(0., 0.2)
        }
        let n = if once {
            1
        } else {
            let n = (self.acc / STEP) as u32;
            self.acc -= n as f32 * STEP;
            n
        };
        if n == 0 {
            return;
        }
        self.control().steps = n;
        self.app.update();
        self.pose = *self.app.world().get::<Vehicle>(self.vehicle).unwrap();
    }
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Ocean {
    pub range: f32,
    pub sun: f32,
    pub lights: f32,
    pub zoom: f32,
    pub dust: f32,
    pub set: usize,
}
impl Default for Ocean {
    fn default() -> Self {
        Self {
            range: 12.0,
            sun: 1.0,
            lights: 0.72,
            zoom: 1.,
            dust: 0.65,
            set: 0,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Orbit {
    pub az: f32,
    pub el: f32,
    pub distance: f32,
    pub target: Vec3,
}
impl Orbit {
    pub fn new(a: f32, e: f32, d: f32) -> Self {
        Self {
            az: a.to_radians(),
            el: e.to_radians(),
            distance: d,
            target: Vec3::ZERO,
        }
    }
    pub fn camera(self, aspect: f32, angle: f32) -> crate::model::Optical {
        let rad = Vec3::new(
            self.az.cos() * self.el.cos(),
            self.az.sin() * self.el.cos(),
            self.el.sin(),
        );
        let right = Vec3::new(-self.az.sin(), self.az.cos(), 0.);
        let tan = (angle * 0.5).to_radians().tan();
        crate::model::Optical {
            pos: self.target + rad * self.distance,
            forward: -rad,
            right,
            up: rad.cross(right),
            tan: [tan * aspect, tan],
            fish: false,
            ratio: 1.,
            center: [0.5; 2],
            k: [0.; 4],
        }
    }
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum Stitch {
    Bowl,
    Flat,
    Ring,
    Sphere,
    Depth,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct View {
    pub scene: Orbit,
    pub editor: Orbit,
    pub fusion: Orbit,
    pub stitch: Stitch,
    pub radius: f32,
    pub body: bool,
    pub sources: bool,
    pub selected: Option<usize>,
    pub mark: bool,
    #[serde(default)]
    pub blend: crate::quality::Tune,
    /// Sensor slots with a temporary signal loss. Mounted hardware stays put.
    #[serde(default)]
    pub signal_loss: u32,
}
impl View {
    pub fn receiving(&self, slot: usize) -> bool {
        slot < 32 && (self.signal_loss & (1u32 << slot)) == 0
    }
}
impl Default for View {
    fn default() -> Self {
        Self {
            scene: Orbit::new(-130., 38., 4.30),
            editor: Orbit::new(-56., 26., 4.0),
            fusion: Orbit::new(-90., 75., 6.0),
            stitch: Stitch::Depth,
            radius: 2.4,
            body: true,
            sources: false,
            selected: None,
            mark: false,
            blend: Default::default(),
            signal_loss: 0,
        }
    }
}
