//! Forward renderer: instanced meshes, one shadowed sun, point lights, sprites and debug lines.
//!
//! Tuned for tiled mobile GPUs: one main pass, tonemapping in the shader, and transient MSAA and depth
//! targets that never need to leave tile memory.

mod gpu;
mod mesh;
mod solid;
mod custom;
#[cfg(feature = "text")]
mod text;
mod textures;
mod timer;
mod ui;
mod vector;

pub use gpu::*;
pub use mesh::*;
pub use vector::*;

use dumb_engine::*;
use std::{collections::HashMap, sync::Arc};
use textures::Textures;

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SHADOW_SIZE: u32 = 2048;
const MAX_LIGHTS: usize = 16;
const MAX_VIEWS: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ViewUniform {
    clip: [f32; 16],
    shadow: [f32; 16],
    eye: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky: [f32; 4],
    count: [u32; 4],
    lights: [[f32; 8]; MAX_LIGHTS],
}
const VIEW_STRIDE: u64 = (size_of::<ViewUniform>() as u64).next_multiple_of(256);

/// 72 bytes. `params` is metallic, roughness, emissive for meshes and the UV rectangle for sprites.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    rows: [[f32; 4]; 3],
    color: [u16; 4],
    params: [f32; 4],
}
impl Instance {
    fn new(a: &Affine3A, color: Color, params: [f32; 4]) -> Self {
        let (x, y, z, t) = (a.x_axis, a.y_axis, a.z_axis, a.translation);
        Instance {
            rows: [[x.x, y.x, z.x, t.x], [x.y, y.y, z.y, t.y], [x.z, y.z, z.z, t.z]],
            color: color.0.map(f32_to_f16),
            params,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LineVertex {
    pos: [f32; 3],
    color: [u8; 4],
}

/// Reverse-Z perspective from the tangents of the left, right, bottom and top view angles.
/// Asymmetric, as XR eyes are.
pub fn perspective([l, r, b, t]: [f32; 4], near: f32, far: f32) -> Mat4 {
    Mat4::from_cols(
        vec4(2.0 / (r - l), 0.0, 0.0, 0.0),
        vec4(0.0, 2.0 / (t - b), 0.0, 0.0),
        vec4((r + l) / (r - l), (t + b) / (t - b), near / (far - near), -1.0),
        vec4(0.0, 0.0, near * far / (far - near), 0.0),
    )
}

/// Maps view depth `z0` to 0 and `z1` to 1; pass far first for reverse-Z.
fn orthographic(half_w: f32, half_h: f32, z0: f32, z1: f32) -> Mat4 {
    Mat4::from_cols(
        vec4(1.0 / half_w, 0.0, 0.0, 0.0),
        vec4(0.0, 1.0 / half_h, 0.0, 0.0),
        vec4(0.0, 0.0, 1.0 / (z0 - z1), 0.0),
        vec4(0.0, 0.0, z0 / (z0 - z1), 1.0),
    )
}

/// A camera, ready to render.
#[derive(Clone, Copy, Debug)]
pub struct CameraView {
    pub world: Affine3A,
    /// Clip from view space, reverse-Z.
    pub proj: Mat4,
    /// With an alpha below 1 the picture becomes transparent there, for headsets that show the room.
    pub background: Color,
    /// Whether canvases that are a `Hud` lie over this picture. Otherwise they are where their entities are.
    pub hud: bool,
}

impl CameraView {
    pub fn from_camera(c: &Camera, world: Affine3A, aspect: f32) -> Self {
        let (near, far) = (c.near.max(1e-3), c.far.max(c.near + 0.01));
        // Near and far are swapped: reverse-Z spreads float precision evenly over distance.
        let proj = if c.projection == Projection::Orthographic {
            let (h, w) = (c.size * 0.5, c.size * 0.5 * aspect);
            orthographic(w, h, far, near)
        } else {
            let t = (c.fov.clamp(1.0, 179.0).to_radians() * 0.5).tan();
            perspective([-t * aspect, t * aspect, -t, t], near, far)
        };
        let (_, r, t) = world.to_scale_rotation_translation();
        // There is nothing behind a window or a picture.
        let [cr, cg, cb, _] = c.background.0;
        CameraView { world: Affine3A::from_rotation_translation(r, t), proj, background: Color([cr, cg, cb, 1.0]), hud: false }
    }
    /// The world's main camera, as the player sees it on a screen.
    pub fn main(w: &World, aspect: f32) -> Option<Self> {
        let (c, g) = w.query::<(&Camera, &GlobalTransform)>().iter().max_by_key(|(c, _)| c.priority)?;
        Some(CameraView { hud: true, ..Self::from_camera(c, g.affine(), aspect) })
    }
    pub fn clip(&self) -> Mat4 {
        self.proj * Mat4::from(self.world.inverse())
    }
    /// World ray through a point given in 0..1 from the top left: origin and unit direction.
    pub fn ray(&self, p: Vec2) -> (Vec3, Vec3) {
        let inv = self.clip().inverse();
        let n = vec2(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0);
        let (a, b) = (inv.project_point3(n.extend(1.0)), inv.project_point3(n.extend(0.5)));
        (a, (b - a).normalize())
    }
    /// Where a world point lands, in 0..1 from the top left. `None` when behind the camera.
    pub fn project(&self, p: Vec3) -> Option<Vec2> {
        let c = self.clip() * p.extend(1.0);
        (c.w > 1e-4).then(|| vec2(c.x / c.w * 0.5 + 0.5, 0.5 - c.y / c.w * 0.5))
    }
}

pub struct Target<'a> {
    pub view: &'a wgpu::TextureView,
    pub size: (u32, u32),
    /// The part to draw to, from the top left. The rest is only cleared.
    pub area: (u32, u32),
    pub camera: CameraView,
}

/// Immediate-mode extras: gizmos, grids, and textured panels such as XR UI.
#[derive(Default)]
pub struct Overlay {
    lines: Vec<LineVertex>,
    /// Drawn on top of everything.
    top: Vec<LineVertex>,
    /// Triangles over the scene, under panels.
    handles: Vec<LineVertex>,
    /// Triangles over everything but `top`.
    beams: Vec<LineVertex>,
    /// (transform of a unit quad, texture registered with [`Renderer::register_panel`]). Where the
    /// texture is transparent, the scene shows through.
    pub panels: Vec<(Affine3A, u32)>,
}
impl Overlay {
    pub fn line(&mut self, a: Vec3, b: Vec3, c: Color, on_top: bool) {
        let color = c.0.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
        let v = [a, b].map(|p| LineVertex { pos: p.to_array(), color });
        if on_top { self.top.extend(v) } else { self.lines.extend(v) }
    }
    /// A line with a thickness at either end, which stays visible in a headset. Seen through the scene,
    /// and with `over` also through panels.
    pub fn bar(&mut self, a: Vec3, b: Vec3, width: [f32; 2], c: Color, over: bool) {
        let d = (b - a).normalize_or(Vec3::Z);
        let u = d.any_orthonormal_vector();
        let v = d.cross(u);
        let color = c.0.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
        let p = |end: usize, k: usize| LineVertex { pos: ([a, b][end] + [u + v, v - u, -u - v, u - v][k % 4] * width[end] * 0.5).to_array(), color };
        let out = if over { &mut self.beams } else { &mut self.handles };
        for k in 0..4 {
            out.extend([p(0, k), p(1, k), p(1, k + 1), p(0, k), p(1, k + 1), p(0, k + 1)]);
        }
        for e in [0, 1] {
            out.extend([0, 1, 2, 0, 2, 3].map(|k| p(e, k)));
        }
    }
    pub fn circle(&mut self, a: &Affine3A, r: f32, c: Color, on_top: bool) {
        let p = |i: u32| {
            let (s, k) = (i as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
            a.transform_point3(vec3(k * r, s * r, 0.0))
        };
        (0..48).for_each(|i| self.line(p(i), p(i + 1), c, on_top));
    }
    /// Wireframe of a unit cube under `a`.
    pub fn cube(&mut self, a: &Affine3A, c: Color, on_top: bool) {
        let p = |i: u32| a.transform_point3(vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32) - 0.5);
        for i in 0..8 {
            for bit in [1, 2, 4] {
                if i & bit == 0 {
                    self.line(p(i), p(i | bit), c, on_top)
                }
            }
        }
    }
}

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    format: wgpu::IndexFormat,
    count: u32,
    center: Vec3,
    radius: f32,
    /// Texture id of the model's own texture.
    texture: u32,
    /// Texture id, or 0 for the one above or the component's, and indices.
    parts: Vec<(u32, std::ops::Range<u32>)>,
    /// Name, parent and place at rest, see [`BoneInfo`].
    bones: Vec<(Str, u32, Vec3)>,
    /// See `skin` in the shader.
    skin: Option<wgpu::BindGroup>,
    /// Kept for editor picking only.
    data: Option<Arc<MeshData>>,
}

struct Buffer {
    buf: wgpu::Buffer,
    usage: wgpu::BufferUsages,
}
impl Buffer {
    fn new(d: &wgpu::Device, usage: wgpu::BufferUsages, size: u64) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        Buffer { buf: d.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false }), usage }
    }
    fn write(&mut self, g: &Gpu, data: &[u8]) {
        let n = data.len() as u64;
        if n > self.buf.size() {
            *self = Buffer::new(&g.device, self.usage, n.next_power_of_two());
        } else if n * 8 < self.buf.size() && self.buf.size() > 1 << 20 {
            // Give memory back after a spike.
            *self = Buffer::new(&g.device, self.usage, (n * 2).max(4096).next_power_of_two());
        }
        if n > 0 {
            g.queue.write_buffer(&self.buf, 0, data);
        }
    }
}

