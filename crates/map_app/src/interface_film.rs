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
    if let Some(seed) = std::env::var("ATLAS_FILM_WIZARD").ok().and_then(|s| s.parse().ok()) {
        // a world from the new-world wizard (smooth borders and rivers)
        app.doc = map_core::worldgen::generate(&map_core::worldgen::WorldSpec { seed, countries: 24, rivers: 12, ..Default::default() }).expect("a world").0;
    } else if world.is_none() {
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
    // against the whole map (on the globe, the height above it in km), each
    // left to settle
    if let Ok(stations) = std::env::var("ATLAS_FILM_STATIONS") {
        // (the project's opening view may show a part of the map)
        let mut whole = app.cam2d;
        whole.fit_bounds(f64::from(app.last_flat_rect.width()), f64::from(app.last_flat_rect.height()), whole.proj.bounds());
        for (i, station) in stations.split(';').enumerate() {
            let v: Vec<f64> = station.split(',').map(|x| x.trim().parse().expect("lon,lat,scale")).collect();
            app.cam2d.zoom = whole.zoom * v[2];
            app.cam2d.centre_on(map_core::LonLat::new(v[0], v[1]));
            app.globe.center_lon = v[0];
            app.globe.center_lat = v[1];
            app.globe.dist = 1.0 + v[2] / app.doc.radius();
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

const TOUR: [u32; 2] = [1920, 1080];
const POINTS: f32 = 1.25;

/// The shot being filmed: its video, the file it goes to, the lines of
/// explanation with their times, and the frames written so far.
type Take = (Shot, PathBuf, Vec<(f64, String)>, u32);

/// The off-screen interface with a hand on it: a pointer that moves, clicks
/// and drags as a person would, drawn into the pictures, and the frames sent
/// to the shot being filmed (every other one of 60 a second), with the lines
/// of explanation given during the shot and when.
struct Rig {
    ctx: egui::Context,
    frame: eframe::Frame,
    app: App,
    screen: Screen,
    rect: egui::Rect,
    tick: u32,
    shot: Option<Take>,
    pointer: Option<egui::Pos2>,
    down: bool,
    ripples: Vec<(egui::Pos2, u32)>,
    out: PathBuf,
}

impl Rig {
    fn step(&mut self, events: Vec<egui::Event>) {
        let input = egui::RawInput { screen_rect: Some(self.rect), time: Some(f64::from(self.tick) / 60.0), max_texture_side: Some(8192), events, ..Default::default() };
        self.tick += 1;
        let app = &mut self.app;
        let frame = &mut self.frame;
        let output = self.ctx.run_ui(input, |ui| app.ui(ui, &mut *frame));
        let film = self.shot.is_some() && self.tick.is_multiple_of(2);
        if let Some(mut picture) = self.screen.frame(&self.ctx, output, film) {
            self.paint_hand(&mut picture);
            if let Some((shot, _, _, frames)) = self.shot.as_mut() {
                shot.add(&picture);
                *frames += 1;
            }
        }
    }

    /// A picture of the next frame, as `name`.png in the output folder.
    fn snap(&mut self, name: &str) {
        let input = egui::RawInput { screen_rect: Some(self.rect), time: Some(f64::from(self.tick) / 60.0), max_texture_side: Some(8192), ..Default::default() };
        self.tick += 1;
        let app = &mut self.app;
        let frame = &mut self.frame;
        let output = self.ctx.run_ui(input, |ui| app.ui(ui, &mut *frame));
        if let Some(mut picture) = self.screen.frame(&self.ctx, output, true) {
            self.paint_hand(&mut picture);
            picture.save(self.out.join(format!("{name}.png"))).expect("the picture");
        }
    }

    /// The pointer and the rings of recent clicks, drawn into a picture.
    fn paint_hand(&mut self, picture: &mut image::RgbaImage) {
        let tick = self.tick;
        self.ripples.retain(|(_, t)| tick - t < 26);
        let blend = |img: &mut image::RgbaImage, x: i32, y: i32, c: [u8; 3], a: f32| {
            if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 || a <= 0.0 {
                return;
            }
            let p = img.get_pixel_mut(x as u32, y as u32);
            for (v, c) in p.0.iter_mut().zip(c) {
                *v = (f32::from(*v) * (1.0 - a) + f32::from(c) * a) as u8;
            }
        };
        for (at, t) in &self.ripples {
            let age = (tick - t) as f32 / 26.0;
            let (cx, cy, r) = (at.x * POINTS, at.y * POINTS, 8.0 + 30.0 * age);
            for y in (cy - r - 3.0) as i32..=(cy + r + 3.0) as i32 {
                for x in (cx - r - 3.0) as i32..=(cx + r + 3.0) as i32 {
                    let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                    let a = (1.0 - (d - r).abs() / 2.5).clamp(0.0, 1.0) * (1.0 - age) * 0.9;
                    blend(picture, x, y, [240, 140, 40], a);
                }
            }
        }
        let Some(at) = self.pointer else { return };
        // an arrow, white with a dark rim, a little smaller while pressed
        let arrow = [(0.0f32, 0.0f32), (0.0, 21.0), (5.0, 16.5), (8.6, 24.5), (12.0, 23.0), (8.4, 15.2), (15.0, 15.0)];
        let k = if self.down { 1.15 } else { 1.3 };
        let (ox, oy) = (at.x * POINTS, at.y * POINTS);
        let inside = |px: f32, py: f32, grow: f32| {
            let pts: Vec<(f32, f32)> = arrow.iter().map(|(x, y)| (ox + ((x - 5.0) * grow + 5.0) * k, oy + ((y - 12.0) * grow + 12.0) * k)).collect();
            let mut c = false;
            let mut j = pts.len() - 1;
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[j]);
                if (a.1 > py) != (b.1 > py) && px < (b.0 - a.0) * (py - a.1) / (b.1 - a.1) + a.0 {
                    c = !c;
                }
                j = i;
            }
            c
        };
        for y in (oy - 8.0) as i32..(oy + 42.0) as i32 {
            for x in (ox - 8.0) as i32..(ox + 32.0) as i32 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                if inside(px, py, 1.0) {
                    blend(picture, x, y, [255, 255, 255], 1.0);
                } else if inside(px, py, 1.2) {
                    blend(picture, x, y, [20, 20, 24], 0.92);
                }
            }
        }
    }

    fn idle(&mut self, secs: f64) {
        for _ in 0..(secs * 60.0).round() as u32 {
            self.step(vec![]);
        }
    }

    fn begin(&mut self, name: &str) {
        let file = self.out.join(format!("{name}.mp4"));
        self.shot = Some((Shot::new(&file, TOUR), self.out.join(format!("{name}.json")), Vec::new(), 0));
    }

    fn end(&mut self) {
        let (shot, notes_file, notes, _) = self.shot.take().expect("a shot");
        shot.finish();
        let notes: Vec<serde_json::Value> = notes.into_iter().map(|(t, s)| serde_json::json!({ "t": t, "text": s })).collect();
        std::fs::write(notes_file, serde_json::to_string_pretty(&notes).unwrap()).expect("the notes");
    }

    /// A line of explanation from this moment of the shot on.
    fn note(&mut self, text: &str) {
        if let Some((_, _, notes, frames)) = self.shot.as_mut() {
            notes.push((f64::from(*frames) / 30.0, text.to_string()));
        }
    }

    /// Where a place is in the flat view (points).
    fn at(&self, ll: map_core::LonLat) -> egui::Pos2 {
        let d = self.app.cam2d.lonlat_to_screen(ll);
        self.app.last_flat_rect.center() + egui::vec2(d[0] as f32, d[1] as f32)
    }

    fn seen(&self, ll: map_core::LonLat) -> bool {
        self.app.last_flat_rect.shrink(40.0).contains(self.at(ll))
    }

    fn move_to(&mut self, to: egui::Pos2, secs: f64) {
        let from = self.pointer.unwrap_or(to + egui::vec2(160.0, 120.0));
        let n = ((secs * 60.0) as u32).max(1);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let p = from + (to - from) * (t * t * (3.0 - 2.0 * t));
            self.pointer = Some(p);
            self.step(vec![egui::Event::PointerMoved(p)]);
        }
    }

    fn button(&mut self, pressed: bool) {
        let pos = self.pointer.expect("a pointer");
        self.down = pressed;
        if pressed {
            self.ripples.push((pos, self.tick));
        }
        self.step(vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }]);
    }

    fn click(&mut self, at: egui::Pos2, travel: f64) {
        self.move_to(at, travel);
        self.idle(0.1);
        self.button(true);
        self.step(vec![]);
        self.button(false);
        self.idle(0.3);
    }

    fn double_click(&mut self, at: egui::Pos2, travel: f64) {
        self.move_to(at, travel);
        self.idle(0.1);
        for _ in 0..2 {
            self.button(true);
            self.step(vec![]);
            self.button(false);
            self.step(vec![]);
        }
        self.idle(0.4);
    }

    /// Press, move along `path` over `secs`, release.
    fn drag(&mut self, path: &[egui::Pos2], secs: f64) {
        self.move_to(path[0], 0.5);
        self.button(true);
        let n = ((secs * 60.0) as usize).max(path.len());
        for i in 1..=n {
            let f = i as f32 / n as f32 * (path.len() - 1) as f32;
            let j = (f as usize).min(path.len() - 2);
            let p = path[j] + (path[j + 1] - path[j]) * (f - j as f32);
            self.pointer = Some(p);
            self.step(vec![egui::Event::PointerMoved(p)]);
        }
        self.button(false);
        self.idle(0.3);
    }

    fn tool(&mut self, tool: crate::view::Tool) {
        self.app.tool = tool;
        self.step(vec![]);
    }

    /// The flat view fitted to a box of longitude and latitude, at once or in a flight.
    fn view(&mut self, west: f64, south: f64, east: f64, north: f64, fly: bool) {
        let r = self.app.last_flat_rect;
        let cam = self.app.cam2d;
        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for (lon, lat) in [(west, south), (east, north), (west, north), (east, south), ((west + east) * 0.5, south), ((west + east) * 0.5, north)] {
            let q = cam.proj.forward_deg(map_core::geom::wrap_lon(lon - cam.lon0), lat);
            b = [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])];
        }
        let (w, h) = (f64::from(r.width()), f64::from(r.height()));
        let centre = [(b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5];
        let zoom = (w / (b[2] - b[0])).min(h / (b[3] - b[1])) * 0.95;
        if fly {
            self.app.motion.fly_flat(&cam, centre, zoom, w, self.app.time);
        } else {
            self.app.motion.stop();
            self.app.cam2d.center = centre;
            self.app.cam2d.zoom = zoom;
        }
        self.app.nav_touched = true;
    }

    fn load(&mut self, doc: map_core::Document) {
        self.app.doc = doc;
        self.app.selected = None;
        self.app.tool = crate::view::Tool::Select;
        self.idle(0.5);
    }
}

