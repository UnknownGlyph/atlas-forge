//! Pictures of the interface itself, drawn off screen as its window draws it
//! (map, names, panels), during a zoom with the mouse wheel:
//!   ATLAS_FILM_OUT=<folder> [ATLAS_BENCH_WORLD=<project.atlas>] [ATLAS_FILM_LAYER=<id>] [ATLAS_FILM_GLOBE=1] [ATLAS_FILM_AT=x,y] [ATLAS_FILM_STATIONS=lon,lat,scale;…] [ATLAS_FILM_FINE=1 without a project]
//!     cargo test --release -p map_app --bin atlas -- --ignored interface_film --nocapture
//! A manual look at how things come and go; needs a graphics device.

use crate::app::{App, Layout};
use eframe::egui_wgpu::{self, wgpu};
use eframe::{egui, App as _};
use map_render::gpu::MapGpu;
use std::path::PathBuf;
use std::sync::Arc;

const SIZE: [u32; 2] = [1500, 900];

/// A window's surface off screen.
struct Screen {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: egui_wgpu::Renderer,
    view: wgpu::TextureView,
    resolved: wgpu::Texture,
    pixels: wgpu::Buffer,
    stride: u32,
}

impl Screen {
    fn new() -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })).expect("a graphics adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a graphics device");
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let size = wgpu::Extent3d { width: SIZE[0], height: SIZE[1], depth_or_array_layers: 1 };
        let texture = |samples: u32, usage: wgpu::TextureUsages| device.create_texture(&wgpu::TextureDescriptor {
            label: Some("interface film"), size, mip_level_count: 1, sample_count: samples, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[],
        });
        let colour = texture(crate::MSAA, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let resolved = texture(1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let stride = (SIZE[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let pixels = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(stride) * u64::from(SIZE[1]), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions { msaa_samples: crate::MSAA, ..Default::default() });
        renderer.callback_resources.insert(MapGpu::new(&device, format, crate::MSAA));
        let view = colour.create_view(&Default::default());
        Screen { device, queue, renderer, view, resolved, pixels, stride }
    }

    /// Draw one frame of the interface; a picture when asked for.
    fn frame(&mut self, ctx: &egui::Context, output: egui::FullOutput, picture: bool) -> Option<image::RgbaImage> {
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                self.renderer.update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: SIZE, pixels_per_point: output.pixels_per_point };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let callbacks = self.renderer.update_buffers(&self.device, &self.queue, &mut encoder, &jobs, &screen);
        let resolved_view = self.resolved.create_view(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    depth_slice: None,
                    resolve_target: Some(&resolved_view),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.10, g: 0.10, b: 0.11, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            }).forget_lifetime();
            self.renderer.render(&mut pass, &jobs, &screen);
        }
        if picture {
            encoder.copy_texture_to_buffer(
                self.resolved.as_image_copy(),
                wgpu::TexelCopyBufferInfo { buffer: &self.pixels, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.stride), rows_per_image: None } },
                wgpu::Extent3d { width: SIZE[0], height: SIZE[1], depth_or_array_layers: 1 },
            );
        }
        self.queue.submit(callbacks.into_iter().chain([encoder.finish()]));
        for id in &output.textures_delta.free {
            self.renderer.free_texture(id);
        }
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("frame complete");
        if !picture {
            return None;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let slice = self.pixels.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |r| drop(tx.send(r)));
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("read back");
        rx.recv().expect("mapped").expect("the pixels");
        let mapped = slice.get_mapped_range().expect("the mapped pixels");
        let rows: Vec<u8> = mapped.chunks_exact(self.stride as usize).flat_map(|row| row[..SIZE[0] as usize * 4].iter().copied()).collect();
        drop(mapped);
        self.pixels.unmap();
        image::RgbaImage::from_raw(SIZE[0], SIZE[1], rows)
    }
}

