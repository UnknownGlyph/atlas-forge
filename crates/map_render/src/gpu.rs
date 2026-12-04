//! wgpu resources and draw calls. UI-framework agnostic: the app wraps
//! [`MapGpu::prepare`] / [`MapGpu::paint`] in its own paint callback.

mod glass;
pub use glass::GlassPatch;

use crate::camera::{Camera2D, GlobeCamera};
use crate::tess::{self, Chunk, ChunkId, FillVertex, GeometryChunks, LineInstance};
use crate::underlay::{Slot, UnderlayGpu, UnderlayUniform};
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use std::sync::Arc;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct ViewUniform {
    pub view_proj: [[f32; 4]; 4],
    pub cam_pos: [f32; 4],
    pub center: [f32; 4],
    pub viewport: [f32; 4],
    pub light: [f32; 4],
    pub line_color: [[f32; 4]; LINE_CLASSES],
    pub line_width: [[f32; 4]; LINE_CLASSES],
    /// Globe close up: the local frame's origin, east and north.
    pub axes: [[f32; 4]; 3],
}

/// Room for this many classes of lines (`tess::class`).
pub const LINE_CLASSES: usize = 15;

#[derive(Clone, Copy, Debug)]
pub struct LineStyle {
    pub color: [f32; 4],
    pub width: f32,
}

impl ViewUniform {
    pub fn for_2d(cam: &Camera2D, w: f32, h: f32, styles: &[LineStyle]) -> Self {
        let mut u = Self::base(styles);
        u.center = [cam.center[0] as f32, cam.center[1] as f32, cam.zoom as f32, cam.lon0 as f32];
        u.viewport = [w, h, 0.0, cam.proj.gpu_id() as f32];
        u
    }

    pub fn for_globe(cam: &GlobeCamera, lon0: f64, w: f32, h: f32, styles: &[LineStyle]) -> Self {
        let mut u = Self::base(styles);
        u.view_proj = cam.view_proj(w as f64, h as f64).as_mat4().to_cols_array_2d();
        let e = cam.eye();
        u.cam_pos = [e.x as f32, e.y as f32, e.z as f32, 0.0];
        u.center = [0.0, 0.0, 1.0, lon0 as f32];
        u.viewport = [w, h, 1.0, 0.0];
        // light from the upper-left of the viewer
        let l = map_core::projection::sphere_pos(cam.center_lon - 35.0, cam.center_lat + 30.0);
        // (w: the outline's radius, past which the coast bands are cut)
        u.light = [l[0] as f32, l[1] as f32, l[2] as f32, cam.disc_px(w as f64, h as f64) as f32];
        u
    }

    /// The flat map close up: geometry relative to `origin` (projected units).
    pub fn for_2d_local(cam: &Camera2D, origin: [f64; 2], w: f32, h: f32, styles: &[LineStyle]) -> Self {
        let mut u = Self::for_2d(cam, w, h, styles);
        u.center[0] = (cam.center[0] - origin[0]) as f32;
        u.center[1] = (cam.center[1] - origin[1]) as f32;
        u.viewport[2] = 2.0;
        u
    }

    /// The globe close up: gnomonic geometry around `frame`'s origin, drawn
    /// relative to the eye.
    pub fn for_globe_local(cam: &GlobeCamera, frame: &crate::local::Frame, lon0: f64, w: f32, h: f32, styles: &[LineStyle]) -> Self {
        let mut u = Self::for_globe(cam, lon0, w, h, styles);
        if let crate::local::Frame::Globe { o, e, n } = frame {
            u.view_proj = cam.view_proj_from_eye(w as f64, h as f64).as_mat4().to_cols_array_2d();
            let rel = glam::DVec3::from_array(*o) - cam.eye();
            u.cam_pos = [rel.x as f32, rel.y as f32, rel.z as f32, 0.0];
            let v = |a: &[f64; 3]| [a[0] as f32, a[1] as f32, a[2] as f32, 0.0];
            u.axes = [v(o), v(e), v(n)];
            u.viewport[2] = 3.0;
        }
        u
    }