/// The largest face of a unit.
fn largest_face(doc: &map_core::Document, unit: map_core::EntityId) -> Option<map_core::FaceId> {
    doc.faces_of_tree(unit).into_iter().max_by(|&a, &b| doc.topo.face_area(a, doc.radius()).total_cmp(&doc.topo.face_area(b, doc.radius())))
}

fn inside_of(doc: &map_core::Document, face: map_core::FaceId) -> Option<map_core::LonLat> {
    let (outer, holes) = doc.topo.face_planar(face);
    map_core::geom::interior_point(&outer, &holes).map(|([x, y], _)| map_core::LonLat::new(x, y))
}

fn land_of(doc: &map_core::Document, unit: map_core::EntityId) -> f64 {
    doc.faces_of_tree(unit).iter().map(|f| doc.topo.face_area(*f, doc.radius())).sum()
}

fn water(doc: &map_core::Document, at: map_core::LonLat) -> bool {
    let f = doc.topo.face_at(at);
    f == map_core::topo::BACKGROUND || !doc.owner.contains_key(&f)
}

/// A tour of the program for a short film of about three minutes, one video
/// and one file of explanations with their times per shot: a world made by
/// the wizard and worked on by hand, a large project, the real Earth from
/// public data, a campaign and a battle of 1812, the stars.
///   ATLAS_FILM_OUT=<folder> ATLAS_TOUR_WORLD=<a large project> [ATLAS_TOUR_EARTH=<project>] [ATLAS_TOUR_CAMPAIGN=<project>]
///     [ATLAS_FILM_FFMPEG=<ffmpeg>] cargo test --release -p map_app --bin atlas -- --ignored interface_tour --nocapture
/// The large project is expected to have countries coded EL, IT and AK and a
/// `population` field (the Ithaer test project); the Earth, a `人口估计`
/// field; the campaign, its routes and marks (both made from public data by
/// a local example that is not in the repository).
#[test]
#[ignore = "manual: needs a graphics device and ffmpeg, writes videos of the interface"]
fn interface_tour() {
    use crate::view::Tool;
    use map_core::LonLat;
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
    let mut app = App::new(&cc, map_io::png::find_system_font().map(Arc::new), None);
    app.layout = Layout::Flat;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(TOUR[0] as f32 / POINTS, TOUR[1] as f32 / POINTS));
    let mut rig = Rig { ctx, frame: eframe::Frame::_new_kittest(), app, screen: Screen::new(TOUR), rect, tick: 0, shot: None, pointer: None, down: false, ripples: vec![], out: out.clone() };
    rig.idle(1.0);
    let wheel = |lines: f32| egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, lines), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: egui::Modifiers::NONE };
    let ramp = vec![[255, 250, 214, 255], [214, 236, 182, 255], [140, 207, 186, 255], [72, 170, 194, 255], [37, 118, 180, 255], [34, 68, 140, 255]];

    // ── 1 · a world: made by the wizard, then worked on by hand ──
    let blank = map_core::Document::new("新世界", 6371.0);
    rig.load(blank.clone());
    rig.view(-180.0, -70.0, 180.0, 75.0, false);
    rig.idle(0.5);
    let spec = map_core::worldgen::WorldSpec { seed: 2026, land: 0.3, continents: 3, roughness: 0.55, countries: 30, rivers: 16, ..Default::default() };
    let (made, report) = map_core::worldgen::generate(&spec).expect("a world");
    println!("wizard: {} countries, {} rivers, {} cities", report.countries, report.rivers, report.cities);
    let tops: Vec<_> = made.countries().into_iter().filter(|c| made.entities[c].parent.is_none()).collect();
    let main = *tops.iter().max_by(|a, b| land_of(&made, **a).total_cmp(&land_of(&made, **b))).expect("countries");
    let main_face = largest_face(&made, main).expect("land");
    let main_at = inside_of(&made, main_face).expect("a point inside");
    let bbox = made.topo.faces[&main_face].bbox;
    let (cx, cy) = ((bbox[0] + bbox[2]) * 0.5, (bbox[1] + bbox[3]) * 0.5);
    let half = ((bbox[2] - bbox[0]).max((bbox[3] - bbox[1]) * 1.7) * 0.95).clamp(10.0, 40.0);
    let focus = (cx - half, cy - half * 0.58, cx + half, cy + half * 0.58);
    rig.begin("01-wizard");
    rig.idle(0.8);
    rig.note("新建世界向导：设定种子、陆地比例、大陆与国家数量");
    rig.idle(1.4);
    rig.app.doc = made.clone();
    rig.idle(2.4);
    rig.note(&format!("一次生成 {} 个国家、{} 条河流与各国首都；同一种子总得到同一个世界", report.countries, report.rivers));
    rig.idle(1.0);
    rig.view(focus.0, focus.1, focus.2, focus.3, true);
    rig.idle(3.6);
    rig.end();

    // a new island beside it, painted with the land brush
    let mut sea = LonLat::new(focus.2 - half * 0.25, focus.3 - half * 0.2);
    'look: for ring in 3..16 {
        for k in 0..24 {
            let a = f64::from(k) / 24.0 * std::f64::consts::TAU;
            let r = f64::from(ring) * half * 0.06;
            let p = LonLat::new(cx + a.cos() * r * 1.6, cy + a.sin() * r);
            if p.lon < focus.0 + half * 0.25 || p.lon > focus.2 - half * 0.25 || p.lat < focus.1 + half * 0.15 || p.lat > focus.3 - half * 0.15 {
                continue;
            }
            let clear = (0..12).all(|j| {
                let b = f64::from(j) / 12.0 * std::f64::consts::TAU;
                (1..=3).all(|s| water(&made, LonLat::new(p.lon + b.cos() * half * 0.05 * f64::from(s), p.lat + b.sin() * half * 0.04 * f64::from(s))))
            });
            if water(&made, p) && clear {
                sea = p;
                break 'look;
            }
        }
    }
    rig.begin("02-draw");
    rig.note("画陆地：选「画陆地」画笔，按住鼠标拖动，涂出一座新岛");
    rig.tool(Tool::DrawLand);
    rig.app.brush_paint = true;
    rig.app.brush_px = 22.0;
    rig.idle(0.6);
    let centre = rig.at(sea);
    let blob: Vec<egui::Pos2> = (0..=48).map(|i| {
        let t = i as f32 / 48.0;
        let a = t * std::f32::consts::TAU * 1.6;
        let r = 10.0 + 26.0 * t;
        centre + egui::vec2(a.cos() * r * 1.4, a.sin() * r)
    }).collect();
    rig.drag(&blob, 2.8);
    rig.idle(1.0);
    rig.app.brush_paint = false;
    // the island goes to the nearest country, with the territory brush
    let near = tops.iter().copied().min_by(|a, b| {
        let d = |c: map_core::EntityId| largest_face(&made, c).and_then(|f| inside_of(&made, f)).map_or(f64::MAX, |p| map_core::geom::geo_dist_deg(p, sea));
        d(*a).total_cmp(&d(*b))
    }).expect("a country");
    let near_name = rig.app.doc.entities[&near].name.clone();
    rig.note(&format!("领土画笔：以「{near_name}」为画笔，单击新岛，把它划入该国"));
    rig.app.brush = Some(near);
    rig.tool(Tool::Assign);
    rig.idle(0.8);
    rig.click(centre, 0.6);
    rig.idle(2.0);
    rig.end();

    // a border drawn across the largest country, then provinces made for it
    rig.begin("03-borders");
    rig.note("切分：从边界上起笔，单击几点穿过国土，落回边界，把一块国土切成两半");
    rig.tool(Tool::Split);
    rig.idle(0.6);
    let doc = rig.app.doc.clone();
    let (outer, _) = doc.topo.face_planar(main_face);
    let n = outer.len();
    let mut cut = None;
    for i in 0..n {
        let j = (i + n / 2) % n;
        let (a, b) = (LonLat::new(outer[i][0], outer[i][1]), LonLat::new(outer[j][0], outer[j][1]));
        let mid = |t: f64, bend: f64| LonLat::new(a.lon + (b.lon - a.lon) * t - (b.lat - a.lat) * bend, a.lat + (b.lat - a.lat) * t + (b.lon - a.lon) * bend);
        let inside = (1..40).all(|k| {
            let t = f64::from(k) / 40.0;
            let bend = 0.06 * (t * std::f64::consts::PI).sin();
            doc.topo.face_at(mid(t, bend)) == main_face && doc.topo.face_at(mid(t, -bend)) == main_face
        });
        if inside && map_core::geom::geo_dist_deg(a, b) > half * 0.5 && rig.seen(a) && rig.seen(b) {
            cut = Some((a, b));
            break;
        }
    }
    if let Some((a, b)) = cut {
        let mid = |t: f64, bend: f64| LonLat::new(a.lon + (b.lon - a.lon) * t - (b.lat - a.lat) * bend, a.lat + (b.lat - a.lat) * t + (b.lon - a.lon) * bend);
        for (k, p) in [a, mid(0.33, 0.04), mid(0.66, -0.04), b].into_iter().enumerate() {
            let at = rig.at(p);
            rig.click(at, if k == 0 { 0.7 } else { 0.5 });
        }
        rig.idle(0.5);
        // the smaller half goes to a new country, with the territory brush
        let halves: Vec<_> = rig.app.doc.faces_of(main).into_iter().filter(|f| !doc.topo.faces.contains_key(f) || *f == main_face).collect();
        if let Some(&half_face) = halves.iter().min_by(|a, b| rig.app.doc.topo.face_area(**a, 6371.0).total_cmp(&rig.app.doc.topo.face_area(**b, 6371.0))) {
            let at = inside_of(&rig.app.doc, half_face).map(|p| rig.at(p));
            let name = "云州国";
            let new = rig.app.doc.add_entity(map_core::EntityKind::Country, name);
            rig.app.doc.entities.get_mut(&new).unwrap().color = [176, 200, 226, 255];
            rig.idle(1.0);
            rig.note(&format!("新建国家「{name}」，用领土画笔单击一半国土，把它划给新国"));
            rig.app.brush = Some(new);
            rig.tool(Tool::Assign);
            rig.idle(0.8);
            if let Some(at) = at {
                rig.click(at, 0.7);
            }
            rig.idle(1.2);
        }
    } else {
        println!("no line across the largest country");
    }
    rig.idle(1.2);
    rig.note("自动划分：按面积把国家分成省份，边界尽量沿河流与山脊，再给每省设首府");
    rig.tool(Tool::Select);
    let pick = rig.at(main_at);
    rig.click(pick, 0.6);
    rig.idle(0.8);
    let mut divided = Vec::new();
    for (k, country) in tops.iter().copied().enumerate() {
        if divided.len() >= 5 {
            break;
        }
        let mut d = rig.app.doc.clone();
        let Some(p) = largest_face(&d, country).and_then(|f| inside_of(&d, f)) else { continue };
        if !rig.seen(p) {
            continue;
        }
        let spec = map_core::partition::PartitionSpec { units: 4 + k % 4, seed: 7 + k as u64, provinces: true, ..Default::default() };
        let Ok(units) = d.partition_plan(country, &spec).and_then(|plan| d.apply_partition(&plan, &spec)) else { continue };
        for u in &units {
            if let Some(at) = largest_face(&d, *u).and_then(|f| inside_of(&d, f)) {
                let stem: String = d.entities[u].name.chars().take(2).collect();
                let c = d.add_city(at, &format!("{stem}城"));
                d.entities.get_mut(u).unwrap().capital = Some(c);
            }
        }
        rig.app.doc = d;
        divided.push(country);
        rig.idle(0.9);
    }
    rig.app.selected = None;
    rig.idle(1.6);
    rig.end();

    // a river from the inland to the sea, and towns along it
    rig.begin("04-rivers");
    rig.note("河流：选「河流」，单击加点，双击结束；起止点会吸附到海岸与其他河流");
    rig.tool(Tool::River);
    rig.idle(0.6);
    let doc = rig.app.doc.clone();
    let river_country = divided.iter().copied().find(|c| largest_face(&doc, *c).and_then(|f| inside_of(&doc, f)).is_some_and(|p| rig.app.last_flat_rect.shrink(160.0).contains(rig.at(p)))).unwrap_or(main);
    let rf = largest_face(&doc, river_country).unwrap_or(main_face);
    let source = inside_of(&doc, rf).unwrap_or(main_at);
    // to the nearest coast in sight, not too near
    let sea_side = |f: map_core::FaceId| f == map_core::topo::BACKGROUND || !doc.owner.contains_key(&f);
    let mouth = doc.topo.edges.values()
        .filter(|e| sea_side(e.left) != sea_side(e.right))
        .flat_map(|e| e.pts.iter().copied())
        .filter(|p| rig.seen(*p) && map_core::geom::geo_dist_deg(*p, source) > half * 0.3)
        .min_by(|a, b| map_core::geom::geo_dist_deg(*a, source).total_cmp(&map_core::geom::geo_dist_deg(*b, source)))
        .unwrap_or(source);
    let along = |t: f64, side: f64| {
        let wiggle = (t * std::f64::consts::PI * 2.0).sin() * 0.08 * (1.0 - t) + side;
        LonLat::new(source.lon + (mouth.lon - source.lon) * t - (mouth.lat - source.lat) * wiggle, source.lat + (mouth.lat - source.lat) * t + (mouth.lon - source.lon) * wiggle)
    };
    // (from a little off the province's seat, which a click would select)
    let course: Vec<LonLat> = (0..=6).map(|k| along(0.12 + 0.88 * f64::from(k) / 6.0, 0.0)).collect();
    for (k, p) in course.iter().enumerate() {
        let at = rig.at(*p);
        if k == course.len() - 1 {
            rig.double_click(at, 0.45);
        } else {
            rig.click(at, if k == 0 { 0.7 } else { 0.4 });
        }
    }
    rig.idle(1.4);
    rig.note("城市：选「城市」，单击放下城市，自动取名并归入所在的省");
    rig.tool(Tool::City);
    rig.idle(0.6);
    for t in [0.34, 0.6, 0.84] {
        let at = rig.at(along(t, 0.07));
        rig.click(at, 0.55);
        rig.idle(0.3);
    }
    rig.idle(1.8);
    rig.end();

    // history: from a chosen year, land changes hands; the years before keep theirs
    let doc = rig.app.doc.clone();
    let neighbour = doc.topo.edges.values().find_map(|e| {
        let side = |f: &map_core::FaceId| doc.owner.get(f).map(|o| doc.top_ancestor(*o));
        match (side(&e.left), side(&e.right)) {
            (Some(l), Some(r)) if l == main && r != main => Some(r),
            (Some(l), Some(r)) if r == main && l != main => Some(l),
            _ => None,
        }
    });
    rig.begin("05-history");
    rig.app.doc.set_year(Some(1450));
    rig.idle(0.6);
    rig.note("历史：时间轴定在 1450 年，用领土画笔把边境的几个省划给邻国");
    rig.idle(1.0);
    if let Some(n) = neighbour {
        rig.app.brush = Some(n);
        rig.tool(Tool::Assign);
        let towards = largest_face(&doc, n).and_then(|f| inside_of(&doc, f)).unwrap_or(main_at);
        let mut faces: Vec<_> = doc.faces_of_tree(main).into_iter().filter_map(|f| inside_of(&doc, f)).filter(|p| rig.seen(*p)).collect();
        faces.sort_by(|a, b| map_core::geom::geo_dist_deg(*a, towards).total_cmp(&map_core::geom::geo_dist_deg(*b, towards)));
        for p in faces.iter().take(3) {
            let at = rig.at(*p);
            rig.click(at, 0.6);
            rig.idle(0.4);
        }
    }
    rig.idle(1.0);
    rig.note("1449 年仍是原样，1450 年起才改变：每次修改只记在它所在的年份");
    rig.tool(Tool::Select);
    for y in [1449, 1450, 1449, 1450] {
        rig.app.doc.set_year(Some(y));
        rig.idle(1.1);
    }
    rig.idle(0.6);
    rig.end();
    rig.pointer = None;

    // ── 2 · a large project ──
    let mut ithaer = map_io::project::load(&world).expect("the project");
    ithaer.set_year(Some(2897));
    rig.load(ithaer);
    rig.view(108.0, 16.0, 158.0, 60.0, false);
    rig.idle(1.2);
    let r = rig.app.last_flat_rect;
    let cursor = r.center() + egui::vec2(-r.width() * 0.04, r.height() * 0.06);
    rig.pointer = Some(cursor);
    rig.step(vec![egui::Event::PointerMoved(cursor)]);
    rig.begin("06-zoom");
    rig.note("大型工程：八百多个行政单位、七百多座城市");
    rig.idle(1.4);
    rig.note("滚轮缩放：国界、省界、城市与各级名称在各自的尺度淡入淡出");
    for (notches, lines) in [(8, 1.0f32), (8, -1.0)] {
        for k in 0..notches {
            rig.step(vec![wheel(lines)]);
            rig.idle(if k == notches - 1 { 1.6 } else { 0.4 });
        }
    }
    rig.end();
    rig.pointer = None;
    rig.begin("07-fly");
    rig.note("选中国家，「缩放到所选」：视图平滑飞往目标");
    for (code, hold) in [("EL", 1.4), ("IT", 1.2), ("AK", 1.6)] {
        rig.app.selected = rig.app.doc.entity_by_code(code);
        rig.app.zoom_to_selection(true);
        rig.idle(1.4 + hold);
    }
    rig.app.selected = None;
    rig.end();
    let political = rig.app.doc.theme.clone();
    rig.view(-46.0, 17.0, 27.0, 50.0, false);
    rig.app.tab = crate::panels::Tab::Theme;
    rig.idle(0.6);
    rig.begin("08-theme");
    rig.note("专题图：按人口字段分位数分级设色，图例随之生成");
    rig.idle(1.0);
    rig.app.doc.theme = map_core::theme::ThemeSpec { mode: map_core::theme::ThemeMode::Choropleth, field_key: "population".into(), classes: 6, method: map_core::theme::ClassMethod::Quantile, ramp: ramp.clone(), ..political.clone() };
    rig.idle(4.4);
    rig.end();
    rig.app.doc.theme = political;
    rig.app.tab = crate::panels::Tab::Countries;
    rig.app.layout = Layout::Globe;
    rig.app.globe.center_lat = 30.0;
    rig.app.globe.center_lon = 150.0;
    rig.idle(1.0);
    rig.begin("09-globe");
    rig.note("同一份地图，在球体上转动查看");
    let turn = 400;
    for i in 0..turn {
        let t = f64::from(i) / f64::from(turn);
        rig.app.globe.center_lon = 150.0 - 150.0 * t * t * (3.0 - 2.0 * t);
        rig.app.nav_touched = true;
        rig.step(vec![]);
    }
    rig.idle(0.8);
    rig.end();
    rig.app.layout = Layout::Flat;

    // ── 3 · the real Earth, from public data ──
    if let Some(earth) = std::env::var_os("ATLAS_TOUR_EARTH").map(PathBuf::from) {
        use map_core::projection::Projection;
        let earth = map_io::project::load(&earth).expect("the Earth");
        let (countries, rivers) = (earth.countries().len(), earth.rivers.len());
        let capitals = earth.entities.values().filter(|e| e.kind == map_core::EntityKind::City).count();
        rig.load(blank.clone());
        rig.app.cam2d.proj = Projection::EqualEarth;
        rig.app.cam2d.lon0 = 10.0;
        rig.view(-170.0, -60.0, 190.0, 84.0, false);
        rig.idle(0.6);
        rig.begin("10-earth");
        rig.note("导入公开地理数据：Natural Earth 1:50m 国界、河流与城市（GeoJSON）");
        rig.idle(1.4);
        rig.app.doc = earth;
        rig.idle(2.0);
        rig.note("修复模式自动吸附、拼接共享边界：");
        rig.note(&format!("{countries} 个国家与地区、{rivers} 段河流、{capitals} 座首都，属性成为数据字段"));
        rig.idle(3.0);
        for (proj, name) in [(Projection::Mercator, "墨卡托"), (Projection::Miller, "米勒"), (Projection::Equirectangular, "等距圆柱"), (Projection::EqualEarth, "Equal Earth 等积")] {
            rig.note(&format!("切换投影：{name}"));
            rig.app.cam2d.proj = proj;
            rig.view(-170.0, -60.0, 190.0, 84.0, false);
            rig.idle(2.0);
        }
        rig.note("专题图：各国人口估计（来自数据的 POP_EST 字段），分位数六级");
        let political = rig.app.doc.theme.clone();
        rig.app.tab = crate::panels::Tab::Theme;
        rig.app.doc.theme = map_core::theme::ThemeSpec { mode: map_core::theme::ThemeMode::Choropleth, field_key: "人口估计".into(), classes: 6, method: map_core::theme::ClassMethod::Quantile, ramp: ramp.clone(), ..political.clone() };
        rig.idle(4.2);
        rig.app.doc.theme = political;
        rig.app.tab = crate::panels::Tab::Countries;
        rig.note("放大到欧洲：国界、河流与首都");
        rig.view(-12.0, 34.0, 42.0, 66.0, true);
        rig.idle(4.4);
        rig.end();
    }

    // ── 4 · a campaign and a battle: Russia, 1812 ──
    if let Some(campaign) = std::env::var_os("ATLAS_TOUR_CAMPAIGN").map(PathBuf::from) {
        let full = map_io::project::load(&campaign).expect("the campaign");
        let tactical = |legend: &str| legend.starts_with("博罗季诺");
        let mut doc = full.clone();
        // everything of the war hidden at first, then shown as it happens
        for (id, _) in full.rivers.iter().filter(|(_, r)| r.route.is_some() || tactical(&r.legend)) {
            doc.rivers.get_mut(id).unwrap().hidden = true;
        }
        for id in full.symbols.keys() {
            doc.symbols.get_mut(id).unwrap().hidden = true;
        }
        rig.app.cam2d.proj = map_core::projection::Projection::EqualEarth;
        rig.app.cam2d.lon0 = 20.0;
        rig.load(doc);
        rig.view(2.0, 43.0, 46.0, 63.0, false);
        rig.idle(1.0);
        // a line drawn out over some seconds, as the army went
        let grow = |rig: &mut Rig, id: map_core::doc::LineId, secs: f64| {
            let pts = full.rivers[&id].pts.clone();
            let dense: Vec<LonLat> = pts.windows(2).flat_map(|w| (0..12).map(move |k| {
                let t = f64::from(k) / 12.0;
                LonLat::new(w[0].lon + (w[1].lon - w[0].lon) * t, w[0].lat + (w[1].lat - w[0].lat) * t)
            })).chain(pts.last().copied()).collect();
            let n = (secs * 60.0) as usize;
            for i in 1..=n {
                let upto = (dense.len() * i / n).max(2);
                let r = rig.app.doc.rivers.get_mut(&id).unwrap();
                r.hidden = false;
                r.pts = dense[..upto].to_vec();
                rig.step(vec![]);
            }
            rig.app.doc.rivers.get_mut(&id).unwrap().pts = pts;
        };
        let show = |rig: &mut Rig, name: &str, on: bool| {
            for (id, _) in full.symbols.iter().filter(|(_, s)| s.name == name) {
                rig.app.doc.symbols.get_mut(id).unwrap().hidden = !on;
            }
        };
        let named = |name: &str| full.rivers.iter().find(|(_, r)| r.name == name).map(|(id, _)| *id).unwrap_or_else(|| panic!("no line {name} in the campaign"));
        let set_lines = |rig: &mut Rig, which: &dyn Fn(&map_core::doc::LineFeature) -> bool, on: bool| {
            for (id, _) in full.rivers.iter().filter(|(_, r)| which(r)) {
                rig.app.doc.rivers.get_mut(id).unwrap().hidden = !on;
            }
        };
        let set_marks = |rig: &mut Rig, which: &dyn Fn(&map_core::symbol::MapSymbol) -> bool, on: bool| {
            for (id, _) in full.symbols.iter().filter(|(_, s)| which(s)) {
                rig.app.doc.symbols.get_mut(id).unwrap().hidden = !on;
            }
        };
        rig.begin("11-campaign");
        rig.note("模拟历史战役：1812 年拿破仑远征俄国（底图为 1815 年欧洲疆域）");
        rig.idle(2.6);
        rig.note("6 月 24 日，大军团约 42 万人渡过涅曼河；箭头宽度表示兵力");
        grow(&mut rig, named("大军团渡涅曼河东进"), 2.6);
        rig.view(13.0, 47.0, 43.0, 59.5, true);
        rig.idle(0.6);
        grow(&mut rig, named("进向斯摩棱斯克"), 1.8);
        show(&mut rig, "斯摩棱斯克战役 8月", true);
        rig.note("8 月斯摩棱斯克，9 月 7 日博罗季诺，9 月 14 日进入莫斯科");
        rig.idle(0.8);
        grow(&mut rig, named("进向莫斯科"), 2.6);
        show(&mut rig, "博罗季诺战役 9月7日", true);
        rig.idle(0.8);
        show(&mut rig, "莫斯科大火 9月", true);
        rig.idle(2.0);
        rig.end();

        // the battle itself, close up
        rig.begin("12-borodino");
        rig.note("放大到博罗季诺战场：同一张地图，从上千公里到几公里");
        set_marks(&mut rig, &|s| !tactical(&s.legend), false);
        rig.view(35.69, 55.445, 35.95, 55.585, true);
        rig.idle(0.8);
        set_lines(&mut rig, &|r| r.route.is_some() && !tactical(&r.legend), false);
        rig.idle(1.8);
        set_lines(&mut rig, &|r| tactical(&r.legend) && (r.route.is_none() || r.legend.ends_with("道路")), true);
        set_marks(&mut rig, &|s| tactical(&s.legend), true);
        rig.note("地形与工事：科洛恰河、新旧斯摩棱斯克大道、凸角堡与大炮垒");
        rig.idle(3.0);
        rig.note("双方阵线：俄军依托河谷布防，法军在西侧展开");
        for name in ["博罗季诺·俄军阵线", "博罗季诺·法军阵线"] {
            grow(&mut rig, named(name), 1.4);
        }
        rig.idle(0.6);
        rig.note("清晨起法军三路进攻：凸角堡、大炮垒与南翼乌季察");
        for name in ["达武与内伊攻击凸角堡", "欧仁攻击大炮垒", "波尼亚托夫斯基迂回乌季察"] {
            grow(&mut rig, named(name), 1.4);
        }
        rig.idle(0.6);
        rig.note("俄军反击后退守，双方伤亡逾七万，库图佐夫当夜撤离战场");
        grow(&mut rig, named("俄军反击"), 1.2);
        rig.idle(2.6);
        rig.end();

        // and back: the retreat
        rig.begin("13-retreat");
        set_lines(&mut rig, &|r| tactical(&r.legend), false);
        set_marks(&mut rig, &|s| tactical(&s.legend), false);
        set_lines(&mut rig, &|r| r.route.is_some() && !tactical(&r.legend) && r.legend != "法军撤退", true);
        for name in ["斯摩棱斯克战役 8月", "博罗季诺战役 9月7日", "莫斯科大火 9月"] {
            show(&mut rig, name, true);
        }
        rig.view(13.0, 47.0, 43.0, 59.5, true);
        rig.note("10 月撤出莫斯科，冬季撤退；黑色箭头为撤退的兵力");
        rig.idle(2.0);
        grow(&mut rig, named("撤离莫斯科"), 2.2);
        show(&mut rig, "小雅罗斯拉夫韦茨 10月24日", true);
        rig.idle(0.4);
        grow(&mut rig, named("退过别列津纳河"), 2.8);
        show(&mut rig, "克拉斯诺伊 11月", true);
        show(&mut rig, "别列津纳河 11月26—29日", true);
        rig.note("12 月退出俄国时已不足十万人");
        rig.idle(3.0);
        rig.end();
    }

    // ── 5 · among the stars ──
    rig.app.cam2d.lon0 = 0.0;
    rig.load(map_io::project::load(&world).expect("the project"));
    rig.app.star_map.open = true;
    rig.idle(1.0);
    rig.begin("14-stars");
    rig.note("星图：恒星系与轨道，推算日食与月食");
    rig.idle(5.0);
    rig.end();
    rig.app.star_map.open = false;
    println!("the tour is in {}", out.display());
    rig.app.on_exit();
    crate::shutdown::finish();
}