#[derive(Clone, Copy)]
enum Pass {
    Shadow,
    Opaque,
    Blended,
}

/// Shader, then mesh and texture, then the part of the mesh. What has the same can be drawn together.
type Key = (u32, u64, u16);
/// Shadows need no textures, so they are drawn in one go.
const WHOLE: u16 = u16::MAX;

struct Pipelines {
    mesh: wgpu::RenderPipeline,
    mesh_blend: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    sprite: wgpu::RenderPipeline,
    panel: wgpu::RenderPipeline,
    vector: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
    line_top: wgpu::RenderPipeline,
    solid_top: wgpu::RenderPipeline,
}

/// Vector images on the GPU: the loaded ones, followed by what is only needed this frame.
struct Vectors {
    layout: wgpu::BindGroupLayout,
    bind: wgpu::BindGroup,
    paths: Buffer,
    data: Buffer,
    packed: Packed,
    images: HashMap<u32, Option<LoadedVector>>,
    /// First path and number of paths of everything that can be drawn.
    frames: Vec<(u32, u32)>,
    dirty: bool,
}
struct LoadedVector {
    image: VectorImage,
    first_frame: u32,
}
impl Vectors {
    fn new(g: &Gpu) -> Self {
        let d = &g.device;
        let entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("vectors"), entries: &[entry(0), entry(1)] });
        let (paths, data) = (Buffer::new(d, wgpu::BufferUsages::STORAGE, 256), Buffer::new(d, wgpu::BufferUsages::STORAGE, 256));
        let bind = Self::bind(g, &layout, &paths, &data);
        Vectors { layout, bind, paths, data, packed: Packed::default(), images: HashMap::new(), frames: vec![], dirty: false }
    }
    fn bind(g: &Gpu, layout: &wgpu::BindGroupLayout, paths: &Buffer, data: &Buffer) -> wgpu::BindGroup {
        let entries = [(0, paths), (1, data)].map(|(binding, b)| wgpu::BindGroupEntry { binding, resource: b.buf.as_entire_binding() });
        g.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
    }
    fn push(&mut self, size: Vec2, shapes: &[VectorShape]) -> u32 {
        let first = self.packed.paths.len() as u32;
        shapes.iter().for_each(|s| self.packed.add(s, size));
        self.frames.push((first, shapes.len() as u32));
        self.dirty = true;
        self.frames.len() as u32 - 1
    }
    fn ensure(&mut self, w: &World, id: u32, failed: &mut Vec<String>) {
        if self.images.contains_key(&id) {
            return;
        }
        let path = w.str(Str(id));
        let loaded = match VectorImage::load(w, path) {
            Ok((image, missing)) => {
                if !missing.is_empty() {
                    failed.push(format!("{path}: not supported and left out: {}", missing.join(", ")));
                }
                let first_frame = self.frames.len() as u32;
                image.frames.iter().for_each(|f| _ = self.push(image.size, f));
                // The shapes themselves are only needed again to move between frames.
                let image = if image.frames.len() > 1 { image } else { VectorImage { size: image.size, frames: vec![vec![]] } };
                Some(LoadedVector { image, first_frame })
            }
            Err(e) => {
                failed.push(format!("{path}: {e}"));
                None
            }
        };
        self.images.insert(id, loaded);
    }
    /// The piece of a sprite's texture to show now, and 0, or 1 + its frame if it is a vector image.
    fn frame(&mut self, w: &World, e: Entity, s: &Sprite) -> Option<(Vec2, Vec2, u32)> {
        let anim = w.get::<SpriteAnimation>(e);
        let (lo, hi) = anim.map_or((s.uv_min, s.uv_max), |a| a.cell(s.uv_min, s.uv_max));
        let mut frame = 0;
        if let Some(v) = self.images.get(&s.texture.0.0) {
            let v = v.as_ref()?;
            let n = v.image.frames.len() as i32;
            frame = 1 + v.first_frame;
            if let Some(a) = anim.filter(|a| n > 1 && a.cells() == 1) {
                let (i, next, t) = a.frames(n);
                frame += i;
                if a.smooth && t > 0.0 && next != i {
                    let (shapes, size) = (v.image.between(i as usize, next as usize, t), v.image.size);
                    frame = 1 + self.push(size, &shapes);
                }
            }
        }
        Some((lo, hi, frame))
    }
    /// 1 + the frame of a text.
    #[cfg(feature = "text")]
    fn place(&mut self, l: &text::Laid) -> u32 {
        let first = self.packed.paths.len() as u32;
        l.glyphs.iter().for_each(|(g, at)| self.packed.place(*g, *at, l.size));
        self.frames.push((first, l.glyphs.len() as u32));
        self.dirty = true;
        self.frames.len() as u32
    }
    fn upload(&mut self, g: &Gpu) {
        if std::mem::take(&mut self.dirty) {
            self.paths.write(g, bytemuck::cast_slice(&self.packed.paths));
            self.data.write(g, bytemuck::cast_slice(&self.packed.data));
            self.bind = Self::bind(g, &self.layout, &self.paths, &self.data);
        }
    }
}