    fn base(styles: &[LineStyle]) -> Self {
        let mut u = Self::zeroed();
        u.view_proj = glam::Mat4::IDENTITY.to_cols_array_2d();
        for (i, s) in styles.iter().enumerate().take(LINE_CLASSES) {
            u.line_color[i] = s.color;
            u.line_width[i] = [s.width, 0.0, 0.0, 0.0];
        }
        u
    }
}

/// Data for one frame of one view. Buffers are only uploaded when their
/// generation differs from what the GPU already has.
#[derive(Clone)]
pub struct FrameData {
    pub view_id: u32,
    pub uniform: ViewUniform,
    /// Geometry shared by views. The same snapshot needs only one GPU sync.
    pub geometry: Arc<GeometryChunks>,
    pub colors: (u64, Arc<Vec<[f32; 4]>>),
    pub overlay: (u64, Arc<Vec<LineInstance>>),
    /// The hovered boundary, updated independently from stable overlays.
    pub hover_overlay: (u64, Arc<Vec<LineInstance>>),
    /// Bands along the coasts, drawn over the sea and under the land.
    pub glow: (u64, Arc<Vec<LineInstance>>),
    pub graticule: bool,
    pub draw_overlay: bool,
    /// Reference images, bottom first.
    pub underlays: Vec<crate::underlay::UnderlayFrame>,
    pub geometry_gen: u64,
    pub globe_detail: GlobeDetail,
    /// A close view's own geometry, drawn instead of the shared one (the
    /// uniform is then one of the `_local` ones and the overlays are in
    /// the same local coordinates).
    pub local: Option<LocalFrameData>,
}

/// The geometry of a close view ([`crate::local`]) and its generation.
#[derive(Clone)]
pub struct LocalFrameData {
    pub gen: u64,
    pub geometry: Arc<crate::local::LocalGeometry>,
}

struct LocalBufs {
    ocean: DynBuf,
    fill: DynBuf,
    lines: DynBuf,
}

/// A moving globe can sample cached surface layers. The full geometry still
/// supplies the stationary view, editing and high magnification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlobeDetail {
    #[default]
    Full,
    Prewarm,
    Moving,
}

const ATLAS_WIDTH: u32 = 2048;
const ATLAS_HEIGHT: u32 = ATLAS_WIDTH / 2;
const ATLAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Limit the raster path to zooms where its angular resolution is useful.
pub fn globe_raster_zoom(pixels_per_rad: f64) -> bool {
    pixels_per_rad <= f64::from(ATLAS_WIDTH) / std::f64::consts::TAU * 3.0
}

struct DynBuf {
    buf: wgpu::Buffer,
    cap: u64,
    len: u32,
    gen: u64,
    serial: u64,
}

impl DynBuf {
    fn new(device: &wgpu::Device, usage: wgpu::BufferUsages, label: &str) -> Self {
        let buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: 256, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Self { buf, cap: 256, len: 0, gen: u64::MAX, serial: 0 }
    }

    fn upload<T: Pod>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, gen: u64, data: &[T], usage: wgpu::BufferUsages) {
        if gen == self.gen {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(data);
        let need = (bytes.len() as u64).max(16).next_multiple_of(4);
        if need > self.cap {
            let cap = need.next_power_of_two();
            self.buf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: cap, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.cap = cap;
            self.serial += 1;
        }
        if !bytes.is_empty() {
            queue.write_buffer(&self.buf, 0, bytes);
        }
        self.len = data.len() as u32;
        self.gen = gen;
    }
}

/// Upload changed chunks, create buffers for new ones, free removed ones.
fn sync_chunks<T: Pod>(bufs: &mut HashMap<ChunkId, DynBuf>, chunks: &[Chunk<T>], device: &wgpu::Device, queue: &wgpu::Queue, label: &str) {
    let v = wgpu::BufferUsages::VERTEX;
    if bufs.len() != chunks.len() || chunks.iter().any(|c| !bufs.contains_key(&c.id)) {
        let live: std::collections::HashSet<ChunkId> = chunks.iter().map(|c| c.id).collect();
        bufs.retain(|id, _| live.contains(id));
    }
    for c in chunks {
        bufs.entry(c.id).or_insert_with(|| DynBuf::new(device, v, label)).upload(device, queue, c.gen, &c.data, v);
    }
}

struct MapCamera {
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    color_serial: u64,
}