/// The city tool driven by hand: a street board made for a city, a street
/// and a building drawn there with the pointer (snapped to metres and right
/// angles), and a town filled into an outline from a preview; checks what
/// was made and writes pictures of it.
///   ATLAS_FILM_OUT=<folder> cargo test --release -p map_app --bin atlas -- --ignored city_tool_by_hand --nocapture
#[test]
#[ignore = "manual: needs a graphics device, writes pictures of the city tool"]
fn city_tool_by_hand() {
    use crate::urban_ui::UrbanMode;
    use crate::view::Tool;
    use map_core::urban::{Plane, UrbanRef};
    use map_core::LonLat;
    let out = PathBuf::from(std::env::var_os("ATLAS_FILM_OUT").expect("set ATLAS_FILM_OUT to a folder"));
    std::fs::create_dir_all(&out).expect("the folder");
    let dir = tempfile::tempdir().expect("a folder");
    let prefs_file = dir.path().join("prefs.json");
    let prefs = map_io::prefs::Prefs { cache_directory: Some(dir.path().into()), autosave_on: false, welcome: false, ui_scale: POINTS, ..Default::default() };
    map_io::prefs::save(&prefs_file, &prefs).expect("preferences");
    unsafe { std::env::set_var("ATLAS_PREFS", &prefs_file) };
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = App::new(&cc, map_io::png::find_system_font().map(Arc::new), None);
    app.layout = Layout::Flat;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(TOUR[0] as f32 / POINTS, TOUR[1] as f32 / POINTS));
    let mut rig = Rig { ctx, frame: eframe::Frame::_new_kittest(), app, screen: Screen::new(TOUR), rect, tick: 0, shot: None, pointer: None, down: false, ripples: vec![], out: out.clone() };
    rig.idle(0.5);
    // an island with a city, at 45° north
    let at = LonLat::new(10.0, 45.0);
    let mut doc = map_core::Document::new("城市测试", 6371.0);
    let island = [LonLat::new(9.0, 44.3), LonLat::new(11.0, 44.3), LonLat::new(11.0, 45.7), LonLat::new(9.0, 45.7)];
    doc = map_core::overlay::apply(&doc, &island, map_core::overlay::DrawIntent::AddLand).expect("land").0;
    let city = doc.add_city(at, "甲城");
    rig.load(doc);
    rig.app.new_street_board(city, at, "甲城");
    rig.idle(0.5);
    let book = rig.app.doc.book.clone().expect("a book");
    assert_ne!(book.current, map_core::world_book::ROOT, "on the street board");
    assert!(book.links.values().any(|l| l.child && l.from == map_core::world_book::Node::Entity(map_core::world_book::ROOT, city.0)), "linked under the city");
    assert_eq!(rig.app.tool, Tool::Urban);
    let r = rig.app.doc.radius();
    let pl = Plane::new(at, r);
    let ll = |x: f64, y: f64| pl.to_ll([x, y]);
    // 400 m across
    let (a, b) = (ll(-200.0, -120.0), ll(200.0, 120.0));
    rig.view(a.lon, a.lat, b.lon, b.lat, false);
    rig.idle(0.3);
    rig.snap("city-00-board");

    // a street of three points, finished with a double click
    rig.app.urban.mode = UrbanMode::Street;
    rig.step(vec![]);
    let pts = [ll(-150.0, -40.3), ll(20.4, -39.6), ll(21.0, 80.2)];
    rig.click(rig.at(pts[0]), 0.3);
    rig.click(rig.at(pts[1]), 0.3);
    rig.double_click(rig.at(pts[2]), 0.3);
    let streets: Vec<_> = rig.app.doc.urban().streets.values().cloned().collect();
    assert_eq!(streets.len(), 1, "one street");
    let m: Vec<[f64; 2]> = streets[0].pts.iter().map(|p| pl.to_m(*p)).collect();
    println!("street points (m): {m:?}");
    assert!(m.len() >= 3);
    for w in m.windows(2).take(2) {
        let len = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        assert!((len - len.round()).abs() < 0.01, "whole metres: {len}");
    }
    // the second side square to the first
    let (u, v) = ([m[1][0] - m[0][0], m[1][1] - m[0][1]], [m[2][0] - m[1][0], m[2][1] - m[1][1]]);
    let cos = (u[0] * v[0] + u[1] * v[1]) / (u[0].hypot(u[1]) * v[0].hypot(v[1]));
    assert!(cos.abs() < 1e-3, "a right angle: {cos}");

    // a building from three clicks beside the street
    rig.app.urban.mode = UrbanMode::Building;
    rig.app.urban.rect = true;
    rig.step(vec![]);
    for q in [ll(-120.0, -20.0), ll(-90.0, -20.0), ll(-90.0, 2.0)] {
        rig.click(rig.at(q), 0.3);
    }
    let houses: Vec<_> = rig.app.doc.urban().buildings.values().cloned().collect();
    assert_eq!(houses.len(), 1, "one building");
    let h: Vec<[f64; 2]> = houses[0].ring.iter().map(|p| pl.to_m(*p)).collect();
    let area = map_core::geom::signed_area(&h).abs();
    println!("building (m): {h:?}, {area:.1} m²");
    assert_eq!(h.len(), 4);
    assert!((area - 30.0 * 22.0).abs() < 25.0, "{area}");
    rig.snap("city-01-street-and-building");

    // a town filled into an outline, previewed, then applied
    rig.app.urban.mode = UrbanMode::Fill;
    rig.step(vec![]);
    let outline = [ll(-180.0, 10.0), ll(-20.0, 15.0), ll(-10.0, 110.0), ll(-170.0, 105.0)];
    for q in outline {
        rig.click(rig.at(q), 0.3);
    }
    rig.click(rig.at(outline[0]), 0.3);
    // laid out in the background
    while rig.app.urban.busy() {
        rig.idle(0.1);
    }
    assert!(rig.app.urban.preview.is_some(), "a preview");
    rig.snap("city-02-preview");
    rig.app.apply_preview();
    rig.idle(0.3);
    let plan = rig.app.doc.urban().clone();
    println!("after the fill: {} streets, {} plots, {} buildings", plan.streets.len(), plan.plots.len(), plan.buildings.len());
    assert!(plan.buildings.len() > 20, "the town's houses");
    // the grid follows the street drawn by hand
    assert!(plan.streets.len() > 2);
    rig.snap("city-03-town");

    // pick the building by hand and remove it
    rig.app.urban.mode = UrbanMode::Select;
    rig.step(vec![]);
    let first = houses[0].ring.iter().fold([0.0, 0.0], |s, p| {
        let q = pl.to_m(*p);
        [s[0] + q[0] / 4.0, s[1] + q[1] / 4.0]
    });
    rig.click(rig.at(pl.to_ll(first)), 0.3);
    assert!(matches!(rig.app.urban.selected, Some(UrbanRef::Building(_))), "{:?}", rig.app.urban.selected);
    rig.snap("city-04-selected");
    let n = rig.app.doc.urban().buildings.len();
    rig.app.delete_urban();
    assert_eq!(rig.app.doc.urban().buildings.len(), n - 1);
    // closer in: a metre or so to a pixel
    let (a, b) = (ll(-60.0, -35.0), ll(60.0, 35.0));
    rig.view(a.lon, a.lat, b.lon, b.lat, false);
    rig.idle(0.3);
    rig.snap("city-05-close");
    println!("pictures in {}", out.display());
    rig.app.on_exit();
    crate::shutdown::finish();
}

