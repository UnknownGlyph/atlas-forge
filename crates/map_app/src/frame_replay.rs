//! Replays the desktop UI and tessellates its shapes without waiting for a display.
//! Set ATLAS_BENCH_WORLD to a project and ATLAS_PREFS to isolated preferences.
use crate::app::{App, Layout};
use eframe::{egui, App as _};
use std::{path::PathBuf, sync::Arc, time::Instant};

#[test]
fn switching_boards_and_tools_discards_old_drag_targets() {
    use map_core::{doc::{LineFeature, LineId}, world_book::{WorldBook, ROOT}, Document, EntityId, LonLat};
    // App startup installs process-wide localization and crash handling.
    // Run this case with its own process and preferences.
    const CHILD: &str = "ATLAS_TEST_BOARD_GESTURES";
    if std::env::var_os(CHILD).is_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        let prefs = map_io::prefs::Prefs {cache_directory: Some(dir.path().into()), autosave_on:false, welcome:false, ..Default::default()};
        map_io::prefs::save(&path, &prefs).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "frame_replay::switching_boards_and_tools_discards_old_drag_targets", "--nocapture"])
            .env(CHILD, "1").env("ATLAS_PREFS", path).env_remove("ATLAS_PERF_LOG")
            .output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        return;
    }
    let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
    let mut app = App::new(&cc, None, None);
    let make_board = |name: &str| {
        let mut doc = Document::default();
        let id = LineId(doc.topo.alloc());
        doc.rivers.insert(id, LineFeature { name: name.into(), pts: vec![LonLat::new(0.0, 0.0), LonLat::new(1.0, 1.0)],
            legend: String::new(), route: None, show_name: false, hidden: false });
        (doc, id)
    };
    let (parent, river) = make_board("parent river");
    let (child, child_river) = make_board("child river");
    assert_eq!(river, child_river);
    app.doc = parent;
    let board = WorldBook::edit(&mut app.doc).add_map(child);
    app.gestures.city = Some(EntityId(1));
    app.begin_pending("move city");
    app.doc.add_event("finished edit", 5, None);
    app.pending.as_mut().unwrap().changed = true;
    app.set_tool(crate::view::Tool::River);
    assert!(app.gestures.city.is_none() && app.history.can_undo());

    app.gestures.river_point = Some((river, 0));
    app.gestures.brush_stroke.push(egui::Pos2::ZERO);
    app.ann_path = Some((LineId(1), vec![LonLat::new(0.0, 0.0)]));
    app.measure_pts.push(LonLat::new(1.0, 1.0));
    app.pixel_tools.open = true;
    app.pixel_tools.placing = true;
    app.enter_book_map(board, None, true).unwrap();
    assert!(app.gestures.river_point.is_none() && app.gestures.brush_stroke.is_empty());
    assert!(app.ann_path.is_none() && app.measure_pts.is_empty());
    assert!(!app.pixel_tools.open && !app.pixel_tools.placing);
    assert_eq!(app.doc.rivers[&child_river].name, "child river");
    app.gestures.brush_stroke.push(egui::Pos2::ZERO);
    let mut frame = eframe::Frame::_new_kittest();
    let escape = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true,
        repeat: false, modifiers: egui::Modifiers::NONE };
    let _ = cc.egui_ctx.run_ui(egui::RawInput { events: vec![escape], ..Default::default() }, |ui| app.ui(ui, &mut frame));
    assert!(app.gestures.brush_stroke.is_empty());
    app.enter_book_map(ROOT, None, true).unwrap();
    assert!(app.doc.events.iter().any(|event| event.name == "finished edit"));
    app.on_exit();
    crate::shutdown::finish();
}