impl MapCamera {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, colors: &DynBuf, label: &str) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: std::mem::size_of::<ViewUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = Self::bind_buffers(device, layout, &uniform, &colors.buf);
        Self { uniform, bind, color_serial: colors.serial }
    }

    fn bind_buffers(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, uniform: &wgpu::Buffer, colors: &wgpu::Buffer) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("map camera and face colors"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: colors.as_entire_binding() },
            ],
        })
    }

    fn update(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, layout: &wgpu::BindGroupLayout, colors: &DynBuf, view: &ViewUniform) {
        if self.color_serial != colors.serial {
            self.bind = Self::bind_buffers(device, layout, &self.uniform, &colors.buf);
            self.color_serial = colors.serial;
        }
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(view));
    }
}

struct ViewRes {
    camera: MapCamera,
    graticule: bool,
    draw_overlay: bool,
    moving: bool,
    /// The close view's buffers, and whether it is drawn now.
    local: Option<LocalBufs>,
    local_active: bool,
}

#[derive(PartialEq)]
struct AtlasKey {
    geometry: u64,
    colors: u64,
    glow: u64,
    line_color: [[f32; 4]; LINE_CLASSES],
    line_width: [[f32; 4]; LINE_CLASSES],
}

struct AtlasLayer {
    view: wgpu::TextureView,
    slot: Slot,
}

impl AtlasLayer {
    fn target(device: &wgpu::Device, underlay: &UnderlayGpu, sampler: &wgpu::Sampler) -> Self {
        let view = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("globe motion layer"),
            size: wgpu::Extent3d { width: ATLAS_WIDTH, height: ATLAS_HEIGHT, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ATLAS_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        }).create_view(&Default::default());
        let slot = underlay.texture_slot(device, &view, sampler);
        Self { view, slot }
    }
}

struct MotionAtlas {
    fills: AtlasLayer,
    lines: AtlasLayer,
    glow: Option<AtlasLayer>,
    sampler: wgpu::Sampler,
    fill_pipe: wgpu::RenderPipeline,
    line_pipe: wgpu::RenderPipeline,
    camera: MapCamera,
    key: Option<AtlasKey>,
}

pub struct MapGpu {
    fill_pipe: wgpu::RenderPipeline,
    line_pipe: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    ocean: wgpu::Buffer,
    ocean_count: u32,
    grat: wgpu::Buffer,
    grat_count: u32,
    fill: HashMap<ChunkId, DynBuf>,
    lines: HashMap<ChunkId, DynBuf>,
    geometry: Option<Arc<GeometryChunks>>,
    overlay: DynBuf,
    hover_overlay: DynBuf,
    glow: DynBuf,
    colors: DynBuf,
    views: HashMap<u32, ViewRes>,
    underlay: crate::underlay::UnderlayGpu,
    motion_atlas: Option<MotionAtlas>,
    glass: Option<glass::Glass>,
    target_format: wgpu::TextureFormat,
    samples: u32,
}

#[derive(Clone, Copy)]
enum MapMesh {
    Fill,
    Lines,
}

fn map_program(device: &wgpu::Device, bgl: &wgpu::BindGroupLayout) -> (wgpu::ShaderModule, wgpu::PipelineLayout) {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("map.wgsl"),
        source: wgpu::ShaderSource::Wgsl(include_str!("map.wgsl").into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("map layout"), bind_group_layouts: &[Some(bgl)], immediate_size: 0,
    });
    (shader, layout)
}

fn map_pipeline(
    device: &wgpu::Device, shader: &wgpu::ShaderModule, layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat, msaa: u32, mesh: MapMesh,
) -> wgpu::RenderPipeline {
    let target = [Some(wgpu::ColorTargetState {
        format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        write_mask: wgpu::ColorWrites::ALL,
    })];
    const FILL: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![0 => Float32x2, 1 => Uint32];
    const LINES: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Uint32];
    let (label, vertex, fragment, attrs, stride, mode) = match mesh {
        MapMesh::Fill => ("map fill", "vs_fill", "fs_fill", FILL, std::mem::size_of::<FillVertex>(), wgpu::VertexStepMode::Vertex),
        MapMesh::Lines => ("map lines", "vs_line", "fs_line", LINES, std::mem::size_of::<LineInstance>(), wgpu::VertexStepMode::Instance),
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader, entry_point: Some(vertex), compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout { array_stride: stride as u64, step_mode: mode, attributes: attrs })],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState { count: msaa.max(1), mask: !0, alpha_to_coverage_enabled: false },
        fragment: Some(wgpu::FragmentState { module: shader, entry_point: Some(fragment), compilation_options: Default::default(), targets: &target }),
        multiview_mask: None,
        cache: None,
    })
}