/// The lasso driven by hand: settlements over a coast, islands in the sea
/// (and taken back with undo), and a town on the coast closer in; each
/// recognised, previewed and applied through the tool's panel. Checks what
/// was made and writes pictures of it.
///   ATLAS_FILM_OUT=<folder> cargo test --release -p map_app --bin atlas -- --ignored lasso_by_hand --nocapture
#[test]
#[ignore = "manual: needs a graphics device, writes pictures of the lasso"]
fn lasso_by_hand() {
    use crate::view::Tool;
    use map_core::lasso::Kind;
    use map_core::LonLat;
    let out = PathBuf::from(std::env::var_os("ATLAS_FILM_OUT").expect("set ATLAS_FILM_OUT to a folder"));
    std::fs::create_dir_all(&out).expect("the folder");
    let dir = tempfile::tempdir().expect("a folder");
    let prefs_file = dir.path().join("prefs.json");
    let prefs = map_io::prefs::Prefs { cache_directory: Some(dir.path().into()), autosave_on: false, welcome: false, ui_scale: POINTS, ..Default::default() };
    map_io::prefs::save(&prefs_file, &prefs).expect("preferences");
    unsafe { std::env::set_var("ATLAS_PREFS", &prefs_file) };
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = App::new(&cc, map_io::png::find_system_font().map(Arc::new), None);
    app.layout = Layout::Flat;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(TOUR[0] as f32 / POINTS, TOUR[1] as f32 / POINTS));
    let mut rig = Rig { ctx, frame: eframe::Frame::_new_kittest(), app, screen: Screen::new(TOUR), rect, tick: 0, shot: None, pointer: None, down: false, ripples: vec![], out: out.clone() };
    rig.idle(0.5);
    // a land 6° across with a river, at 30° north
    let mut doc = map_core::Document::new("圈选测试", 6371.0);
    let land = [LonLat::new(-3.0, 27.0), LonLat::new(3.0, 27.0), LonLat::new(3.0, 33.0), LonLat::new(-3.0, 33.0)];
    doc = map_core::overlay::apply(&doc, &land, map_core::overlay::DrawIntent::AddLand).expect("land").0;
    let river = map_core::doc::LineId(doc.topo.alloc());
    let pts = vec![LonLat::new(-2.0, 32.0), LonLat::new(-1.0, 30.5), LonLat::new(0.5, 29.5), LonLat::new(2.99, 29.0)];
    doc.rivers.insert(river, map_core::doc::LineFeature { name: "长河".into(), pts, route: None, legend: String::new(), show_name: false, hidden: false });
    rig.load(doc);
    rig.view(-5.0, 25.0, 13.0, 35.0, false);
    rig.app.set_tool(Tool::Lasso);
    rig.idle(0.3);
    rig.snap("lasso-00-land");
    let circle = |rig: &mut Rig, pts: &[LonLat]| {
        for q in pts {
            rig.click(rig.at(*q), 0.3);
        }
        rig.click(rig.at(pts[0]), 0.3);
        rig.idle(0.3);
        // the preview is made in the background
        while rig.app.lasso.busy() {
            rig.idle(0.1);
        }
    };

    // over the east coast: settlements, joined by roads
    circle(&mut rig, &[LonLat::new(-1.0, 28.0), LonLat::new(5.0, 28.0), LonLat::new(5.0, 32.0), LonLat::new(-1.0, 32.0)]);
    let c = rig.app.lasso.circled.as_ref().expect("recognised");
    println!("coast: land {:.2}, suggestions {:?}", c.survey.land, c.survey.suggestions);
    assert_eq!(c.kind, Kind::Settlements);
    let made = c.shown.as_ref().expect("a preview").report.cities.len();
    rig.snap("lasso-01-settlements-preview");
    let (cities0, roads0) = (rig.app.doc.entities.len(), rig.app.doc.rivers.len());
    rig.app.apply_lasso();
    rig.idle(0.3);
    assert_eq!(rig.app.doc.entities.len(), cities0 + made);
    assert!(rig.app.doc.rivers.len() > roads0, "roads");
    let f = rig.app.doc.field_by_key("population").expect("a population field");
    let people: f64 = rig.app.doc.entities.keys().filter_map(|e| rig.app.doc.raw_value(*e, f)).filter_map(|v| v.as_num()).sum();
    println!("settlements: {made} towns, {people:.0} town dwellers");
    rig.snap("lasso-02-settlements");

    // in the sea: islands, then undone
    circle(&mut rig, &[LonLat::new(5.5, 26.5), LonLat::new(12.0, 26.5), LonLat::new(12.0, 33.5), LonLat::new(5.5, 33.5)]);
    let c = rig.app.lasso.circled.as_ref().expect("recognised");
    assert_eq!(c.kind, Kind::Islands);
    let s = c.shown.as_ref().expect("a preview");
    println!("islands: {}", s.report.summary());
    rig.snap("lasso-03-islands-preview");
    let faces = rig.app.doc.topo.faces.len();
    rig.app.apply_lasso();
    rig.idle(0.3);
    assert!(rig.app.doc.topo.faces.len() > faces, "new land");
    rig.snap("lasso-04-islands");
    rig.app.undo();
    rig.idle(0.2);
    assert_eq!(rig.app.doc.topo.faces.len(), faces, "taken back in one step");

    // closer in, a town across the coast
    let at = LonLat::new(3.0, 30.6);
    rig.view(at.lon - 0.03, at.lat - 0.02, at.lon + 0.03, at.lat + 0.02, false);
    rig.idle(0.3);
    let d = 0.008;
    circle(&mut rig, &[LonLat::new(at.lon - d, at.lat - d), LonLat::new(at.lon + d, at.lat - d), LonLat::new(at.lon + d, at.lat + d), LonLat::new(at.lon - d, at.lat + d)]);
    let c = rig.app.lasso.circled.as_ref().expect("recognised");
    println!("town: land {:.2}, {:.1} km², suggestions {:?}", c.survey.land, c.survey.area_km2, c.survey.suggestions);
    assert_eq!(c.kind, Kind::Town);
    rig.snap("lasso-05-town-preview");
    rig.app.apply_lasso();
    rig.idle(0.3);
    let plan = rig.app.doc.urban().clone();
    println!("town: {} streets, {} buildings", plan.streets.len(), plan.buildings.len());
    assert!(plan.buildings.len() > 20);
    assert!(plan.buildings.values().all(|b| b.ring.iter().all(|p| p.lon < 3.0 + 1e-6)), "on the land");
    rig.snap("lasso-06-town");
    println!("pictures in {}", out.display());
    rig.app.on_exit();
    crate::shutdown::finish();
}

