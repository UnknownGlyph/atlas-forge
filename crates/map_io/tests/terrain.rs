//! A generated world's terrain in files: kept when saved and read back,
//! and its hill shading over the land in PNG, SVG and PDF exports (none
//! when turned off, none for worlds without terrain).

use map_core::worldgen::{generate, WorldSpec};
use map_io::scene::{build_scene, ExportOptions};

fn world() -> map_core::Document {
    generate(&WorldSpec { seed: 2, countries: 8, rivers: 4, ..WorldSpec::default() }).unwrap().0
}

fn opts() -> ExportOptions {
    ExportOptions { width: 640, height: 340, ..Default::default() }
}

#[test]
fn terrain_is_saved_and_read_back() {
    let d = world();
    let back = map_io::project::from_bytes(&map_io::project::to_bytes(&d).unwrap()).unwrap();
    assert_eq!(back.terrain.as_deref(), d.terrain.as_deref());
    assert!(back.terrain.is_some());
    // a world without terrain stays without
    let demo = map_core::sample::demo_world();
    assert!(map_io::project::from_bytes(&map_io::project::to_bytes(&demo).unwrap()).unwrap().terrain.is_none());
}

#[test]
fn hill_shading_in_every_picture() {
    let d = world();
    let s = build_scene(&d, &map_core::theme::evaluate(&d), &opts());
    let shade = s.shade.as_ref().expect("hill shading");
    assert_eq!(shade.len(), 640 * 340 * 4);
    assert!(shade.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count() > 1000, "shading on the land");
    // turned off: none, and the PNG differs
    let mut flat = d.clone();
    flat.style.hillshade = 0.0;
    let f = build_scene(&flat, &map_core::theme::evaluate(&flat), &opts());
    assert!(f.shade.is_none());
    assert_ne!(map_io::png::render(&s, None).unwrap().data(), map_io::png::render(&f, None).unwrap().data());
    // SVG: an embedded picture
    let svg = map_io::svg::render(&s);
    assert!(svg.contains(r#"<image id="hill-shading""#) && svg.contains("data:image/png;base64,iVBORw0KGgo"));
    assert!(!map_io::svg::render(&f).contains("hill-shading"));
    // PDF: an image with its own alpha
    let pdf = map_io::pdf::render(&s, None);
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/XObject << /Shade 6 0 R >>") && text.contains("/Subtype /Image") && text.contains("/SMask 7 0 R"));
    // no terrain: nothing of it anywhere
    let demo = map_core::sample::demo_world();
    assert!(build_scene(&demo, &map_core::theme::evaluate(&demo), &opts()).shade.is_none());
}

/// A map given its geography after it was drawn, shown as a physical map:
/// the sea's depths under the land, the land's tints over the countries,
/// the key a height scale, in every kind of file.
#[test]
fn a_physical_map_in_every_picture() {
    let demo = map_core::sample::demo_world();
    let spec = map_core::geogen::GeoSpec { per_degree: 1, climate: false, ..Default::default() };
    let (mut d, _) = map_core::geogen::generate(&demo, &spec).unwrap();
    d.style.relief.mode = map_core::relief::ReliefMode::Hypsometric;
    let o = ExportOptions { legend: true, ..opts() };
    let s = build_scene(&d, &map_core::theme::evaluate(&d), &o);
    let under = s.under.as_ref().expect("the sea's depths");
    assert!(under.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).count() > 640 * 340 / 3);
    assert!(s.shade.as_ref().unwrap().as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count() > 500, "the land's tints");
    let (title, items) = s.legend.as_ref().expect("a key");
    assert_eq!(title, "海拔");
    assert!(items.len() >= 6 && items[0].0.starts_with("0–"), "{:?}", items.iter().map(|i| &i.0).collect::<Vec<_>>());
    // the countries' colours give way to the lowlands' under the tints
    let plain = map_core::theme::evaluate(&demo);
    let tinted = map_core::theme::evaluate(&d);
    let e = *plain.entity_colors.keys().next().unwrap();
    assert_ne!(plain.entity_colors[&e], tinted.entity_colors[&e]);
    // PNG, SVG and PDF all carry the sea's picture
    assert!(map_io::png::render(&s, None).is_ok());
    assert!(map_io::svg::render(&s).contains(r#"<image id="sea-depths""#));
    let pdf = map_io::pdf::render(&s, None);
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/XObject << /Shade 6 0 R /Under 8 0 R >>") && text.contains("/SMask 9 0 R"), "{}", text.lines().filter(|l| l.contains("XObject") || l.contains(" Do ")).collect::<Vec<_>>().join("\n"));
    // turned off: a political map again
    d.style.relief.mode = map_core::relief::ReliefMode::None;
    let back = build_scene(&d, &map_core::theme::evaluate(&d), &o);
    assert!(back.under.is_none());
}

/// Pictures of the sample world given its geography, in each colouring
/// (run by hand: `ATLAS_GEO_OUT=<folder> cargo test -p map_io --test terrain -- --ignored`).
#[test]
#[ignore = "manual: writes pictures to look at"]
fn pictures_of_a_physical_map() {
    let Some(out) = std::env::var_os("ATLAS_GEO_OUT") else { return };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let demo = map_core::sample::demo_world();
    let spec = map_core::geogen::GeoSpec { rivers: 6, ..Default::default() };
    let (mut d, report) = map_core::geogen::generate(&demo, &spec).unwrap();
    println!("{}", report.summary());
    let t = d.terrain.clone().unwrap();
    for r in d.rivers.values().filter(|r| report.rivers_added.contains(&r.name)) {
        let (a, b) = (r.pts[0], r.pts[r.pts.len() - 1]);
        println!("{}: {:?} {:.0} m → {:?} {:.0} m, {} points", r.name, a, t.at(a.lon, a.lat), b, t.at(b.lon, b.lat), r.pts.len());
    }
    for mode in [map_core::relief::ReliefMode::Hypsometric, map_core::relief::ReliefMode::Natural, map_core::relief::ReliefMode::Climate] {
        d.style.relief.mode = mode;
        let o = ExportOptions { width: 1800, height: 1000, legend: true, ..Default::default() };
        let s = build_scene(&d, &map_core::theme::evaluate(&d), &o);
        let png = map_io::png::render(&s, None).unwrap();
        png.save_png(out.join(format!("geo-{}.png", mode.key()))).unwrap();
    }
    // a closer look at one continent, the rivers added drawn red
    d.style.relief.mode = map_core::relief::ReliefMode::Hypsometric;
    let base = ExportOptions::default();
    let (a, b) = (base.projection.forward_deg(-105.0, -45.0), base.projection.forward_deg(-5.0, 45.0));
    let o = ExportOptions { width: 1400, height: 1200, bounds: Some([a[0], a[1], b[0], b[1]]), ..base };
    let s = build_scene(&d, &map_core::theme::evaluate(&d), &o);
    map_io::png::render(&s, None).unwrap().save_png(out.join("geo-close.png")).unwrap();
    for r in d.rivers.values() {
        println!("river {} ({} points, route {})", r.name, r.pts.len(), r.route.is_some());
    }
}