/// A picture, text or panel, and what is drawn before it.
struct Flat {
    /// Over the picture, in its coordinates from -1 to 1.
    screen: bool,
    layer: i32,
    depth: f32,
    /// In its canvas.
    order: u32,
    texture: u32,
    /// 0, or 1 + a frame in [`Vectors`].
    frame: u32,
    instance: Instance,
}

/// Consecutive instances drawn with the same shader, mesh and texture.
struct Batch {
    /// 0, or the string id of a shader circuit.
    shader: u32,
    /// For sprites 0, or 1 + a frame in [`Vectors`].
    mesh: u32,
    texture: u32,
    part: u16,
    range: std::ops::Range<u32>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RenderStats {
    pub instances: usize,
    pub draws: usize,
    pub triangles: usize,
}

#[derive(Clone, Copy)]
pub struct RenderOptions {
    pub format: wgpu::TextureFormat,
    /// 1 or 4.
    pub samples: u32,
    pub shadows: bool,
    /// Keep mesh data in RAM so [`Renderer::pick`] works. For the editor.
    pub picking: bool,
}

/// What every shader can see, and what it takes to bind it again.
struct GlobalLayouts {
    main: wgpu::BindGroupLayout,
    /// The shadow pass cannot bind the map it is writing.
    shadow: wgpu::BindGroupLayout,
    shadow_view: wgpu::TextureView,
    shadow_sampler: wgpu::Sampler,
    views: wgpu::Buffer,
    skin: wgpu::BindGroupLayout,
}
impl GlobalLayouts {
    fn bind_skin(&self, d: &wgpu::Device, b: &wgpu::Buffer) -> wgpu::BindGroup {
        let entries = &[wgpu::BindGroupEntry { binding: 0, resource: b.as_entire_binding() }];
        d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.skin, entries })
    }
    fn bind(&self, d: &wgpu::Device, poses: &Buffer) -> (wgpu::BindGroup, wgpu::BindGroup) {
        use wgpu::BindingResource as R;
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let view = wgpu::BufferBinding { buffer: &self.views, offset: 0, size: wgpu::BufferSize::new(size_of::<ViewUniform>() as u64) };
        let (view, pose) = (entry(0, R::Buffer(view)), entry(3, poses.buf.as_entire_binding()));
        let bind = |layout, entries: &[_]| d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries });
        let map = [entry(1, R::TextureView(&self.shadow_view)), entry(2, R::Sampler(&self.shadow_sampler))];
        let [a, b] = map;
        (bind(&self.main, &[view.clone(), pose.clone(), a, b]), bind(&self.shadow, &[view, pose]))
    }
}

pub struct Renderer {
    pub gpu: Gpu,
    opts: RenderOptions,
    pipes: Pipelines,
    custom: custom::Shaders,
    timer: Option<timer::Timer>,
    /// Seconds the graphics card needed for a recent frame. Needs the feature `TIMESTAMP_QUERY`.
    pub gpu_time: Option<f32>,
    globals: wgpu::BindGroup,
    shadow_globals: wgpu::BindGroup,
    globals_layout: GlobalLayouts,
    /// See `poses` in the shader.
    poses: Buffer,
    /// For meshes without bones.
    no_skin: wgpu::BindGroup,
    instances: Buffer,
    lines: Buffer,
    /// Indexed by the asset's string id.
    meshes: HashMap<u32, Option<GpuMesh>>,
    /// Which version we have of the meshes that code makes.
    models: HashMap<u32, u32>,
    textures: Textures,
    vectors: Vectors,
    #[cfg(feature = "text")]
    fonts: text::Fonts,
    targets: Option<((u32, u32), wgpu::TextureView, Option<wgpu::TextureView>)>,
    pub stats: RenderStats,
}

const VERTICES: wgpu::VertexBufferLayout = wgpu::VertexBufferLayout {
    array_stride: size_of::<Vertex>() as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Float16x2, 3 => Unorm8x4],
};
const INSTANCES: wgpu::VertexBufferLayout = wgpu::VertexBufferLayout {
    array_stride: size_of::<Instance>() as u64,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &wgpu::vertex_attr_array![4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float16x4, 8 => Float32x4],
};

/// Without a fragment shader this is for the shadow map.
#[allow(clippy::too_many_arguments)]
fn pipeline(
    d: &wgpu::Device,
    opts: &RenderOptions,
    module: &wgpu::ShaderModule,
    label: &str,
    layout: &wgpu::PipelineLayout,
    vs: &str,
    fs: Option<&str>,
    buffers: &[Option<wgpu::VertexBufferLayout>],
    topology: wgpu::PrimitiveTopology,
    blend: bool,
    write: bool,
    compare: wgpu::CompareFunction,
) -> wgpu::RenderPipeline {
    let is_shadow = fs.is_none();
    let targets = [Some(wgpu::ColorTargetState {
        format: opts.format,
        blend: blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
        write_mask: wgpu::ColorWrites::ALL,
    })];
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState { module, entry_point: Some(vs), compilation_options: Default::default(), buffers },
        primitive: wgpu::PrimitiveState { topology, ..Default::default() },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(write),
            depth_compare: Some(compare),
            stencil: Default::default(),
            bias: if is_shadow { wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 } } else { Default::default() },
        }),
        multisample: wgpu::MultisampleState { count: if is_shadow { 1 } else { opts.samples }, ..Default::default() },
        fragment: fs.map(|f| wgpu::FragmentState { module, entry_point: Some(f), compilation_options: Default::default(), targets: &targets }),
        multiview_mask: None,
        cache: None,
    })
}