#[test]
#[ignore = "manual: needs a graphics device, writes pictures of the interface zooming"]
fn interface_film() {
    let out = PathBuf::from(std::env::var_os("ATLAS_FILM_OUT").expect("set ATLAS_FILM_OUT to a folder"));
    std::fs::create_dir_all(&out).expect("the folder");
    let dir = tempfile::tempdir().expect("a folder");
    let prefs_file = dir.path().join("prefs.json");
    let prefs = map_io::prefs::Prefs { cache_directory: Some(dir.path().into()), autosave_on: false, welcome: false, ..Default::default() };
    map_io::prefs::save(&prefs_file, &prefs).expect("preferences");
    // (only this process; nothing else reads the preferences while it runs)
    unsafe { std::env::set_var("ATLAS_PREFS", &prefs_file) };
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut frame = eframe::Frame::_new_kittest();
    let world = std::env::var_os("ATLAS_BENCH_WORLD").map(PathBuf::from);
    let mut app = App::new(&cc, map_io::png::find_system_font().map(Arc::new), world.clone());
    if world.is_none() {
        let spec = if std::env::var_os("ATLAS_FILM_FINE").is_some() { map_core::testworld::TestWorldSpec::detailed() } else { Default::default() };
        app.doc = map_core::testworld::history_world(&spec).0;
    }
    if let Some(layer) = std::env::var("ATLAS_FILM_LAYER").ok().and_then(|l| l.parse().ok()) {
        app.doc.set_active_layer(map_core::doc::LayerId(layer)).expect("a layer of the world");
    }
    app.layout = if std::env::var_os("ATLAS_FILM_GLOBE").is_some() { Layout::Globe } else { Layout::Flat };
    let mut screen = Screen::new();
    let mut tick = 0u32;
    let mut spent: Vec<f64> = Vec::new();
    let wheel = |lines: f32| egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, lines), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: egui::Modifiers::NONE };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SIZE[0] as f32, SIZE[1] as f32));
    let mut step = |app: &mut App, events: Vec<egui::Event>, picture: Option<&str>| {
        let input = egui::RawInput { screen_rect: Some(rect), time: Some(f64::from(tick) / 60.0), max_texture_side: Some(8192), events, ..Default::default() };
        tick += 1;
        let clock = std::time::Instant::now();
        let output = ctx.run_ui(input, |ui| app.ui(ui, &mut frame));
        spent.push(clock.elapsed().as_secs_f64() * 1000.0);
        if let (Some(name), Some(image)) = (picture, screen.frame(&ctx, output, picture.is_some())) {
            image.save(out.join(format!("{name}.png"))).expect("the picture");
        }
    };
    for _ in 0..90 {
        step(&mut app, vec![], None);
    }
    // (the globe's rectangle is the whole canvas)
    // places to look at instead of a zoom: longitude, latitude and the zoom
    // against the whole map, each left to settle
    if let Ok(stations) = std::env::var("ATLAS_FILM_STATIONS") {
        // (the project's opening view may show a part of the map)
        let mut whole = app.cam2d;
        whole.fit_bounds(f64::from(app.last_flat_rect.width()), f64::from(app.last_flat_rect.height()), whole.proj.bounds());
        for (i, station) in stations.split(';').enumerate() {
            let v: Vec<f64> = station.split(',').map(|x| x.trim().parse().expect("lon,lat,scale")).collect();
            app.cam2d.zoom = whole.zoom * v[2];
            app.cam2d.centre_on(map_core::LonLat::new(v[0], v[1]));
            app.nav_touched = true;
            for k in 0..45 {
                let name = format!("station-{i:02}");
                step(&mut app, vec![], (k == 44).then_some(name.as_str()));
            }
        }
        app.on_exit();
        crate::shutdown::finish();
        return;
    }
    let centre = if app.last_flat_rect.is_positive() { app.last_flat_rect.center() } else { egui::pos2(570.0, 450.0) };
    let cursor = std::env::var("ATLAS_FILM_AT").ok().and_then(|at| {
        let (x, y) = at.split_once(',')?;
        Some(egui::pos2(x.parse().ok()?, y.parse().ok()?))
    }).unwrap_or(centre + egui::vec2(-40.0, 10.0));
    step(&mut app, vec![egui::Event::PointerMoved(cursor)], Some("in-00"));
    // in, then out again: eight notches over a second or so, a few pictures of each
    for (dir, lines) in [("in", 1.0f32), ("out", -1.0)] {
        for i in 1..=80u32 {
            let notches = if i <= 40 && i % 5 == 1 { vec![wheel(lines)] } else { vec![] };
            let name = format!("{dir}-{i:02}");
            let picture = matches!(i, 2 | 4 | 7 | 11 | 16 | 24 | 36 | 50 | 80).then_some(name.as_str());
            step(&mut app, notches, picture);
        }
    }
    let busy = spent.split_off(91);
    let mut sorted = busy.clone();
    sorted.sort_by(f64::total_cmp);
    println!("interface CPU while zooming ({} frames): median {:.2} ms, 95 % {:.2} ms, most {:.2} ms", sorted.len(), sorted[sorted.len() / 2], sorted[sorted.len() * 95 / 100], sorted[sorted.len() - 1]);
    println!("{} pictures in {}", 2 * 9 + 1, out.display());
    app.on_exit();
    crate::shutdown::finish();
}