fn map_pipelines(device: &wgpu::Device, bgl: &wgpu::BindGroupLayout, format: wgpu::TextureFormat, msaa: u32) -> (wgpu::RenderPipeline, wgpu::RenderPipeline) {
    let (shader, layout) = map_program(device, bgl);
    (
        map_pipeline(device, &shader, &layout, format, msaa, MapMesh::Fill),
        map_pipeline(device, &shader, &layout, format, msaa, MapMesh::Lines),
    )
}

impl MapGpu {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, msaa: u32) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("map bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let (fill_pipe, line_pipe) = map_pipelines(device, &bgl, format, msaa);
        let ocean_data = tess::ocean_mesh(5.0);
        let ocean = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("ocean"), contents: bytemuck::cast_slice(&ocean_data), usage: wgpu::BufferUsages::VERTEX });
        let grat_data = tess::graticule(15.0);
        let grat = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("graticule"), contents: bytemuck::cast_slice(&grat_data), usage: wgpu::BufferUsages::VERTEX });
        let v = wgpu::BufferUsages::VERTEX;
        Self {
            fill_pipe,
            line_pipe,
            bgl,
            ocean,
            ocean_count: ocean_data.len() as u32,
            grat,
            grat_count: grat_data.len() as u32,
            fill: HashMap::new(),
            lines: HashMap::new(),
            geometry: None,
            overlay: DynBuf::new(device, v, "overlay"),
            hover_overlay: DynBuf::new(device, v, "hover overlay"),
            glow: DynBuf::new(device, v, "coast glow"),
            colors: DynBuf::new(device, wgpu::BufferUsages::STORAGE, "colors"),
            views: HashMap::new(),
            underlay: crate::underlay::UnderlayGpu::new(device, format, msaa),
            motion_atlas: None,
            glass: None,
            target_format: format,
            samples: msaa,
        }
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, f: &FrameData) {
        let v = wgpu::BufferUsages::VERTEX;
        if self.geometry.as_ref().is_none_or(|uploaded| !Arc::ptr_eq(uploaded, &f.geometry)) {
            sync_chunks(&mut self.fill, &f.geometry.fill, device, queue, "fill chunk");
            sync_chunks(&mut self.lines, &f.geometry.lines, device, queue, "line chunk");
            self.geometry = Some(Arc::clone(&f.geometry));
        }
        self.overlay.upload(device, queue, f.overlay.0, &f.overlay.1, v);
        self.hover_overlay.upload(device, queue, f.hover_overlay.0, &f.hover_overlay.1, v);
        self.glow.upload(device, queue, f.glow.0, &f.glow.1, v);
        self.colors.upload(device, queue, f.colors.0, &f.colors.1, wgpu::BufferUsages::STORAGE);
        self.underlay.prepare(device, queue, f.view_id, &f.underlays);
        let moving = self.prepare_motion(device, queue, encoder, f);
        let vr = self.views.entry(f.view_id).or_insert_with(|| ViewRes {
            camera: MapCamera::new(device, &self.bgl, &self.colors, "view uniform"),
            graticule: f.graticule, draw_overlay: f.draw_overlay, moving, local: None, local_active: false,
        });
        vr.local_active = f.local.is_some();
        if let Some(l) = &f.local {
            let bufs = vr.local.get_or_insert_with(|| LocalBufs {
                ocean: DynBuf::new(device, v, "close view sea"),
                fill: DynBuf::new(device, v, "close view fill"),
                lines: DynBuf::new(device, v, "close view lines"),
            });
            bufs.ocean.upload(device, queue, l.gen, &l.geometry.ocean, v);
            bufs.fill.upload(device, queue, l.gen, &l.geometry.fill, v);
            bufs.lines.upload(device, queue, l.gen, &l.geometry.lines, v);
        }
        vr.graticule = f.graticule;
        vr.draw_overlay = f.draw_overlay;
        vr.moving = moving;
        vr.camera.update(device, queue, &self.bgl, &self.colors, &f.uniform);
    }

    fn prepare_motion(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, f: &FrameData) -> bool {
        if f.globe_detail == GlobeDetail::Full {
            return false;
        }
        let key = AtlasKey {
            geometry: f.geometry_gen, colors: f.colors.0, glow: f.glow.0,
            line_color: f.uniform.line_color, line_width: f.uniform.line_width,
        };
        if f.globe_detail == GlobeDetail::Prewarm {
            let atlas = self.motion_atlas.get_or_insert_with(|| {
                let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("globe motion sampler"),
                    address_mode_u: wgpu::AddressMode::Repeat,
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    ..Default::default()
                });
                let (fill_pipe, line_pipe) = map_pipelines(device, &self.bgl, ATLAS_FORMAT, 1);
                MotionAtlas {
                    fills: AtlasLayer::target(device, &self.underlay, &sampler),
                    lines: AtlasLayer::target(device, &self.underlay, &sampler),
                    glow: None, sampler, fill_pipe, line_pipe,
                    camera: MapCamera::new(device, &self.bgl, &self.colors, "motion atlas uniform"),
                    key: None,
                }
            });
            if atlas.key.as_ref() != Some(&key) {
                if self.glow.len > 0 && atlas.glow.is_none() {
                    atlas.glow = Some(AtlasLayer::target(device, &self.underlay, &atlas.sampler));
                } else if self.glow.len == 0 {
                    atlas.glow = None;
                }
                let mut view = f.uniform;
                view.viewport = [ATLAS_WIDTH as f32, ATLAS_HEIGHT as f32, 0.0, 0.0];
                view.center = [0.0, 0.0, ATLAS_WIDTH as f32 / std::f32::consts::TAU, 0.0];
                for width in &mut view.line_width {
                    width[0] *= 0.65;
                }
                atlas.camera.update(device, queue, &self.bgl, &self.colors, &view);
                let bind = &atlas.camera.bind;
                bake_layer(encoder, &atlas.fills, &atlas.fill_pipe, bind, self.fill.values(), |pass, b| pass.draw(0..b.len, 0..1));
                bake_layer(encoder, &atlas.lines, &atlas.line_pipe, bind, self.lines.values(), |pass, b| pass.draw(0..6, 0..b.len));
                if let Some(glow) = &atlas.glow {
                    bake_layer(encoder, glow, &atlas.line_pipe, bind, std::iter::once(&self.glow), |pass, b| pass.draw(0..6, 0..b.len));
                }
                atlas.key = Some(key);
            }
            return false;
        }
        let Some(atlas) = self.motion_atlas.as_ref().filter(|a| a.key.as_ref() == Some(&key)) else { return false };
        let lit = UnderlayUniform::for_globe_raster(&f.uniform, true);
        let unlit = UnderlayUniform::for_globe_raster(&f.uniform, false);
        UnderlayGpu::set_uniform(&atlas.fills.slot, queue, &lit);
        UnderlayGpu::set_uniform(&atlas.lines.slot, queue, &unlit);
        if let Some(glow) = &atlas.glow { UnderlayGpu::set_uniform(&glow.slot, queue, &unlit); }
        true
    }

    pub fn paint(&self, pass: &mut wgpu::RenderPass<'_>, view_id: u32) {
        let Some(vr) = self.views.get(&view_id) else { return };
        if let Some(local) = vr.local.as_ref().filter(|_| vr.local_active) {
            self.paint_local(pass, view_id, vr, local);
            return;
        }
        let atlas = self.motion_atlas.as_ref().filter(|_| vr.moving);
        let camera = &vr.camera.bind;
        pass.set_bind_group(0, camera, &[]);
        pass.set_pipeline(&self.fill_pipe);
        pass.set_vertex_buffer(0, self.ocean.slice(..));
        pass.draw(0..self.ocean_count, 0..1);
        self.underlay.paint(pass, view_id, false);
        pass.set_bind_group(0, camera, &[]);
        // the coast bands: over the sea, the land is drawn over their inner half
        if let Some(glow) = atlas.and_then(|a| a.glow.as_ref()) {
            self.underlay.paint_slot(pass, &glow.slot);
        } else if self.glow.len > 0 {
            pass.set_pipeline(&self.line_pipe);
            pass.set_vertex_buffer(0, self.glow.buf.slice(..));
            pass.draw(0..6, 0..self.glow.len);
        }
        if let Some(atlas) = atlas {
            self.underlay.paint_slot(pass, &atlas.fills.slot);
        } else {
            pass.set_pipeline(&self.fill_pipe);
            for b in self.fill.values().filter(|b| b.len > 0) {
                pass.set_vertex_buffer(0, b.buf.slice(..));
                pass.draw(0..b.len, 0..1);
            }
        }
        self.underlay.paint(pass, view_id, true);
        pass.set_bind_group(0, camera, &[]);
        pass.set_pipeline(&self.line_pipe);
        if vr.graticule {
            pass.set_vertex_buffer(0, self.grat.slice(..));
            pass.draw(0..6, 0..self.grat_count);
        }
        if let Some(atlas) = atlas {
            self.underlay.paint_slot(pass, &atlas.lines.slot);
        } else {
            for b in self.lines.values().filter(|b| b.len > 0) {
                pass.set_vertex_buffer(0, b.buf.slice(..));
                pass.draw(0..6, 0..b.len);
            }
        }
        if vr.draw_overlay && (self.overlay.len > 0 || self.hover_overlay.len > 0) {
            pass.set_bind_group(0, camera, &[]);
            pass.set_pipeline(&self.line_pipe);
            for buffer in [&self.overlay, &self.hover_overlay].into_iter().filter(|buffer| buffer.len > 0) {
                pass.set_vertex_buffer(0, buffer.buf.slice(..));
                pass.draw(0..6, 0..buffer.len);
            }
        }
    }
}