impl Renderer {
    pub fn new(gpu: Gpu, opts: RenderOptions) -> Self {
        let d = &gpu.device;
        let module = d.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        let uniform = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: None,
            },
            count: None,
        };
        let pose = wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let frag = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let globals_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[
                uniform,
                pose,
                frag(1, wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                }),
                frag(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)),
            ],
        });
        let shadow_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("shadow"), entries: &[uniform, pose] });
        let skin = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("skin"), entries: &[wgpu::BindGroupLayoutEntry { binding: 0, ..pose }] });
        let textures = Textures::new(&gpu);
        let poses = Buffer::new(d, wgpu::BufferUsages::STORAGE, 48);
        let vectors = Vectors::new(&gpu);

        let size = if opts.shadows { SHADOW_SIZE } else { 1 };
        let shadow_view = d
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("shadow map"),
                size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let shadow_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::LessEqual),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let views = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("views"),
            // And one for what lies over the picture.
            size: VIEW_STRIDE * (MAX_VIEWS as u64 + 1),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_layout = GlobalLayouts { main: globals_layout, shadow: shadow_layout, shadow_view, shadow_sampler, views, skin };
        let no_skin = globals_layout.bind_skin(d, &Buffer::new(d, wgpu::BufferUsages::STORAGE, 16).buf);
        let (globals, shadow_globals) = globals_layout.bind(d, &poses);

        let layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: groups, immediate_size: 0 })
        };
        let main = layout(&[Some(&globals_layout.main), Some(&textures.layout), Some(&globals_layout.skin)]);
        let flat = layout(&[Some(&globals_layout.main), Some(&textures.layout)]);
        let vector = layout(&[Some(&globals_layout.main), Some(&vectors.layout)]);
        let line = layout(&[Some(&globals_layout.main)]);
        let shadow = layout(&[Some(&globals_layout.shadow), None, Some(&globals_layout.skin)]);
        let lb = wgpu::VertexBufferLayout {
            array_stride: size_of::<LineVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4],
        };
        let pipe = |label, layout, vs, fs, buffers: &[_], topology, blend, write, compare| pipeline(d, &opts, &module, label, layout, vs, fs, buffers, topology, blend, write, compare);
        use wgpu::{CompareFunction as Cmp, PrimitiveTopology as Topo};
        let ib = INSTANCES;
        let mesh_buffers = [Some(VERTICES), Some(ib.clone())];
        let line_buffers = [Some(lb)];
        let tri = Topo::TriangleList;
        let pipes = Pipelines {
            mesh: pipe("mesh", &main, "mesh_vs", Some("mesh_opaque_fs"), &mesh_buffers, tri, false, true, Cmp::GreaterEqual),
            mesh_blend: pipe("mesh blend", &main, "mesh_vs", Some("mesh_fs"), &mesh_buffers, tri, true, false, Cmp::GreaterEqual),
            shadow: pipe("shadow", &shadow, "shadow_vs", None, &mesh_buffers, tri, false, true, Cmp::LessEqual),
            sprite: pipe("sprite", &flat, "sprite_vs", Some("sprite_fs"), &[None, Some(ib.clone())], Topo::TriangleStrip, true, false, Cmp::GreaterEqual),
            panel: pipe("panel", &flat, "sprite_vs", Some("panel_fs"), &[None, Some(ib.clone())], Topo::TriangleStrip, true, false, Cmp::GreaterEqual),
            vector: pipe("vector", &vector, "vector_vs", Some("vector_fs"), &[None, Some(ib)], tri, true, false, Cmp::GreaterEqual),
            line: pipe("line", &line, "line_vs", Some("line_fs"), &line_buffers, Topo::LineList, true, false, Cmp::GreaterEqual),
            line_top: pipe("line top", &line, "line_vs", Some("line_fs"), &line_buffers, Topo::LineList, true, false, Cmp::Always),
            solid_top: pipe("solid top", &line, "line_vs", Some("line_fs"), &line_buffers, tri, true, false, Cmp::Always),
        };
        let vertex = wgpu::BufferUsages::VERTEX;
        Renderer {
            instances: Buffer::new(d, vertex, 4096),
            lines: Buffer::new(d, vertex, 4096),
            pipes,
            custom: custom::Shaders::new(main, shadow),
            timer: timer::Timer::new(&gpu),
            gpu_time: None,
            globals,
            shadow_globals,
            globals_layout,
            poses,
            no_skin,
            meshes: HashMap::new(),
            models: HashMap::new(),
            textures,
            vectors,
            #[cfg(feature = "text")]
            fonts: Default::default(),
            targets: None,
            stats: RenderStats::default(),
            opts,
            gpu,
        }
    }

    /// Forgets a cached asset so the next frame loads it again.
    pub fn invalidate(&mut self, w: &mut World, path: &str) {
        let id = w.intern(path).0;
        self.meshes.remove(&id);
        self.textures.remove(id);
        self.custom.map.remove(&id);
        let font = cfg!(feature = "text") && [".ttf", ".otf", ".ttc"].iter().any(|e| path.to_lowercase().ends_with(e));
        if font || self.vectors.images.remove(&id).is_some() {
            // Everything lies in one buffer; the others are quickly made again.
            self.vectors = Vectors::new(&self.gpu);
            #[cfg(feature = "text")]
            {
                self.fonts = Default::default();
            }
        }
    }

    /// Makes a texture usable in [`Overlay::panels`]. Registering the same key again replaces it.
    pub fn register_panel(&mut self, key: u32, view: &wgpu::TextureView) {
        self.textures.insert_view(&self.gpu, textures::PANEL | key, view);
    }

    fn ensure_mesh(&mut self, w: &mut World, id: u32, failed: &mut Vec<String>) {
        if self.meshes.contains_key(&id) {
            return;
        }
        let path = &w.str(Str(id)).to_string();
        let mesh = match MeshData::load(w, path) {
            Ok(m) => {
                let d = &self.gpu.device;
                let upload = |usage, bytes: &[u8]| {
                    let size = (bytes.len() as u64).next_multiple_of(4);
                    let b = d.create_buffer(&wgpu::BufferDescriptor { label: Some(path), size, usage, mapped_at_creation: true });
                    b.get_mapped_range_mut(..).expect("mapped").slice(..bytes.len()).copy_from_slice(bytes);
                    b.unmap();
                    b
                };
                let vertices = upload(wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(&m.vertices));
                let (indices, format) = if m.vertices.len() <= 65536 {
                    let i: Vec<u16> = m.indices.iter().map(|i| *i as u16).collect();
                    (upload(wgpu::BufferUsages::INDEX, bytemuck::cast_slice(&i)), wgpu::IndexFormat::Uint16)
                } else {
                    (upload(wgpu::BufferUsages::INDEX, bytemuck::cast_slice(&m.indices)), wgpu::IndexFormat::Uint32)
                };
                let skin = (!m.skin.is_empty()).then(|| {
                    self.globals_layout.bind_skin(d, &upload(wgpu::BufferUsages::STORAGE, bytemuck::cast_slice(&m.skin)))
                });
                let (center, radius) = m.bounds();
                let mut texture = 0;
                if let Some(t) = &m.texture {
                    texture = textures::EMBEDDED | id;
                    if let Err(e) = self.textures.insert_encoded(&self.gpu, texture, t) {
                        failed.push(format!("{path}: {e}"));
                    }
                }
                let count = m.indices.len() as u32;
                let mut from = 0;
                let part = |(path, end): &(String, u32)| (w.intern(path).0, std::mem::replace(&mut from, *end)..*end);
                let parts = if m.parts.is_empty() { vec![(0, 0..count)] } else { m.parts.iter().map(part).collect() };
                let bones = m.bones.iter().map(|b| (w.intern(&b.name), b.parent, b.rest)).collect();
                let data = self.opts.picking.then(|| Arc::new(MeshData { texture: None, ..m }));
                Some(GpuMesh { vertices, indices, format, count, center, radius, texture, parts, bones, skin, data })
            }
            Err(e) => {
                failed.push(format!("{path}: {e}"));
                None
            }
        };
        self.meshes.insert(id, mesh);
        if let Some(v) = w.resource::<Models>().and_then(|m| m.version(path)) {
            self.models.insert(id, v);
        }
    }

    /// Renders the world into up to four targets of the same size. Submits its own commands.
    pub fn render(&mut self, w: &mut World, targets: &[Target], overlay: &Overlay) {
        assert!(targets.len() <= MAX_VIEWS && targets.iter().all(|t| t.size == targets[0].size));
        let Some(first) = targets.first() else { return };

        let models = w.resource::<Models>();
        self.models.retain(|id, version| {
            let same = models.and_then(|m| m.version(w.str(Str(*id)))) == Some(*version);
            if !same {
                self.meshes.remove(id);
            }
            same
        });
        // Load whatever became visible. Failures are cached, so each is logged once.
        let mut failed = vec![];
        let mut need: Vec<(u32, u32)> = w.query::<(&MeshRenderer, Option<&ModelMesh>)>().iter().map(|(m, made)| (mesh_id(m, made), m.texture.0.0)).collect();
        need.extend(w.query::<&Sprite>().iter().map(|s| (0, s.texture.0.0)));
        let mut shaders: Vec<u32> = w.query::<&MeshRenderer>().iter().map(|m| m.shader.0.0).filter(|s| *s != 0).collect();
        shaders.sort_unstable();
        shaders.dedup();
        shaders.into_iter().for_each(|s| self.custom.ensure(&self.gpu, &self.opts, w, s, &mut failed));
        need.sort_unstable();
        need.dedup();
        for (m, t) in need {
            if m != 0 {
                self.ensure_mesh(w, m, &mut failed);
            }
            if m == 0 && VectorImage::is_vector(w.str(Str(t))) {
                self.vectors.ensure(w, t, &mut failed);
            } else if let Err(e) = self.textures.ensure(&self.gpu, w, t) {
                failed.push(e);
            }
        }
        let mut parts: Vec<u32> = self.meshes.values().flatten().flat_map(|m| &m.parts).map(|p| p.0).filter(|t| *t != 0).collect();
        parts.sort_unstable();
        parts.dedup();
        failed.extend(parts.into_iter().filter_map(|t| self.textures.ensure(&self.gpu, w, t).err()));
        #[cfg(feature = "text")]
        if self.fonts.update(w, texts(w), &mut self.vectors.packed, &mut failed) {
            self.vectors.dirty = true;
        }
        for f in failed {
            w.log(Level::Error, f);
        }

        // Lights.
        let mut sun = (Vec3::Y, Color::BLACK, 0.0, false);
        let mut points = vec![];
        let eye: Vec3 = first.camera.world.translation.into();
        for (l, g) in w.query::<(&Light, &GlobalTransform)>() {
            if l.kind == LightKind::Point {
                points.push((g.t, *l));
            } else if l.intensity > sun.2 {
                sun = (-g.forward(), l.color, l.intensity, l.shadows && self.opts.shadows);
            }
        }
        points.sort_by(|a, b| a.0.distance_squared(eye).total_cmp(&b.0.distance_squared(eye)));
        points.truncate(MAX_LIGHTS);
        let (shadow_clip, shadow_center) = shadow_matrix(&first.camera, sun.0);

        // Instances.
        let planes: Vec<[Vec4; 5]> = targets.iter().map(|t| frustum(&t.camera.clip())).collect();
        let visible = |c: Vec3, r: f32| planes.iter().any(|p| p.iter().all(|p| p.truncate().dot(c) + p.w > -r));
        let mut opaque: Vec<(Key, Instance)> = vec![];
        let mut casters: Vec<(Key, Instance)> = vec![];
        let mut blended: Vec<(f32, Key, Instance)> = vec![];
        let joints = Joints::new(w);
        let mut poses: Vec<[Vec4; 3]> = vec![];
        for (e, m, made, g) in w.query::<(Entity, &MeshRenderer, Option<&ModelMesh>, &GlobalTransform)>() {
            let mesh = mesh_id(m, made);
            let Some(Some(gm)) = self.meshes.get(&mesh) else { continue };
            let a = g.affine();
            let c = a.transform_point3(gm.center);
            let pose = joints.pose(e, gm, &a);
            let r = pose.as_ref().map_or(gm.radius, |p| reach(p, gm)) * g.x.length().max(g.y.length()).max(g.z.length());
            let custom = self.custom.get(m.shader.0.0);
            let (displaces, transparent) = custom.map_or((false, false), |c| (c.shadow.is_some(), c.transparent));
            let transparent = transparent || m.color.0[3] < 1.0;
            // Only the shader knows where it moves things.
            let seen = displaces || visible(c, r);
            let casts = sun.3 && m.cast_shadows && !transparent && c.distance(shadow_center) < SHADOW_RADIUS * 1.5 + r;
            if !seen && !casts {
                continue;
            }
            // See `posed` in the shader.
            let bones = match pose {
                None => 0.0,
                Some(p) => {
                    let first = poses.len();
                    poses.extend(p.iter().map(|a| Mat4::from(*a)).map(|m| [m.row(0), m.row(1), m.row(2)]));
                    first as f32 + 1.0
                }
            };
            let i = Instance::new(&a, m.color, [m.metallic, m.roughness, m.emissive, bones]);
            let tex = if m.texture.0 == Str::EMPTY { gm.texture } else { m.texture.0.0 };
            let shader = if custom.is_some() { m.shader.0.0 } else { 0 };
            if casts {
                casters.push(((if displaces { shader } else { 0 }, (mesh as u64) << 32, WHOLE), i));
            }
            for (n, part) in gm.parts.iter().enumerate().filter(|_| seen) {
                let key = (shader, (mesh as u64) << 32 | if part.0 == 0 { tex } else { part.0 } as u64, n as u16);
                if transparent {
                    blended.push((-c.distance_squared(eye), key, i));
                } else {
                    opaque.push((key, i));
                }
            }
        }
        opaque.sort_unstable_by_key(|i| i.0);
        casters.sort_unstable_by_key(|i| i.0);
        blended.sort_by(|a, b| a.0.total_cmp(&b.0));
        let before = self.poses.buf.size();
        self.poses.write(&self.gpu, bytemuck::cast_slice(&poses));
        if self.poses.buf.size() != before {
            (self.globals, self.shadow_globals) = self.globals_layout.bind(&self.gpu.device, &self.poses);
        }

        // What only this frame needs goes behind the loaded images and is dropped again below.
        let fixed = (self.vectors.packed.paths.len(), self.vectors.packed.data.len(), self.vectors.frames.len());
        let mut sprites: Vec<Flat> = vec![];
        let fwd: Vec3 = (-first.camera.world.z_axis).into();
        for (e, s, g) in w.query::<(Entity, &Sprite, &GlobalTransform)>().without::<UiPlace>() {
            let a = g.affine() * Affine3A::from_scale(s.size.extend(1.0));
            if !visible(g.t, Vec3::from(a.x_axis).length() + Vec3::from(a.y_axis).length()) {
                continue;
            }
            let Some((lo, hi, frame)) = self.vectors.frame(w, e, s) else { continue };
            let instance = Instance::new(&a, s.color, [lo.x, lo.y, hi.x, hi.y]);
            sprites.push(Flat { screen: false, layer: s.layer, depth: -(g.t - eye).dot(fwd), order: 0, texture: s.texture.0.0, frame, instance });
        }
        #[cfg(feature = "text")]
        for (t, g) in w.query::<(&Text, &GlobalTransform)>().without::<UiPlace>() {
            let Some(l) = self.fonts.get(w, t).filter(|l| !l.glyphs.is_empty()) else { continue };
            let a = g.affine() * text::text_quad(t, l.size);
            if visible(a.translation.into(), Vec3::from(a.x_axis).length() + Vec3::from(a.y_axis).length()) {
                let frame = self.vectors.place(l);
                let instance = Instance::new(&a, t.color, [0.0, 0.0, 1.0, 1.0]);
                sprites.push(Flat { screen: false, layer: t.layer, depth: -(g.t - eye).dot(fwd), order: 0, texture: 0, frame, instance });
            }
        }
        self.draw_ui(w, first.camera.hud, eye, fwd, &mut sprites);
        for (a, key) in &overlay.panels {
            let d = -(Vec3::from(a.translation) - eye).dot(fwd);
            let instance = Instance::new(a, Color::WHITE, [0.0, 0.0, 1.0, 1.0]);
            sprites.push(Flat { screen: false, layer: i32::MAX, depth: d, order: 0, texture: textures::PANEL | key, frame: 0, instance });
        }
        sprites.sort_by(|a, b| (a.screen, a.layer).cmp(&(b.screen, b.layer)).then(a.depth.total_cmp(&b.depth)).then((a.order, a.texture, a.frame).cmp(&(b.order, b.texture, b.frame))));
        let on_screen = sprites.iter().filter(|s| s.screen).count() as u32;

        // One instance buffer for everything, split into batches.
        let mut data: Vec<Instance> = Vec::with_capacity(opaque.len() + casters.len() + blended.len() + sprites.len());
        let mut batch = |items: &mut dyn Iterator<Item = (Key, Instance)>| {
            let mut out: Vec<Batch> = vec![];
            for ((shader, key, part), i) in items {
                let (mesh, texture, n) = ((key >> 32) as u32, key as u32, data.len() as u32);
                match out.last_mut() {
                    Some(b) if (b.shader, b.mesh, b.texture, b.part) == (shader, mesh, texture, part) => b.range.end += 1,
                    _ => out.push(Batch { shader, mesh, texture, part, range: n..n + 1 }),
                }
                data.push(i);
            }
            out
        };
        let opaque = batch(&mut opaque.into_iter());
        let casters = batch(&mut casters.into_iter());
        let blended = batch(&mut blended.into_iter().map(|b| (b.1, b.2)));
        let sprites = batch(&mut sprites.into_iter().map(|s| ((0, (s.frame as u64) << 32 | s.texture as u64, s.screen as u16), s.instance)));
        self.instances.write(&self.gpu, bytemuck::cast_slice(&data));
        let vectors = &mut self.vectors;
        vectors.upload(&self.gpu);
        if vectors.frames.len() > fixed.2 {
            vectors.packed.paths.truncate(fixed.0);
            vectors.packed.data.truncate(fixed.1);
        }
        let lines: Vec<LineVertex> = [&overlay.lines, &overlay.handles, &overlay.beams, &overlay.top].into_iter().flatten().copied().collect();
        self.lines.write(&self.gpu, bytemuck::cast_slice(&lines));
        self.stats = RenderStats { instances: data.len(), ..Default::default() };

        let mut lights = [[0.0; 8]; MAX_LIGHTS];
        for (o, (p, l)) in lights.iter_mut().zip(&points) {
            let c = l.color.0.map(|c| c * l.intensity);
            *o = [p.x, p.y, p.z, l.range.max(0.01), c[0], c[1], c[2], 0.0];
        }
        let s = sun.1.0.map(|c| c * sun.2);
        for (i, t) in targets.iter().enumerate() {
            let e: Vec3 = t.camera.world.translation.into();
            let bg = t.camera.background.0;
            let u = ViewUniform {
                clip: t.camera.clip().to_cols_array(),
                shadow: shadow_clip.to_cols_array(),
                eye: e.extend(1.0).to_array(),
                sun_dir: sun.0.extend(sun.3 as u32 as f32).to_array(),
                sun_color: s,
                // A floor on ambient light, so unlit scenes are dim rather than black.
                sky: [bg[0] * 0.5 + 0.12, bg[1] * 0.5 + 0.13, bg[2] * 0.5 + 0.15, w.time().elapsed as f32],
                count: [points.len() as u32, t.area.0, t.area.1, 0],
                lights,
            };
            self.gpu.queue.write_buffer(&self.globals_layout.views, VIEW_STRIDE * i as u64, bytemuck::bytes_of(&u));
            if on_screen > 0 && i == 0 {
                // Coordinates of the picture, in front of everything.
                let clip = Mat4::from_cols(Vec4::X, Vec4::Y, Vec4::ZERO, vec4(0.0, 0.0, 1.0, 1.0)).to_cols_array();
                self.gpu.queue.write_buffer(&self.globals_layout.views, VIEW_STRIDE * MAX_VIEWS as u64, bytemuck::bytes_of(&ViewUniform { clip, ..u }));
            }
        }

        self.ensure_targets(first.size);
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        let mut stats = self.stats;
        if let Some(t) = &mut self.timer {
            self.gpu_time = t.read(&self.gpu).or(self.gpu_time);
        }
        let timer = self.timer.as_ref().filter(|t| t.ready());
        if sun.3 {
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                depth_stencil_attachment: Some(depth_attachment(&self.globals_layout.shadow_view, 1.0, wgpu::StoreOp::Store)),
                timestamp_writes: timer.map(|t| t.writes(true, false)),
                ..Default::default()
            });
            p.set_bind_group(0, &self.shadow_globals, &[0]);
            self.draw(&mut p, &casters, Pass::Shadow, &mut stats);
        }
        let (_, depth, msaa) = self.targets.as_ref().unwrap();
        for (i, t) in targets.iter().enumerate() {
            let b = t.camera.background.0;
            // Blending leaves colours multiplied by alpha, so they have to start out that way.
            let [r, g, bl] = [b[0], b[1], b[2]].map(|c| (c * b[3]) as f64);
            let clear = wgpu::Color { r, g, b: bl, a: b[3] as f64 };
            let (view, resolve_target, store) = match msaa {
                Some(m) => (m, Some(t.view), wgpu::StoreOp::Discard),
                None => (t.view, None, wgpu::StoreOp::Store),
            };
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store },
                })],
                depth_stencil_attachment: Some(depth_attachment(depth, 0.0, wgpu::StoreOp::Discard)),
                timestamp_writes: timer.and_then(|t| {
                    let (first, last) = (i == 0 && !sun.3, i + 1 == targets.len());
                    (first || last).then(|| t.writes(first, last))
                }),
                ..Default::default()
            });
            p.set_bind_group(0, &self.globals, &[(VIEW_STRIDE * i as u64) as u32]);
            if t.area != t.size {
                p.set_viewport(0.0, 0.0, t.area.0 as f32, t.area.1 as f32, 0.0, 1.0);
                p.set_scissor_rect(0, 0, t.area.0, t.area.1);
            }
            self.draw(&mut p, &opaque, Pass::Opaque, &mut stats);
            let depth_lines = overlay.lines.len() as u32;
            let handles = depth_lines + overlay.handles.len() as u32;
            let beams = handles + overlay.beams.len() as u32;
            if depth_lines > 0 {
                p.set_pipeline(&self.pipes.line);
                p.set_vertex_buffer(0, self.lines.buf.slice(..));
                p.draw(0..depth_lines, 0..1);
            }
            self.draw(&mut p, &blended, Pass::Blended, &mut stats);
            if handles > depth_lines {
                p.set_pipeline(&self.pipes.solid_top);
                p.set_vertex_buffer(0, self.lines.buf.slice(..));
                p.draw(depth_lines..handles, 0..1);
            }
            if !sprites.is_empty() {
                p.set_vertex_buffer(1, self.instances.buf.slice(..));
                let mut current = None;
                let mut screen = false;
                for b in &sprites {
                    if !screen && b.part == 1 {
                        screen = true;
                        p.set_bind_group(0, &self.globals, &[(VIEW_STRIDE * MAX_VIEWS as u64) as u32]);
                    }
                    let vector = b.mesh > 0;
                    let pipe = if vector { &self.pipes.vector } else if b.texture & textures::PANEL != 0 { &self.pipes.panel } else { &self.pipes.sprite };
                    if current != Some(pipe) {
                        p.set_pipeline(pipe);
                        if vector {
                            p.set_bind_group(1, &self.vectors.bind, &[]);
                        }
                        current = Some(pipe);
                    }
                    if vector {
                        let (first, n) = self.vectors.frames[b.mesh as usize - 1];
                        p.draw(first * 6..(first + n) * 6, b.range.clone());
                        stats.triangles += 2 * n as usize * b.range.len();
                    } else {
                        p.set_bind_group(1, self.textures.get(b.texture), &[]);
                        p.draw(0..4, b.range.clone());
                        stats.triangles += 2 * b.range.len();
                    }
                    stats.draws += 1;
                }
                if screen {
                    p.set_bind_group(0, &self.globals, &[(VIEW_STRIDE * i as u64) as u32]);
                }
            }
            if beams > handles {
                p.set_pipeline(&self.pipes.solid_top);
                p.set_vertex_buffer(0, self.lines.buf.slice(..));
                p.draw(handles..beams, 0..1);
            }
            if !overlay.top.is_empty() {
                p.set_pipeline(&self.pipes.line_top);
                p.set_vertex_buffer(0, self.lines.buf.slice(..));
                p.draw(beams..lines.len() as u32, 0..1);
            }
        }
        if let Some(t) = timer {
            t.finish(&mut enc);
        }
        self.gpu.queue.submit([enc.finish()]);
        if let Some(t) = &mut self.timer {
            t.submitted();
        }
        self.vectors.frames.truncate(fixed.2);
        self.stats = stats;
    }

    fn draw(&self, p: &mut wgpu::RenderPass, batches: &[Batch], pass: Pass, stats: &mut RenderStats) {
        if batches.is_empty() {
            return;
        }
        p.set_vertex_buffer(1, self.instances.buf.slice(..));
        let mut current = None;
        for b in batches {
            let Some(Some(m)) = self.meshes.get(&b.mesh) else { continue };
            if current.replace(b.shader) != Some(b.shader) {
                let c = self.custom.get(b.shader);
                p.set_pipeline(match pass {
                    Pass::Shadow => c.and_then(|c| c.shadow.as_ref()).unwrap_or(&self.pipes.shadow),
                    Pass::Opaque => c.map_or(&self.pipes.mesh, |c| &c.mesh),
                    Pass::Blended => c.map_or(&self.pipes.mesh_blend, |c| &c.blend),
                });
            }
            p.set_vertex_buffer(0, m.vertices.slice(..));
            p.set_index_buffer(m.indices.slice(..), m.format);
            p.set_bind_group(2, m.skin.as_ref().unwrap_or(&self.no_skin), &[]);
            if !matches!(pass, Pass::Shadow) {
                p.set_bind_group(1, self.textures.get(b.texture), &[]);
            }
            let indices = m.parts.get(b.part as usize).map_or(0..m.count, |p| p.1.clone());
            p.draw_indexed(indices.clone(), 0, b.range.clone());
            stats.draws += 1;
            stats.triangles += indices.len() / 3 * b.range.len();
        }
    }

    fn ensure_targets(&mut self, size: (u32, u32)) {
        if self.targets.as_ref().is_some_and(|t| t.0 == size) {
            return;
        }
        let make = |format, samples| {
            self.gpu
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("transient target"),
                    size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    // Lets tiled GPUs skip backing memory entirely.
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TRANSIENT_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let s = self.opts.samples;
        self.targets = Some((size, make(DEPTH, s), (s > 1).then(|| make(self.opts.format, s))));
    }

    /// The closest mesh or sprite along a ray, with its distance. Needs [`RenderOptions::picking`].
    pub fn pick(&self, w: &World, origin: Vec3, dir: Vec3) -> Option<(Entity, f32)> {
        let mut best: Option<(Entity, f32)> = None;
        let mut hit = |e, t: f32| {
            if t > 0.0 && best.is_none_or(|b| t < b.1) {
                best = Some((e, t))
            }
        };
        let joints = Joints::new(w);
        for (e, m, made, g) in w.query::<(Entity, &MeshRenderer, Option<&ModelMesh>, &GlobalTransform)>() {
            let Some(Some(gm @ GpuMesh { data: Some(d), center, .. })) = self.meshes.get(&mesh_id(m, made)) else { continue };
            let a = g.affine();
            if a.matrix3.determinant().abs() < 1e-12 {
                continue;
            }
            // Unnormalised local direction, so distances stay in world units.
            let inv = a.inverse();
            let (o, v) = (inv.transform_point3(origin), inv.transform_vector3(dir));
            let closest = o + v * ((*center - o).dot(v) / v.length_squared()).max(0.0);
            let pose = joints.pose(e, gm, &a);
            if closest.distance(*center) <= pose.as_ref().map_or(gm.radius, |p| reach(p, gm))
                && let Some(t) = pose.map_or_else(
                    || d.raycast(o, v),
                    |p| {
                        let moved: Vec<Vec3> = d.posed(&p).collect();
                        d.hit(o, v, |i| moved[i as usize])
                    },
                )
            {
                hit(e, t)
            }
        }
        let mut quad = |e, a: Affine3A| {
            if a.matrix3.determinant().abs() < 1e-12 {
                return;
            }
            let inv = a.inverse();
            let (o, v) = (inv.transform_point3(origin), inv.transform_vector3(dir));
            let t = -o.z / v.z;
            let p = (o + v * t).truncate().abs();
            if t.is_finite() && p.max_element() <= 0.5 {
                hit(e, t)
            }
        };
        for (e, p) in w.query::<(Entity, &UiPlace)>() {
            let shows = w.has::<UiPanel>(e) || w.has::<UiBar>(e) || w.has::<UiToggle>(e) || w.has::<UiSlider>(e) || w.has::<Sprite>(e) || w.has::<Text>(e);
            if shows && p.canvas != e {
                // What is on top counts as a little closer.
                quad(e, p.affine(w) * Affine3A::from_scale_rotation_translation(p.size.extend(1.0), Quat::IDENTITY, Vec3::Z * p.order as f32 * 1e-2));
            }
        }
        for (e, s, g) in w.query::<(Entity, &Sprite, &GlobalTransform)>().without::<UiPlace>() {
            quad(e, g.affine() * Affine3A::from_scale(s.size.extend(1.0)));
        }
        #[cfg(feature = "text")]
        for (e, t, g) in w.query::<(Entity, &Text, &GlobalTransform)>().without::<UiPlace>() {
            if let Some(l) = self.fonts.get(w, t) {
                quad(e, g.affine() * text::text_quad(t, l.size));
            }
        }
        best
    }

    /// Bounding box (local centre, size) of the mesh that an entity shows, in its present pose. Needs
    /// [`RenderOptions::picking`].
    pub fn mesh_box(&self, w: &World, e: Entity) -> Option<(Vec3, Vec3)> {
        let m = self.meshes.get(&shown_mesh(w, e)?.0.0)?.as_ref()?;
        let d = m.data.as_ref()?;
        let pose = w.get::<GlobalTransform>(e).filter(|_| !m.bones.is_empty()).and_then(|g| Joints::new(w).pose(e, m, &g.affine()));
        let around = |(lo, hi): (Vec3, Vec3), p: Vec3| (lo.min(p), hi.max(p));
        let none = (Vec3::MAX, Vec3::MIN);
        let (lo, hi) = match &pose {
            Some(p) => d.posed(p).fold(none, around),
            None => d.vertices.iter().map(|v| v.pos.into()).fold(none, around),
        };
        Some(((lo + hi) * 0.5, hi - lo))
    }

    /// The size of a loaded vector image.
    pub fn vector_size(&self, a: Asset) -> Option<Vec2> {
        Some(self.vectors.images.get(&a.0.0)?.as_ref()?.image.size)
    }

    /// Bounding sphere (local centre, radius) of a loaded mesh.
    pub fn mesh_bounds(&self, a: Asset) -> Option<(Vec3, f32)> {
        self.meshes.get(&a.0.0)?.as_ref().map(|m| (m.center, m.radius))
    }
}