/// The sketch brush driven by hand in the studio, from a blank map: land
/// from a loop in the sea, a country from a loop on it, its capital from a
/// click, a river from a line to the coast and a new country from a line
/// across it. Checks what each stroke became and writes pictures of it.
///   ATLAS_FILM_OUT=<folder> cargo test --release -p map_app --bin atlas -- --ignored sketch_by_hand --nocapture
#[test]
#[ignore = "manual: needs a graphics device, writes pictures of the sketch brush"]
fn sketch_by_hand() {
    use crate::view::Tool;
    use map_core::sketch::Intent;
    use map_core::LonLat;
    let out = PathBuf::from(std::env::var_os("ATLAS_FILM_OUT").expect("set ATLAS_FILM_OUT to a folder"));
    std::fs::create_dir_all(&out).expect("the folder");
    let dir = tempfile::tempdir().expect("a folder");
    let prefs_file = dir.path().join("prefs.json");
    let prefs = map_io::prefs::Prefs { cache_directory: Some(dir.path().into()), autosave_on: false, welcome: false, ui_scale: POINTS, ..Default::default() };
    map_io::prefs::save(&prefs_file, &prefs).expect("preferences");
    unsafe { std::env::set_var("ATLAS_PREFS", &prefs_file) };
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = App::new(&cc, map_io::png::find_system_font().map(Arc::new), None);
    app.layout = Layout::Flat;
    app.studio.foreground = true;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(TOUR[0] as f32 / POINTS, TOUR[1] as f32 / POINTS));
    let mut rig = Rig { ctx, frame: eframe::Frame::_new_kittest(), app, screen: Screen::new(TOUR), rect, tick: 0, shot: None, pointer: None, down: false, ripples: vec![], out: out.clone() };
    rig.idle(0.5);
    rig.load(map_core::Document::new("速写", 6371.0));
    rig.view(-40.0, -25.0, 60.0, 45.0, false);
    rig.idle(0.3);
    rig.snap("sketch-00-blank");
    rig.app.set_tool(Tool::Sketch);
    rig.idle(0.3);
    let ring = |x: f64, y: f64, rx: f64, ry: f64, wobble: f64| -> Vec<LonLat> {
        (0..=40).map(|k| {
            let a = k as f64 / 40.0 * std::f64::consts::TAU;
            let w = 1.0 + wobble * (3.0 * a).sin();
            LonLat::new(x + rx * w * a.cos(), y + ry * w * a.sin())
        }).collect()
    };
    // a stroke by hand; a picture halfway when asked
    let stroke = |rig: &mut Rig, pts: &[LonLat], halfway: Option<&str>| {
        let path: Vec<egui::Pos2> = pts.iter().map(|q| rig.at(*q)).collect();
        rig.move_to(path[0], 0.4);
        rig.button(true);
        for (i, p) in path.iter().enumerate().skip(1) {
            for k in 1..=3 {
                let q = path[i - 1] + (*p - path[i - 1]) * (k as f32 / 3.0);
                rig.pointer = Some(q);
                rig.step(vec![egui::Event::PointerMoved(q)]);
            }
            if let (Some(name), true) = (halfway, i == path.len() - 3) {
                rig.snap(name);
            }
        }
        rig.button(false);
        rig.idle(0.2);
        while rig.app.sketch.busy() {
            rig.idle(0.1);
        }
        rig.idle(0.3);
    };
    let tap = |rig: &mut Rig, at: LonLat| {
        rig.click(rig.at(at), 0.4);
        while rig.app.sketch.busy() {
            rig.idle(0.1);
        }
        rig.idle(0.3);
    };

    // a loop in the empty sea: land
    stroke(&mut rig, &ring(10.0, 10.0, 22.0, 15.0, 0.08), Some("sketch-01-drawing-a-loop"));
    assert_eq!(rig.app.sketch.made(), Some(Intent::Land), "{}", rig.app.status);
    rig.snap("sketch-02-land");
    // a loop on it: a country
    stroke(&mut rig, &ring(4.0, 12.0, 11.0, 8.0, 0.1), None);
    assert_eq!(rig.app.sketch.made(), Some(Intent::Country), "{}", rig.app.status);
    let country = rig.app.selected.expect("the country");
    rig.snap("sketch-03-country");
    // a click in it: its capital
    tap(&mut rig, LonLat::new(2.0, 12.0));
    assert_eq!(rig.app.sketch.made(), Some(Intent::City), "{}", rig.app.status);
    assert!(rig.app.doc.entities[&country].capital.is_some());
    // from inland to the sea: a river
    let river: Vec<LonLat> = (0..=12).map(|k| {
        let t = k as f64 / 12.0;
        LonLat::new(14.0 + 22.0 * t, 16.0 - 9.0 * t + 2.0 * (t * 9.0).sin())
    }).collect();
    stroke(&mut rig, &river, Some("sketch-04-drawing-a-line"));
    assert_eq!(rig.app.sketch.made(), Some(Intent::River), "{}", rig.app.status);
    rig.snap("sketch-05-river");
    // across the country, sea to sea: a new border
    let cut: Vec<LonLat> = (0..=10).map(|k| LonLat::new(8.5 + 0.6 * (k as f64).sin(), -8.0 + 36.0 * k as f64 / 10.0)).collect();
    stroke(&mut rig, &cut, None);
    assert!(matches!(rig.app.sketch.made(), Some(Intent::Border(c)) if c == country), "{}", rig.app.status);
    rig.snap("sketch-06-border");
    rig.app.doc.topo.validate().expect("a valid map");
    println!("{} steps; pictures in {}", rig.app.history.len(), out.display());
    rig.app.on_exit();
    crate::shutdown::finish();
}