impl MapGpu {
    /// A close view: its own sea, land and lines, then the overlays (in the
    /// same local coordinates). Coast bands and the graticule are left out.
    fn paint_local(&self, pass: &mut wgpu::RenderPass<'_>, view_id: u32, vr: &ViewRes, local: &LocalBufs) {
        let camera = &vr.camera.bind;
        pass.set_bind_group(0, camera, &[]);
        pass.set_pipeline(&self.fill_pipe);
        if local.ocean.len > 0 {
            pass.set_vertex_buffer(0, local.ocean.buf.slice(..));
            pass.draw(0..local.ocean.len, 0..1);
        }
        self.underlay.paint(pass, view_id, false);
        pass.set_bind_group(0, camera, &[]);
        pass.set_pipeline(&self.fill_pipe);
        if local.fill.len > 0 {
            pass.set_vertex_buffer(0, local.fill.buf.slice(..));
            pass.draw(0..local.fill.len, 0..1);
        }
        self.underlay.paint(pass, view_id, true);
        pass.set_bind_group(0, camera, &[]);
        pass.set_pipeline(&self.line_pipe);
        if local.lines.len > 0 {
            pass.set_vertex_buffer(0, local.lines.buf.slice(..));
            pass.draw(0..6, 0..local.lines.len);
        }
        if vr.draw_overlay {
            for buffer in [&self.overlay, &self.hover_overlay].into_iter().filter(|buffer| buffer.len > 0) {
                pass.set_vertex_buffer(0, buffer.buf.slice(..));
                pass.draw(0..6, 0..buffer.len);
            }
        }
    }
}

fn bake_layer<'a>(
    encoder: &mut wgpu::CommandEncoder,
    layer: &AtlasLayer,
    pipeline: &wgpu::RenderPipeline,
    bind: &wgpu::BindGroup,
    buffers: impl IntoIterator<Item = &'a DynBuf>,
    draw: impl Fn(&mut wgpu::RenderPass<'_>, &DynBuf),
) {
    let attachments = [Some(wgpu::RenderPassColorAttachment {
        view: &layer.view, depth_slice: None, resolve_target: None,
        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
    })];
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("prepare globe motion texture"), color_attachments: &attachments, ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind, &[]);
    for b in buffers.into_iter().filter(|b| b.len > 0) {
        pass.set_vertex_buffer(0, b.buf.slice(..));
        draw(&mut pass, b);
    }
}
