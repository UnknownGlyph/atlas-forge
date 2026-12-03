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
    size: [u32; 2],
}

impl Screen {
    fn new(size: [u32; 2]) -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })).expect("a graphics adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a graphics device");
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        let texture = |samples: u32, usage: wgpu::TextureUsages| device.create_texture(&wgpu::TextureDescriptor {
            label: Some("interface film"), size: extent, mip_level_count: 1, sample_count: samples, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[],
        });
        let colour = texture(crate::MSAA, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let resolved = texture(1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let stride = (size[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let pixels = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(stride) * u64::from(size[1]), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions { msaa_samples: crate::MSAA, ..Default::default() });
        renderer.callback_resources.insert(MapGpu::new(&device, format, crate::MSAA));
        let view = colour.create_view(&Default::default());
        Screen { device, queue, renderer, view, resolved, pixels, stride, size }
    }

    /// Draw one frame of the interface; a picture when asked for.
    fn frame(&mut self, ctx: &egui::Context, output: egui::FullOutput, picture: bool) -> Option<image::RgbaImage> {
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                self.renderer.update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: self.size, pixels_per_point: output.pixels_per_point };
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
                wgpu::Extent3d { width: self.size[0], height: self.size[1], depth_or_array_layers: 1 },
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
        let rows: Vec<u8> = mapped.chunks_exact(self.stride as usize).flat_map(|row| row[..self.size[0] as usize * 4].iter().copied()).collect();
        drop(mapped);
        self.pixels.unmap();
        image::RgbaImage::from_raw(self.size[0], self.size[1], rows)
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
    let mut screen = Screen::new(SIZE);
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

/// One shot of the tour: frames piped to ffmpeg as they are drawn.
struct Shot {
    child: std::process::Child,
}

impl Shot {
    fn new(file: &std::path::Path, size: [u32; 2]) -> Self {
        let ffmpeg = std::env::var_os("ATLAS_FILM_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
        let child = std::process::Command::new(ffmpeg)
            .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{}x{}", size[0], size[1]), "-r", "30", "-i", "-"])
            .args(["-c:v", "libx264", "-preset", "slow", "-crf", "14", "-pix_fmt", "yuv420p"])
            .arg(file)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .expect("ffmpeg (or ATLAS_FILM_FFMPEG)");
        Shot { child }
    }

    fn add(&mut self, picture: &image::RgbaImage) {
        use std::io::Write;
        self.child.stdin.as_mut().expect("ffmpeg's input").write_all(picture.as_raw()).expect("a frame");
    }

    fn finish(mut self) {
        drop(self.child.stdin.take());
        assert!(self.child.wait().expect("ffmpeg").success(), "ffmpeg failed");
    }
}

/// A coast round `centre` (degrees across, east and north), the same each time for a seed.
fn coast(centre: (f64, f64), size: (f64, f64), seed: f64, k: f64) -> Vec<map_core::LonLat> {
    (0..160).map(|i| {
        let a = i as f64 / 160.0 * std::f64::consts::TAU;
        let r = 1.0 + 0.16 * (2.0 * a + seed).sin() + 0.09 * (5.0 * a + seed * 1.7).cos() + 0.05 * (11.0 * a + seed * 0.3).sin() + 0.025 * (23.0 * a + seed).cos();
        map_core::LonLat::new(centre.0 + a.cos() * size.0 * r * k, centre.1 + a.sin() * size.1 * r * k)
    }).collect()
}

/// A tour of the program for a short film: a world made from nothing, then a
/// finished project zoomed, flown over, turned on the globe, through its
/// years, as a thematic map and among the stars. One video per shot:
///   ATLAS_FILM_OUT=<folder> ATLAS_TOUR_WORLD=<project.atlas> [ATLAS_FILM_FFMPEG=<ffmpeg>]
///     cargo test --release -p map_app --bin atlas -- --ignored interface_tour --nocapture
#[test]
#[ignore = "manual: needs a graphics device and ffmpeg, writes videos of the interface"]
fn interface_tour() {
    use map_core::{overlay::{self, DrawIntent}, partition::PartitionSpec, EntityKind, LonLat};
    const TOUR: [u32; 2] = [1920, 1080];
    const POINTS: f32 = 1.25;
    let out = PathBuf::from(std::env::var_os("ATLAS_FILM_OUT").expect("set ATLAS_FILM_OUT to a folder"));
    std::fs::create_dir_all(&out).expect("the folder");
    let world = PathBuf::from(std::env::var_os("ATLAS_TOUR_WORLD").expect("set ATLAS_TOUR_WORLD to a project"));
    let dir = tempfile::tempdir().expect("a folder");
    let prefs_file = dir.path().join("prefs.json");
    let prefs = map_io::prefs::Prefs { cache_directory: Some(dir.path().into()), autosave_on: false, welcome: false, ui_scale: POINTS, ..Default::default() };
    map_io::prefs::save(&prefs_file, &prefs).expect("preferences");
    // (only this process; nothing else reads the preferences while it runs)
    unsafe { std::env::set_var("ATLAS_PREFS", &prefs_file) };
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut frame = eframe::Frame::_new_kittest();
    let mut app = App::new(&cc, map_io::png::find_system_font().map(Arc::new), None);
    app.layout = Layout::Flat;
    let mut screen = Screen::new(TOUR);
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(TOUR[0] as f32 / POINTS, TOUR[1] as f32 / POINTS));
    let mut tick = 0u32;
    let mut shot: Option<Shot> = None;
    // a frame at 60 a second; every other one is filmed
    let mut step = |app: &mut App, events: Vec<egui::Event>, shot: &mut Option<Shot>| {
        let input = egui::RawInput { screen_rect: Some(rect), time: Some(f64::from(tick) / 60.0), max_texture_side: Some(8192), events, ..Default::default() };
        tick += 1;
        let output = ctx.run_ui(input, |ui| app.ui(ui, &mut frame));
        let film = shot.is_some() && tick % 2 == 0;
        if let (Some(s), Some(picture)) = (shot.as_mut(), screen.frame(&ctx, output, film)) {
            s.add(&picture);
        }
    };
    let wheel = |lines: f32| egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, lines), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: egui::Modifiers::NONE };
    let begin = |name: &str| Some(Shot::new(&out.join(format!("{name}.mp4")), TOUR));
    let secs = |s: f64| (s * 60.0).round() as u32;
    for _ in 0..60 {
        step(&mut app, vec![], &mut shot);
    }
    let fit = |app: &mut App, west: f64, south: f64, east: f64, north: f64| {
        let r = app.last_flat_rect;
        let (a, b) = (app.cam2d.proj.forward_deg(west - app.cam2d.lon0, south), app.cam2d.proj.forward_deg(east - app.cam2d.lon0, north));
        app.cam2d.fit_bounds(f64::from(r.width()), f64::from(r.height()), [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]);
        app.nav_touched = true;
    };

    // 1 · a world from nothing: three countries drawn, divided, settled
    let mut doc = map_core::Document::new("新世界", 6371.0);
    doc.meta.name = "新世界".into();
    app.doc = doc.clone();
    for _ in 0..30 {
        step(&mut app, vec![], &mut shot);
    }
    fit(&mut app, -46.0, -26.0, 46.0, 26.0);
    for _ in 0..30 {
        step(&mut app, vec![], &mut shot);
    }
    shot = begin("01-create");
    for _ in 0..secs(0.6) {
        step(&mut app, vec![], &mut shot);
    }
    let lands = [("青岚王国", (-17.0, 6.0), (15.0, 11.0), 1.0, [178, 205, 228, 255]), ("赤原共和国", (12.0, 2.0), (14.0, 13.0), 2.6, [240, 196, 160, 255]), ("白屿联邦", (31.0, -10.0), (8.0, 7.0), 4.1, [190, 222, 182, 255])];
    let mut countries = Vec::new();
    for (name, centre, size, seed, colour) in lands {
        let id = doc.add_entity(EntityKind::Country, name);
        doc.entities.get_mut(&id).unwrap().color = colour;
        countries.push(id);
        // drawn out with the brush, a stroke at a time
        for k in 1..=10 {
            let ring = coast(centre, size, seed, 0.25 + 0.075 * f64::from(k));
            app.doc = overlay::apply(&doc, &ring, DrawIntent::Take(id)).expect("land").0;
            for _ in 0..4 {
                step(&mut app, vec![], &mut shot);
            }
        }
        doc = app.doc.clone();
        for _ in 0..secs(0.45) {
            step(&mut app, vec![], &mut shot);
        }
    }
    for (i, &id) in countries.iter().enumerate() {
        let spec = PartitionSpec { units: [7, 6, 3][i], seed: 11 + i as u64, provinces: true, ..Default::default() };
        let provinces = doc.partition_plan(id, &spec).and_then(|plan| doc.apply_partition(&plan, &spec)).expect("provinces");
        app.doc = doc.clone();
        for _ in 0..secs(0.5) {
            step(&mut app, vec![], &mut shot);
        }
        for (j, p) in provinces.iter().enumerate() {
            let Some(face) = doc.faces_of(*p).into_iter().max_by(|&a, &b| doc.topo.face_area(a, doc.radius()).total_cmp(&doc.topo.face_area(b, doc.radius()))) else { continue };
            let (outer, holes) = doc.topo.face_planar(face);
            let Some(([x, y], _)) = map_core::geom::interior_point(&outer, &holes) else { continue };
            let stem: String = doc.entities[p].name.chars().take(2).collect();
            let city = doc.add_city(LonLat::new(x, y), &format!("{stem}城"));
            doc.entities.get_mut(p).unwrap().capital = Some(city);
            if j == 0 {
                doc.entities.get_mut(&id).unwrap().capital = Some(city);
            }
        }
        app.doc = doc.clone();
        for _ in 0..secs(0.5) {
            step(&mut app, vec![], &mut shot);
        }
    }
    for _ in 0..secs(1.6) {
        step(&mut app, vec![], &mut shot);
    }
    shot.take().unwrap().finish();
    let created = doc.clone();

    // 2 · a finished world, zoomed into by the wheel
    app.doc = map_io::project::load(&world).expect("the project");
    app.doc.set_year(Some(2897));
    for _ in 0..60 {
        step(&mut app, vec![], &mut shot);
    }
    fit(&mut app, 108.0, 16.0, 158.0, 60.0);
    for _ in 0..90 {
        step(&mut app, vec![], &mut shot);
    }
    let r = app.last_flat_rect;
    let cursor = r.center() + egui::vec2(-r.width() * 0.04, r.height() * 0.06);
    step(&mut app, vec![egui::Event::PointerMoved(cursor)], &mut shot);
    shot = begin("02-zoom");
    for _ in 0..secs(1.0) {
        step(&mut app, vec![], &mut shot);
    }
    for (notches, lines) in [(9, 1.0f32), (9, -1.0)] {
        for n in 0..notches {
            step(&mut app, vec![wheel(lines)], &mut shot);
            for _ in 0..secs(if n == notches - 1 { 1.6 } else { 0.38 }) {
                step(&mut app, vec![], &mut shot);
            }
        }
    }
    shot.take().unwrap().finish();

    // 3 · flown over to another continent, a country at a time
    shot = begin("03-fly");
    for (code, hold) in [("EL", 1.6), ("IT", 1.4), ("AK", 1.8)] {
        app.selected = app.doc.entity_by_code(code);
        app.zoom_to_selection(true);
        for _ in 0..secs(1.4 + hold) {
            step(&mut app, vec![], &mut shot);
        }
    }
    app.selected = None;
    shot.take().unwrap().finish();

    // 4 · the same land as a thematic map of its population
    let political = app.doc.theme.clone();
    fit(&mut app, -46.0, 17.0, 27.0, 50.0);
    app.tab = crate::panels::Tab::Theme;
    for _ in 0..30 {
        step(&mut app, vec![], &mut shot);
    }
    shot = begin("04-theme");
    for _ in 0..secs(1.0) {
        step(&mut app, vec![], &mut shot);
    }
    app.doc.theme = map_core::theme::ThemeSpec { mode: map_core::theme::ThemeMode::Choropleth, field_key: "population".into(), classes: 6, method: map_core::theme::ClassMethod::Quantile, ramp: vec![[255, 250, 214, 255], [214, 236, 182, 255], [140, 207, 186, 255], [72, 170, 194, 255], [37, 118, 180, 255], [34, 68, 140, 255]], ..political.clone() };
    for _ in 0..secs(3.6) {
        step(&mut app, vec![], &mut shot);
    }
    shot.take().unwrap().finish();
    app.doc.theme = political;
    app.tab = crate::panels::Tab::Countries;

    // 5 · the new world through its years: borders that move
    let mut doc = created;
    let [blue, red, green] = [countries[0], countries[1], countries[2]];
    for (year, owner, centre, size, seed) in [
        (1210, red, (-4.0, 2.0), (9.0, 7.0), 7.0),
        (1340, green, (22.0, -4.0), (7.0, 6.0), 3.0),
        (1455, blue, (6.0, 8.0), (8.0, 6.0), 5.0),
        (1520, red, (-20.0, -2.0), (7.0, 6.0), 9.0),
    ] {
        doc.set_year(Some(year));
        let ring = coast(centre, size, seed, 1.0);
        doc = overlay::apply(&doc, &ring, DrawIntent::Expand(owner)).or_else(|_| overlay::apply(&doc, &ring, DrawIntent::Take(owner))).expect("a change of border").0;
    }
    doc.set_year(Some(1100));
    app.doc = doc;
    fit(&mut app, -46.0, -26.0, 46.0, 26.0);
    for _ in 0..60 {
        step(&mut app, vec![], &mut shot);
    }
    shot = begin("05-years");
    for _ in 0..secs(0.8) {
        step(&mut app, vec![], &mut shot);
    }
    for y in [1150, 1210, 1280, 1340, 1400, 1455, 1520, 1600] {
        app.doc.set_year(Some(y));
        for _ in 0..secs(if y == 1600 { 1.4 } else { 0.9 }) {
            step(&mut app, vec![], &mut shot);
        }
    }
    shot.take().unwrap().finish();
    app.doc = map_io::project::load(&world).expect("the project");
    app.doc.set_year(Some(2897));

    // 6 · the globe, turned from one continent to the other
    app.layout = Layout::Globe;
    app.globe.center_lat = 30.0;
    app.globe.center_lon = 150.0;
    for _ in 0..60 {
        step(&mut app, vec![], &mut shot);
    }
    shot = begin("06-globe");
    let turn = secs(6.5);
    for i in 0..turn {
        let t = f64::from(i) / f64::from(turn);
        let ease = t * t * (3.0 - 2.0 * t);
        app.globe.center_lon = 150.0 - 150.0 * ease;
        app.nav_touched = true;
        step(&mut app, vec![], &mut shot);
    }
    let centre = egui::pos2(rect.width() * 0.4, rect.height() * 0.5);
    step(&mut app, vec![egui::Event::PointerMoved(centre)], &mut shot);
    for _ in 0..3 {
        step(&mut app, vec![wheel(1.0)], &mut shot);
        for _ in 0..secs(0.45) {
            step(&mut app, vec![], &mut shot);
        }
    }
    for _ in 0..secs(1.4) {
        step(&mut app, vec![], &mut shot);
    }
    shot.take().unwrap().finish();

    // 7 · its planet among the stars
    app.layout = Layout::Flat;
    app.star_map.open = true;
    for _ in 0..60 {
        step(&mut app, vec![], &mut shot);
    }
    shot = begin("07-stars");
    for _ in 0..secs(5.0) {
        step(&mut app, vec![], &mut shot);
    }
    shot.take().unwrap().finish();
    app.star_map.open = false;
    println!("the tour is in {}", out.display());
    app.on_exit();
    crate::shutdown::finish();
}