/// All texts there are to lay out.
#[cfg(feature = "text")]
fn texts(w: &World) -> Vec<Text> {
    let mut all: Vec<Text> = w.query::<&Text>().without::<UiPlace>().iter().copied().collect();
    all.extend(w.query::<(Entity, &UiPlace)>().with::<Text>().iter().filter_map(|(e, p)| ui::shown_text(w, e, p)));
    all
}

/// Where the joints are, by model and bone.
struct Joints(HashMap<(Entity, Str), Affine3A>);
impl Joints {
    fn new(w: &World) -> Self {
        Joints(w.query::<(&Joint, &GlobalTransform)>().iter().map(|(j, g)| ((j.model, j.bone), g.affine())).collect())
    }
    /// Where the model itself, which stays, and its bones move things, in its own space. A bone without a joint moves
    /// with the one it is in. `None` if none has a joint.
    fn pose(&self, e: Entity, m: &GpuMesh, world: &Affine3A) -> Option<Vec<Affine3A>> {
        if self.0.is_empty() || !m.bones.iter().any(|b| self.0.contains_key(&(e, b.0))) {
            return None;
        }
        let inverse = world.inverse();
        let mut out = vec![Affine3A::IDENTITY];
        for (name, parent, rest) in &m.bones {
            let moved = self.0.get(&(e, *name)).map(|j| inverse * *j * Affine3A::from_translation(-*rest));
            out.push(moved.filter(|a| a.is_finite()).unwrap_or(out[*parent as usize]));
        }
        Some(out)
    }
}