/// The zoom on the real interface, driven frame by frame with turns of a
/// mouse wheel: even, about the point under the cursor, and with no name
/// coming or going in one frame.
#[test]
fn zooming_is_smooth_on_the_interface() {
    const CHILD: &str = "ATLAS_TEST_SMOOTH_ZOOM";
    if std::env::var_os(CHILD).is_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        let prefs = map_io::prefs::Prefs {cache_directory: Some(dir.path().into()), autosave_on:false, welcome:false, ..Default::default()};
        map_io::prefs::save(&path, &prefs).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "frame_replay::zooming_is_smooth_on_the_interface", "--nocapture"])
            .env(CHILD, "1").env("ATLAS_PREFS", path).env_remove("ATLAS_PERF_LOG")
            .output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        return;
    }
    use map_core::geom::LonLat;
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut frame = eframe::Frame::_new_kittest();
    let mut app = App::new(&cc, map_io::png::find_system_font().map(Arc::new), None);
    app.layout = Layout::Flat;
    app.doc = map_core::testworld::history_world(&map_core::testworld::TestWorldSpec { nx: 6, ny: 4, events: 10, ..Default::default() }).0;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500.0, 900.0));
    let mut tick = 0u32;
    let mut step = |app: &mut App, events: Vec<egui::Event>| {
        let input = egui::RawInput { screen_rect: Some(rect), time: Some(f64::from(tick) / 60.0), max_texture_side: Some(8192), events, ..Default::default() };
        tick += 1;
        let _ = ctx.run_ui(input, |ui| app.ui(ui, &mut frame));
    };
    for _ in 0..60 {
        step(&mut app, vec![]);
    }
    // the cursor off the middle of the map, on land
    let view = app.last_flat_rect;
    let cursor = view.center() + egui::vec2(-120.0, 45.0);
    step(&mut app, vec![egui::Event::PointerMoved(cursor)]);
    let offset = { let o = cursor - view.center(); [f64::from(o.x), f64::from(o.y)] };
    let at = app.cam2d.screen_to_lonlat(offset).expect("over the map");
    let before = app.cam2d.zoom;
    let wheel = |lines: f32| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, lines), phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel, modifiers: egui::Modifiers::NONE,
    };
    // how the names move: the largest change of one in a frame, and the
    // frames with some on their way
    struct Names {
        seen: std::collections::HashMap<crate::label_fade::Name, f32>,
        pop: f32,
        fading: usize,
    }
    impl Names {
        fn watch(&mut self, app: &App) {
            let next = app.label_fades.borrow().opacities(0);
            let gone = self.seen.iter().filter(|(n, _)| !next.contains_key(n)).map(|(_, o)| *o);
            let moved = next.iter().map(|(n, o)| (o - self.seen.get(n).copied().unwrap_or(0.0)).abs());
            self.pop = gone.chain(moved).fold(self.pop, f32::max);
            self.fading += usize::from(next.values().any(|o| (0.02..0.98).contains(o)));
            self.seen = next;
        }
    }
    let mut names = Names { seen: app.label_fades.borrow().opacities(0), pop: 0.0, fading: 0 };
    // in: a notch every fifth frame for a quarter second, then left alone
    let (mut zooms, mut fastest, mut drift) = (vec![before], 0.0f64, 0.0f64);
    for i in 0..150 {
        let events = if i < 15 && i % 5 == 0 { vec![wheel(1.0)] } else { vec![] };
        step(&mut app, events);
        let zoom = app.cam2d.zoom;
        fastest = fastest.max((zoom / zooms.last().unwrap()).ln().abs());
        assert!(zoom >= *zooms.last().unwrap() - 1e-9, "frame {i} went back");
        zooms.push(zoom);
        let now = app.cam2d.screen_to_lonlat(offset).expect("still over the map");
        drift = drift.max(map_core::geom::geo_dist_deg(LonLat::new(at.lon, at.lat), now) * app.cam2d.zoom * std::f64::consts::PI / 180.0);
        names.watch(&app);
    }
    let total = app.cam2d.zoom / before;
    let (in_pop, in_fading) = (names.pop, names.fading);
    // (three notches of 40 points)
    assert!((total - (120.0f64 * 0.004).exp()).abs() < 0.01, "{total}");
    assert!(fastest < 0.06, "one frame zoomed by {fastest}");
    assert!(drift < 0.6, "the point under the cursor moved {drift} px");
    assert!(app.label_fades.borrow().opacities(0).len() > 8 && in_fading > 5);
    // out again, quickly, past where it began
    for i in 0..120 {
        step(&mut app, if i < 8 { vec![wheel(-1.0)] } else { vec![] });
        names.watch(&app);
    }
    // and moved along: names enter at one edge and leave at the other
    for _ in 0..90 {
        app.cam2d.pan_px([3.5, -1.0]);
        step(&mut app, vec![]);
        names.watch(&app);
    }
    let (pop, fading) = (names.pop, names.fading);
    println!("zoom x{total:.3}, fastest frame {:.2} %, anchor drift {drift:.4} px, largest change of a name {in_pop:.3} going in and {pop:.3} in all, frames with names fading {fading}", (fastest.exp() - 1.0) * 100.0);
    assert!(pop <= 0.14, "a name changed by {pop} in one frame");
    for _ in 0..60 {
        step(&mut app, vec![]);
    }
    assert!(!app.label_fades.borrow().moving(), "everything settles");
    app.on_exit();
    crate::shutdown::finish();
}

#[test]
#[ignore = "manual desktop frame timing with an external project"]
fn desktop_pan_and_rotate() {
    let world = PathBuf::from(std::env::var_os("ATLAS_BENCH_WORLD").expect("set ATLAS_BENCH_WORLD"));
    let prefs = PathBuf::from(std::env::var_os("ATLAS_PREFS").expect("set isolated ATLAS_PREFS"));
    let settings = map_io::prefs::load(&prefs);
    assert!(settings.cache_directory.is_some() && !settings.autosave_on, "use a private cache and disable autosave");
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut frame = eframe::Frame::_new_kittest();
    let mut app = App::new(&cc, map_io::png::find_system_font().map(Arc::new), Some(world));
    assert!(app.path.is_some(), "project did not load");
    app.layout = Layout::Split;
    app.set_status("", false);
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500.0, 900.0));
    let mut times = Vec::new();
    let mut counts = (0, 0);
    for i in 0..108 {
        if i >= 12 {
            app.cam2d.pan_px([2.5, 0.2]);
            app.globe.center_lon += 0.75;
        }
        let input = egui::RawInput { screen_rect: Some(rect), time: Some(i as f64 / 60.0), max_texture_side: Some(8192), ..Default::default() };
        let start = Instant::now();
        let output = ctx.run_ui(input, |ui| app.ui(ui, &mut frame));
        let meshes = ctx.tessellate(output.shapes, output.pixels_per_point);
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        if i >= 12 {
            times.push(elapsed);
            for item in meshes {
                if let egui::epaint::Primitive::Mesh(mesh) = item.primitive {
                    counts.0 += mesh.vertices.len();
                    counts.1 += mesh.indices.len();
                }
            }
        }
    }
    times.sort_by(f64::total_cmp);
    println!("desktop CPU ({} frames) median {:.3} ms, p95 {:.3} ms; vertices {}, indices {}", times.len(), times[times.len() / 2], times[times.len() * 95 / 100], counts.0, counts.1);
    app.on_exit();
    crate::shutdown::finish();
}