/// A drawn map given its geography: the window, the heights and rivers
/// made in the background, the map as a physical map in height tints and
/// natural colours, close up and on the globe.
#[test]
#[ignore = "manual: writes pictures of the interface (set ATLAS_FILM_OUT)"]
fn geography_for_a_drawn_map() {
    use map_core::relief::ReliefMode;
    let out = PathBuf::from(std::env::var_os("ATLAS_FILM_OUT").expect("set ATLAS_FILM_OUT to a folder"));
    std::fs::create_dir_all(&out).expect("the folder");
    let dir = tempfile::tempdir().expect("a folder");
    let prefs_file = dir.path().join("prefs.json");
    let prefs = map_io::prefs::Prefs { cache_directory: Some(dir.path().into()), autosave_on: false, welcome: false, ui_scale: POINTS, ..Default::default() };
    map_io::prefs::save(&prefs_file, &prefs).expect("preferences");
    unsafe { std::env::set_var("ATLAS_PREFS", &prefs_file) };
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = App::new(&cc, map_io::png::find_system_font().map(Arc::new), None);
    app.layout = Layout::Flat;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(TOUR[0] as f32 / POINTS, TOUR[1] as f32 / POINTS));
    let mut rig = Rig { ctx, frame: eframe::Frame::_new_kittest(), app, screen: Screen::new(TOUR), rect, tick: 0, shot: None, pointer: None, down: false, ripples: vec![], out: out.clone() };
    rig.idle(0.5);
    let mut doc = map_core::sample::demo_world();
    doc.terrain = None;
    doc.climate = None;
    rig.load(doc);
    rig.view(-130.0, -55.0, 130.0, 70.0, false);
    rig.idle(0.3);
    rig.snap("geo-00-drawn");
    rig.app.run(crate::actions::Act::Geography);
    rig.idle(0.4);
    rig.snap("geo-01-window");
    rig.app.geography.spec_mut().rivers = 6;
    rig.app.geography_start();
    while rig.app.geography.busy() {
        rig.idle(0.2);
    }
    assert!(rig.app.doc.terrain.is_some(), "{}", rig.app.status);
    let wait = |rig: &mut Rig, mode: ReliefMode| {
        for _ in 0..300 {
            if rig.app.geography.relief_shown(&rig.app.doc) == Some(mode) {
                break;
            }
            rig.idle(0.1);
        }
        assert_eq!(rig.app.geography.relief_shown(&rig.app.doc), Some(mode));
        rig.idle(0.3);
    };
    wait(&mut rig, ReliefMode::Hypsometric);
    rig.snap("geo-02-height-tints");
    rig.app.doc.style.relief.mode = ReliefMode::Natural;
    wait(&mut rig, ReliefMode::Natural);
    rig.snap("geo-03-natural-colours");
    rig.app.geography.open = false;
    rig.view(-100.0, -40.0, -10.0, 45.0, true);
    rig.idle(0.6);
    rig.snap("geo-04-close");
    rig.app.doc.style.relief.mode = ReliefMode::Climate;
    wait(&mut rig, ReliefMode::Climate);
    rig.app.layout = Layout::Globe;
    rig.idle(0.8);
    rig.snap("geo-05-globe-climate");
    println!("{}; pictures in {}", rig.app.status, out.display());
    rig.app.on_exit();
    crate::shutdown::finish();
}