/// The radius around the centre of the mesh that is enough for a pose.
fn reach(pose: &[Affine3A], m: &GpuMesh) -> f32 {
    let one = |a: &Affine3A| {
        let scale = a.x_axis.length().max(a.y_axis.length()).max(a.z_axis.length());
        a.transform_point3(m.center).distance(m.center) + m.radius * scale
    };
    pose.iter().map(one).fold(m.radius, f32::max)
}

/// See [`shown_mesh`].
fn mesh_id(m: &MeshRenderer, made: Option<&ModelMesh>) -> u32 {
    made.map_or(m.mesh, |m| m.mesh).0.0
}

fn depth_attachment(view: &wgpu::TextureView, clear: f32, store: wgpu::StoreOp) -> wgpu::RenderPassDepthStencilAttachment<'_> {
    wgpu::RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store }),
        stencil_ops: None,
    }
}

/// Half the width of the area around the camera that receives sun shadows.
const SHADOW_RADIUS: f32 = 30.0;

fn shadow_matrix(cam: &CameraView, sun: Vec3) -> (Mat4, Vec3) {
    let eye: Vec3 = cam.world.translation.into();
    let fwd: Vec3 = (-cam.world.z_axis).into();
    let center = eye + fwd * SHADOW_RADIUS * 0.7;
    let up = if sun.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let right = up.cross(sun).normalize();
    let up = sun.cross(right);
    // Move in whole texels, or shadow edges crawl when the camera moves.
    let texel = SHADOW_RADIUS * 2.0 / SHADOW_SIZE as f32;
    let snap = |a: Vec3| (center.dot(a) / texel).floor() * texel;
    let c = right * snap(right) + up * snap(up) + sun * snap(sun);
    let r = SHADOW_RADIUS;
    let from = c + sun * r * 3.0;
    let view = Mat4::from(Affine3A::from_cols(right.into(), up.into(), sun.into(), from.into()).inverse());
    (orthographic(r, r, 0.0, r * 6.0) * view, c)
}

/// Left, right, bottom, top and near planes, normals pointing inwards.
fn frustum(m: &Mat4) -> [Vec4; 5] {
    let (x, y, z, w) = (m.row(0), m.row(1), m.row(2), m.row(3));
    // With reverse-Z the near plane is z = w.
    [w + x, w - x, w + y, w - y, w - z].map(|p| p / p.truncate().length().max(1e-6))
}
