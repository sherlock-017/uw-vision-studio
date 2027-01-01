//! The same GPU device drives the capture, fusion and egui display passes.
//! No frame-sized CPU buffers on the interactive path.
use crate::{environment::site, mesh::*, model::*, sim::*};
use bevy_math::Mat4;
use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::RenderState;
use egui::TextureId;
use wgpu::{util::DeviceExt, *};

pub const SCENE: usize = MAX_CAM;
pub const EDITOR: usize = MAX_CAM + 1;
pub const FUSION: usize = MAX_CAM + 2;
pub const QUALITY: [(&str, u32, u32, u32); 4] = [
    ("节能", 384, 216, 15),
    ("标准", 640, 360, 25),
    ("高清", 1280, 720, 30),
    ("全高清", 1920, 1080, 30),
];
const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Cam {
    eye: [f32; 4],
    dir: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    lens: [f32; 4],
    k: [f32; 4],
    gain: [f32; 4],
}
impl Cam {
    fn new(o: Optical, tf: Mat4, code: f32) -> Self {
        Self {
            eye: tf.transform_point3(o.pos).extend(code).to_array(),
            dir: tf
                .transform_vector3(o.forward)
                .extend(if o.ratio > 1. && !o.fish {
                    3.
                } else if o.k != [0.; 4] {
                    2.
                } else if o.fish {
                    1.
                } else {
                    0.
                })
                .to_array(),
            right: tf.transform_vector3(o.right).extend(o.tan[0]).to_array(),
            up: tf.transform_vector3(o.up).extend(o.tan[1]).to_array(),
            lens: [o.center[0], o.center[1], o.ratio, 0.],
            k: o.k,
            gain: [1.; 4],
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    rig: [f32; 16],
    inverse: [f32; 16],
    env: [f32; 4],
    flags: [f32; 4],
    stitch: [f32; 4],
    size: [f32; 4],
    tune: [f32; 4],
    cameras: [Cam; 35],
    lamps: [[[f32; 4]; 2]; MAX_LAMP],
}
struct Geometry {
    v: Buffer,
    i: Buffer,
    count: u32,
}
impl Geometry {
    fn new(dev: &Device, m: &Mesh) -> Self {
        let buf = |contents: &[u8], usage| {
            dev.create_buffer_init(&util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
        };
        Self {
            v: buf(bytemuck::cast_slice(&m.v), BufferUsages::VERTEX),
            i: buf(bytemuck::cast_slice(&m.idx), BufferUsages::INDEX),
            count: m.idx.len() as u32,
        }
    }
    fn draw(&self, r: &mut RenderPass, instance: u32) {
        if self.count == 0 {
            return;
        }
        r.set_vertex_buffer(0, self.v.slice(..));
        r.set_index_buffer(self.i.slice(..), IndexFormat::Uint32);
        r.draw_indexed(0..self.count, 0, instance..instance + 1);
    }
}

pub fn read_region(
    d: &Device,
    q: &Queue,
    tex: &Texture,
    origin: Origin3d,
    w: u32,
    h: u32,
) -> anyhow::Result<Vec<u8>> {
    read_array(d, q, tex, origin, w, h, 1)
}
fn read_array(
    d: &Device,
    q: &Queue,
    tex: &Texture,
    origin: Origin3d,
    w: u32,
    h: u32,
    n: u32,
) -> anyhow::Result<Vec<u8>> {
    let stride = (w * 4).next_multiple_of(256);
    let buf = d.create_buffer(&BufferDescriptor {
        label: Some("Readback"),
        size: (stride * h) as u64 * n as u64,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = d.create_command_encoder(&Default::default());
    let mut src = tex.as_image_copy();
    src.origin = origin;
    enc.copy_texture_to_buffer(
        src,
        TexelCopyBufferInfo {
            buffer: &buf,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: Some(h),
            },
        },
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: n,
        },
    );
    q.submit([enc.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buf.slice(..).map_async(MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    d.poll(PollType::wait_indefinitely())?;
    rx.recv()??;
    let bytes = buf.slice(..).get_mapped_range();
    let mut image = Vec::with_capacity((w * 4 * h * n) as usize);
    for row in bytes.chunks_exact(stride as usize) {
        image.extend_from_slice(&row[..(w * 4) as usize])
    }
    drop(bytes);
    buf.unmap();
    Ok(image)
}

pub fn read_sensors(g: &Gpu, count: usize, mask: u32) -> anyhow::Result<Vec<(usize, Vec<u8>)>> {
    let images = &g.streams;
    let n = images.w as u64 * images.h as u64 * 4;
    let batch = (g.d.limits().max_buffer_size.min(96 * 1024 * 1024) / n).max(1) as usize;
    let mut output = vec![];
    for start in (0..count).step_by(batch) {
        let bytes = read_array(
            &g.d,
            &g.q,
            &images.tex,
            Origin3d {
                x: 0,
                y: 0,
                z: start as u32,
            },
            images.w,
            images.h,
            batch.min(count - start) as u32,
        )?;
        for (j, b) in bytes.chunks_exact(n as usize).enumerate() {
            if mask & (1 << (start + j)) == 0 {
                output.push((start + j, b.to_vec()));
            }
        }
    }
    Ok(output)
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contributor {
    pub slot: usize,
    pub share: u8,
    pub uv: [f32; 2],
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    NoFeed,
    Vehicle,
    Sources(Contributor, Option<Contributor>),
}
pub struct Images {
    pub tex: Texture,
    depth: Vec<TextureView>,
    faces: Vec<TextureView>,
    bindings: BindGroup,
    pub ids: Vec<TextureId>,
    pub w: u32,
    pub h: u32,
}
impl Images {
    fn new(d: &Device, layout: &BindGroupLayout, w: u32, h: u32, count: u32) -> Self {
        let make = |depth_or_array_layers, format, usage| {
            d.create_texture(&TextureDescriptor {
                label: Some("UW Vision frame"),
                size: Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let tex = make(
            count.max(1),
            FORMAT,
            TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC
                | TextureUsages::COPY_DST,
        );
        let z = make(
            count.max(1),
            TextureFormat::Depth32Float,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        );
        let depth = (0..count.max(1))
            .map(|j| {
                z.create_view(&TextureViewDescriptor {
                    dimension: Some(TextureViewDimension::D2),
                    base_array_layer: j,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let zarray = z.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        });
        let faces = (0..count.max(1))
            .map(|j| {
                tex.create_view(&TextureViewDescriptor {
                    dimension: Some(TextureViewDimension::D2),
                    base_array_layer: j,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let array = tex.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        });
        let sampler = d.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let bindings = d.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&array),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&sampler),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::TextureView(&zarray),
                },
            ],
        });
        Self {
            tex,
            faces,
            depth,
            bindings,
            ids: vec![],
            w,
            h,
        }
    }
    fn attach(&mut self, rs: &RenderState) {
        if !self.ids.is_empty() {
            return;
        }
        let mut r = rs.renderer.write();
        self.ids = self
            .faces
            .iter()
            .map(|f| r.register_native_texture(&rs.device, f, FilterMode::Linear))
            .collect();
    }
    fn detach(&mut self, rs: &RenderState) {
        let mut r = rs.renderer.write();
        for id in self.ids.drain(..) {
            r.free_texture(&id)
        }
    }
    fn pass<'a>(&self, e: &'a mut CommandEncoder, idx: usize) -> RenderPass<'a> {
        e.begin_render_pass(&RenderPassDescriptor {
            label: Some("View"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &self.faces[idx],
                resolve_target: None,
                depth_slice: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &self.depth[idx],
                depth_ops: Some(Operations {
                    load: LoadOp::Clear(1.),
                    store: StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        })
    }
    pub fn aspect(&self) -> f32 {
        self.w as f32 / self.h as f32
    }
}
/// Interactive orbit changes affect the drawing only. The frozen water,
/// sensor and fusion textures stay valid until one of their inputs changes.
#[derive(Clone, Copy, PartialEq)]
struct PreviewKey {
    craft: Vehicle,
    time: f32,
    ocean: Ocean,
    scene: Orbit,
    fusion: Orbit,
    stitch: Stitch,
    radius: f32,
    body: bool,
    sources: bool,
    blend: crate::quality::Tune,
}
pub struct Gpu {
    last_design: Option<PreviewKey>,
    pub sensor_batches: u64,
    pub d: Device,
    pub q: Queue,
    ubo: Buffer,
    uniform: BindGroup,
    textures: BindGroupLayout,
    world: Geometry,
    hull: Geometry,
    hardware: Geometry,
    geo: RenderPipeline,
    sky: RenderPipeline,
    merge: RenderPipeline,
    warp: RenderPipeline,
    reconstruct: RenderPipeline,
    grid: Buffer,
    grid_len: u32,
    pub streams: Images,
    pub views: Images,
    pub cad: Images,
    pub cad_aspect: f32,
    last_cad: Option<(Orbit, f32, Option<usize>, bool)>,
    work: Images,
    pub quality: usize,
    site: usize,
    last_plan: Plan,
    last_fusion: Option<(Stitch, bool)>,
    pub last_robot: Robot,
    pub last_editor: Optical,
    pub frames: u64,
}
fn pipeline(
    d: &Device,
    shader: &ShaderModule,
    layouts: &[&BindGroupLayout],
    name: &str,
    geometry: bool,
) -> RenderPipeline {
    let layout = d.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: layouts,
        push_constant_ranges: &[],
    });
    let fmt = [VertexBufferLayout {
        array_stride: std::mem::size_of::<Vertex>() as u64,
        step_mode: VertexStepMode::Vertex,
        attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3,3=>Float32,4=>Float32],
    }];
    d.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(name),
        layout: Some(&layout),
        vertex: VertexState {
            module: shader,
            entry_point: Some(if geometry {
                "vs"
            } else if name == "merge_depth" {
                "lift"
            } else {
                "fullscreen"
            }),
            buffers: if geometry { &fmt } else { &[] },
            compilation_options: Default::default(),
        },
        primitive: PrimitiveState::default(),
        depth_stencil: Some(DepthStencilState {
            format: TextureFormat::Depth32Float,
            depth_write_enabled: geometry || matches!(name, "distort" | "merge_depth"),
            depth_compare: if geometry || name == "merge_depth" {
                CompareFunction::Less
            } else {
                CompareFunction::Always
            },
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(FragmentState {
            module: shader,
            entry_point: Some(name),
            targets: &[Some(ColorTargetState {
                format: FORMAT,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview: None,
        cache: None,
    })
}
fn view_size(q: usize) -> (u32, u32) {
    [(768, 512), (960, 640), (1296, 864), (1620, 1080)][q]
}
#[derive(Clone, Copy, PartialEq)]
pub enum Output {
    Design,
    Reference,
    Monitor,
    Layout,
    Streams,
}
#[derive(Clone, Copy)]
pub struct Inputs<'a> {
    pub project: &'a Project,
    pub craft: Vehicle,
    pub time: f32,
    pub ocean: Ocean,
    pub view: &'a View,
    pub output: Output,
}
impl Gpu {
    pub fn new(d: Device, q: Queue, project: &Project, mesh: &Mesh, quality: usize) -> Self {
        let ubo = d.create_buffer(&BufferDescriptor {
            label: None,
            size: std::mem::size_of::<Uniform>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let u = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX_FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let uniform = d.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &u,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: ubo.as_entire_binding(),
            }],
        });
        let textures = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::VERTEX_FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Depth,
                        view_dimension: TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let module = d.create_shader_module(ShaderModuleDescriptor {
            label: Some("UW Vision optics"),
            source: ShaderSource::Wgsl(include_str!("view.wgsl").into()),
        });
        let geo = pipeline(&d, &module, &[&u], "fs", true);
        let sky = pipeline(&d, &module, &[&u], "sky", false);
        let merge = pipeline(&d, &module, &[&u, &textures], "fuse", false);
        let warp = pipeline(&d, &module, &[&u, &textures], "distort", false);
        let reconstruct = pipeline(&d, &module, &[&u, &textures], "merge_depth", false);
        // Indexed image lattice shared by all RGB-D views. Interior vertices get reused.
        let mut cells = Vec::new();
        for y in 0..108u32 {
            for x in 0..192u32 {
                let i = y * 193 + x;
                cells.extend([i, i + 193, i + 1, i + 1, i + 193, i + 194]);
            }
        }
        let grid = d.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("Sensor lattice"),
            contents: bytemuck::cast_slice(&cells),
            usage: BufferUsages::INDEX,
        });
        let grid_len = cells.len() as u32;
        let world = Geometry::new(&d, &site(0));
        let hull = Geometry::new(&d, mesh);
        let hardware = Geometry::new(&d, &equipment(project.plan()));
        let (_, w, h, _) = QUALITY[quality];
        let (vw, vh) = view_size(quality);
        let streams = Images::new(&d, &textures, w, h, project.plan().units.len() as u32);
        let work = Images::new(&d, &textures, 1, 1, 1);
        let views = Images::new(&d, &textures, vw, vh, 3);
        // Keep installation drawings sharp even on the energy-saving video profile.
        let cad = Images::new(&d, &textures, 1920, 1280, 1);
        Self {
            d,
            q,
            ubo,
            uniform,
            textures,
            world,
            hull,
            hardware,
            geo,
            sky,
            merge,
            warp,
            reconstruct,
            grid,
            grid_len,
            streams,
            work,
            views,
            cad,
            cad_aspect: 1.5,
            last_cad: None,
            last_design: None,
            sensor_batches: 0,
            quality,
            site: 0,
            last_plan: project.plan().clone(),
            last_fusion: None,
            last_robot: project.robot.clone(),
            last_editor: View::default().editor.camera(1.5, 35.),
            frames: 0,
        }
    }
    pub fn set_hull(&mut self, robot: &Robot, m: &Mesh) {
        self.hull = Geometry::new(&self.d, m);
        self.last_cad = None;
        self.last_design = None;
        self.last_robot = robot.clone()
    }
    pub fn setup(&mut self, rs: &RenderState, quality: usize, n: usize) -> bool {
        let changed = quality != self.quality;
        let (_, w, h, _) = QUALITY[quality];
        if changed {
            self.quality = quality;
            let (vw, vh) = view_size(quality);
            self.views.detach(rs);
            self.views = Images::new(&self.d, &self.textures, vw, vh, 3);
            self.work = Images::new(&self.d, &self.textures, 1, 1, 1);
        }
        let resize = changed || self.streams.faces.len() != n.max(1);
        if resize {
            self.last_design = None;
            self.streams.detach(rs);
            self.streams = Images::new(&self.d, &self.textures, w, h, n as u32);
        }
        self.views.attach(rs);
        self.cad.attach(rs);
        self.streams.attach(rs);
        resize
    }
    pub fn render(&mut self, input: Inputs) {
        self.render_impl(input, None);
    }
    // Adapter boundary. External frames and virtual sensors share the downstream
    // projection path. Only the simulator is allowed to provide ground-truth depth.
    pub fn render_video(
        &mut self,
        input: Inputs,
        source: &mut dyn crate::video::FrameSource,
    ) -> anyhow::Result<Vec<bool>> {
        anyhow::ensure!(
            input.view.stitch != Stitch::Depth,
            "彩色输入无深度图，请选择碗面、鸟瞰、环带或球面"
        );
        anyhow::ensure!(
            self.streams.faces.len() >= input.project.plan().units.len(),
            "相机通道与纹理数量不匹配"
        );
        Ok(self.render_impl(input, Some(source)))
    }
    fn render_impl(
        &mut self,
        input: Inputs,
        mut source: Option<&mut dyn crate::video::FrameSource>,
    ) -> Vec<bool> {
        let Inputs {
            project,
            craft,
            time,
            ocean,
            view,
            output,
        } = input;
        let p = project.plan();
        let mut active: Vec<_> = p
            .units
            .iter()
            .enumerate()
            .map(|(i, c)| c.enabled && view.receiving(i))
            .collect();
        if *p != self.last_plan {
            self.last_design = None;
            self.last_cad = None;
            self.hardware = Geometry::new(&self.d, &equipment(p));
            self.last_plan = p.clone();
        }
        if ocean.set != self.site {
            self.world = Geometry::new(&self.d, &site(ocean.set));
            self.site = ocean.set
        }
        if p.units.iter().any(|c| c.enabled && c.camera.warped()) && self.work.faces.len() != 5 {
            let edge = self.streams.w * 3 / 4;
            self.work = Images::new(&self.d, &self.textures, edge, edge, 5);
        }
        let mut u = Uniform::zeroed();
        let tf = craft.transform();
        u.rig = tf.to_cols_array();
        u.inverse = tf.inverse().to_cols_array();
        u.env = [time, ocean.range, ocean.sun, ocean.lights];
        u.flags = [
            p.units.len() as f32,
            p.lamps.len() as f32,
            ocean.dust,
            view.selected.map_or(0., |i| i as f32 + 1.),
        ];
        u.stitch = [
            view.stitch as u8 as f32,
            view.radius,
            view.sources as u8 as f32,
            view.fusion.az + std::f32::consts::FRAC_PI_2,
        ];
        u.tune = [
            view.blend.mode as f32,
            view.blend.limit.max(1.) / 255.,
            f32::from(view.blend.water),
            0.,
        ];
        u.size = project
            .robot
            .scale()
            .extend(view.mark as u8 as f32)
            .to_array();
        let aspect = self.views.aspect();
        let mut orbit = view.editor;
        orbit.distance *= (1.46 / self.cad_aspect).max(1.);
        self.last_editor = orbit.camera(self.cad_aspect, 35.);
        u.cameras[SCENE] = Cam::new(view.scene.camera(aspect, 41.), tf, 1.);
        u.cameras[EDITOR] = Cam::new(self.last_editor, Mat4::IDENTITY, 1.);
        u.cameras[FUSION] = Cam::new(view.fusion.camera(aspect, 49.), tf, 1.);
        for (i, l) in p.lamps.iter().enumerate() {
            u.lamps[i] = [
                tf.transform_point3(l.pose.pos())
                    .extend(l.power * l.light.lumen / 1500.)
                    .to_array(),
                tf.transform_vector3(l.pose.dir())
                    .extend((l.light.beam.to_radians() * 0.5).cos())
                    .to_array(),
            ];
        }
        for (i, c) in p.units.iter().enumerate() {
            if let Some(src) = source.as_deref_mut() {
                let req = crate::video::Request {
                    unit: c,
                    layer: i,
                    pts_us: src.timestamp_us(),
                    width: self.streams.w,
                    height: self.streams.h,
                };
                let frame = src.acquire(&req).filter(|f| f.matches(&req));
                active[i] &= frame.is_some();
                if let Some(frame) = frame.filter(|_| active[i]) {
                    let mut dst = self.streams.tex.as_image_copy();
                    dst.origin.z = i as u32;
                    self.q.write_texture(
                        dst,
                        frame.rgba,
                        TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(self.streams.w * 4),
                            rows_per_image: Some(self.streams.h),
                        },
                        Extent3d {
                            width: self.streams.w,
                            height: self.streams.h,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            }
            u.cameras[i] = Cam::new(
                c.optic(ocean.zoom),
                tf,
                if !active[i] {
                    0.
                } else if c.main {
                    2.
                } else {
                    1.
                },
            );
            u.cameras[i].gain[..3].copy_from_slice(&view.blend.gains[i]);
        }
        let design = (source.is_none() && output == Output::Design && view.signal_loss == 0)
            .then_some(PreviewKey {
                craft,
                time,
                ocean,
                scene: view.scene,
                fusion: view.fusion,
                stitch: view.stitch,
                radius: view.radius,
                body: view.body,
                sources: view.sources,
                blend: view.blend,
            });
        let reuse = design.is_some() && self.last_design == design;
        self.last_design = design;
        if !reuse && (output != Output::Layout || view.selected.is_some()) {
            self.sensor_batches += 1;
        }
        self.q.write_buffer(&self.ubo, 0, bytemuck::bytes_of(&u));
        let mut enc = self.d.create_command_encoder(&Default::default());
        if !reuse {
            for (i, c) in p.units.iter().enumerate() {
                if source.is_some() {
                    if !active[i] {
                        drop(self.streams.pass(&mut enc, i));
                    }
                    continue;
                }
                let fish = c.camera.warped() && active[i];
                if output == Output::Layout && view.selected != Some(i) {
                    continue;
                }
                if !fish {
                    let mut r = self.streams.pass(&mut enc, i);
                    if active[i] {
                        self.draw(&mut r, i as u32, true, true);
                    }
                    continue;
                }
                // A wide equidistant sensor cannot be obtained by stretching a single
                // rectilinear image. Render the front hemisphere with five 90-degree faces.
                for face in 0..5 {
                    let mut r = self.work.pass(&mut enc, face);
                    self.draw(&mut r, i as u32 + 128 * (1 + face as u32), true, true);
                }
                {
                    let mut r = self.streams.pass(&mut enc, i);
                    r.set_pipeline(&self.warp);
                    r.set_bind_group(0, &self.uniform, &[]);
                    r.set_bind_group(1, &self.work.bindings, &[]);
                    r.draw(0..3, i as u32..i as u32 + 1);
                }
            }
        }
        // Simulation advances independently. A static drawing is reusable.
        let key = (view.editor, self.cad_aspect, view.selected, view.mark);
        if matches!(output, Output::Layout | Output::Design) && self.last_cad != Some(key) {
            self.last_cad = Some(key);
            self.draw(&mut self.cad.pass(&mut enc, 0), EDITOR as u32, false, true);
        }
        if output == Output::Reference {
            // The trace scratch layer is free while the comparison is open.
            // Render its reference first and keep the live plan on layer 2.
            self.fusion_pass(&mut self.views.pass(&mut enc, 1), view.stitch, view.body);
        }
        if !reuse && matches!(output, Output::Monitor | Output::Design) {
            if source.is_none() {
                self.draw(&mut self.views.pass(&mut enc, 0), SCENE as u32, true, true);
            } else {
                drop(self.views.pass(&mut enc, 0));
            }
            self.fusion_pass(&mut self.views.pass(&mut enc, 2), view.stitch, view.body);
        }
        self.last_fusion = (output == Output::Monitor).then_some((view.stitch, view.body));
        self.q.submit([enc.finish()]);
        self.frames += 1;
        active
    }
    fn fusion_pass(&self, r: &mut RenderPass, stitch: Stitch, body: bool) {
        if stitch == Stitch::Depth {
            self.draw(r, FUSION as u32, false, false);
            r.set_pipeline(&self.reconstruct);
            r.set_bind_group(1, &self.streams.bindings, &[]);
            r.set_index_buffer(self.grid.slice(..), IndexFormat::Uint32);
            r.draw_indexed(0..self.grid_len, 0, 0..self.last_plan.units.len() as u32);
            if body {
                r.set_pipeline(&self.geo);
                self.hull.draw(r, FUSION as u32 + 64);
                self.hardware.draw(r, FUSION as u32 + 64);
            }
        } else {
            self.draw(
                r,
                FUSION as u32,
                false,
                body && matches!(stitch, Stitch::Bowl | Stitch::Flat),
            );
        }
    }

    /// Diagnose the two largest pre-seam contributors without touching the
    /// displayed fusion or the raw inputs. Restore the normal uniform even
    /// when readback fails. View layer 1 is reserved for diagnostics.
    pub fn contributors(&self, show_sources: bool) -> anyhow::Result<[Vec<u8>; 2]> {
        let (stitch, body) = self
            .last_fusion
            .ok_or_else(|| anyhow::anyhow!("请等待实时融合画面更新"))?;
        let offset = std::mem::offset_of!(Uniform, stitch) as u64 + 8;
        let set = |v: f32| {
            self.q
                .write_buffer(&self.ubo, offset, bytemuck::bytes_of(&v))
        };
        let read = |v: f32| {
            set(v);
            let mut enc = self.d.create_command_encoder(&Default::default());
            self.fusion_pass(&mut self.views.pass(&mut enc, 1), stitch, body);
            self.q.submit([enc.finish()]);
            crate::verify::read(&self.d, &self.q, &self.views.tex, 1)
        };
        let pair = read(41.).and_then(|a| read(42.).map(|b| [a, b]));
        set(f32::from(show_sources));
        pair
    }
    /// Trace just the clicked pixel using the frozen sensor array and uniforms.
    /// The inactive layout target acts as scratch. No monitor pixels or camera
    /// textures are overwritten. Normal streaming does not use this readback.
    pub fn trace(&self, uv: [f32; 2]) -> anyhow::Result<Origin> {
        let (stitch, body) = self
            .last_fusion
            .ok_or_else(|| anyhow::anyhow!("融合图尚未就绪"))?;
        let x = ((uv[0] * self.views.w as f32) as u32).min(self.views.w - 1);
        let y = ((uv[1] * self.views.h as f32) as u32).min(self.views.h - 1);
        let read = |flag: f32| -> anyhow::Result<u32> {
            // Each new monitor or layout frame rewrites the entire uniform.
            let offset = std::mem::offset_of!(Uniform, stitch) as u64 + 8;
            self.q
                .write_buffer(&self.ubo, offset, bytemuck::bytes_of(&flag));
            let mut enc = self.d.create_command_encoder(&Default::default());
            {
                let mut pass = self.views.pass(&mut enc, 1);
                pass.set_scissor_rect(x, y, 1, 1);
                self.fusion_pass(&mut pass, stitch, body);
            }
            self.q.submit([enc.finish()]);
            let bytes = read_region(
                &self.d,
                &self.q,
                &self.views.tex,
                Origin3d { x, y, z: 1 },
                1,
                1,
            )?;
            Ok(u32::from_le_bytes(bytes[..4].try_into()?))
        };
        let decode = |bits: u32| -> anyhow::Result<Contributor> {
            let slot = (bits & 31) as usize;
            let code = ((bits >> 5) & 127) as u8;
            anyhow::ensure!(
                (1..=101).contains(&code)
                    && self
                        .last_plan
                        .units
                        .get(slot)
                        .is_some_and(|u| u.enabled && !u.main),
                "来源编码与当前通道不匹配"
            );
            Ok(Contributor {
                slot,
                share: code - 1,
                uv: [
                    ((bits >> 12) & 1023) as f32 / 1023.,
                    (bits >> 22) as f32 / 1023.,
                ],
            })
        };
        match read(2.)? {
            0 => Ok(Origin::NoFeed),
            u32::MAX => Ok(Origin::Vehicle),
            bits => {
                let first = decode(bits)?;
                let other = if first.share < 100 {
                    match read(3. + first.slot as f32)? {
                        0 => None,
                        v => Some(decode(v)?),
                    }
                } else {
                    None
                };
                Ok(Origin::Sources(first, other))
            }
        }
    }
    fn draw(&self, r: &mut RenderPass, idx: u32, world: bool, body: bool) {
        if idx == FUSION as u32 {
            r.set_pipeline(&self.merge);
            r.set_bind_group(1, &self.streams.bindings, &[])
        } else {
            r.set_pipeline(&self.sky)
        }
        r.set_bind_group(0, &self.uniform, &[]);
        r.draw(0..3, idx..idx + 1);
        r.set_pipeline(&self.geo);
        if world {
            self.world.draw(r, idx)
        }
        if body {
            self.hull.draw(r, idx + 64);
            self.hardware.draw(r, idx + 64)
        }
    }
}