/// The plug-in manager: the examples installed, checked and shown with
/// their risk, a program asking to be allowed, a draft previewed.
#[test]
#[ignore = "manual: writes pictures of the interface (set ATLAS_FILM_OUT)"]
fn plugin_manager() {
    let out = PathBuf::from(std::env::var_os("ATLAS_FILM_OUT").expect("set ATLAS_FILM_OUT to a folder"));
    std::fs::create_dir_all(&out).expect("the folder");
    let dir = tempfile::tempdir().expect("a folder");
    let prefs_file = dir.path().join("prefs.json");
    let prefs = map_io::prefs::Prefs { cache_directory: Some(dir.path().into()), autosave_on: false, welcome: false, ui_scale: POINTS, ..Default::default() };
    map_io::prefs::save(&prefs_file, &prefs).expect("preferences");
    unsafe { std::env::set_var("ATLAS_PREFS", &prefs_file) };
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = App::new(&cc, map_io::png::find_system_font().map(Arc::new), None);
    app.layout = Layout::Flat;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(TOUR[0] as f32 / POINTS, TOUR[1] as f32 / POINTS));
    let mut rig = Rig { ctx, frame: eframe::Frame::_new_kittest(), app, screen: Screen::new(TOUR), rect, tick: 0, shot: None, pointer: None, down: false, ripples: vec![], out: out.clone() };
    rig.idle(0.5);
    rig.load(map_core::sample::demo_world());
    rig.idle(0.3);
    crate::plugin_ui::film_install(&mut rig.app, &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples"));
    for _ in 0..50 {
        rig.idle(0.1);
    }
    rig.app.run(crate::actions::Act::Plugins);
    crate::plugin_ui::film_select(&mut rig.app, "example.capitals");
    rig.idle(0.5);
    rig.snap("plugins-01-manager");
    crate::plugin_ui::film_select(&mut rig.app, "example.physical-map");
    rig.app.plugin_invoke("example.physical-map", "make");
    for _ in 0..100 {
        rig.idle(0.1);
        if crate::plugin_ui::film_done(&rig.app) {
            break;
        }
    }
    rig.idle(0.4);
    rig.snap("plugins-02-draft");
    rig.app.plugin_invoke("example.capitals", "fill");
    rig.idle(0.4);
    rig.snap("plugins-03-allow");
    rig.app.palette = Some(crate::actions::Palette { query: "插件".into(), at: 0, focus: true });
    rig.idle(0.4);
    rig.snap("plugins-04-palette");
    println!("{}; pictures in {}", rig.app.status, out.display());
    rig.app.on_exit();
    crate::shutdown::finish();
}
