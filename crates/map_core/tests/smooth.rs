//! Smooth borders: what the wizard makes is drawn as curves; an edit that
//! cuts a smooth border keeps both pieces smooth, while a line drawn point
//! by point stays straight, unless it was asked to be natural.

use map_core::geom::LonLat;
use map_core::overlay::{self, DrawIntent};
use map_core::worldgen::{generate, WorldSpec};
use map_core::Document;

fn world() -> Document {
    generate(&WorldSpec { seed: 5, countries: 10, rivers: 6, ..WorldSpec::default() }).unwrap().0
}

/// A square of `half` degrees around the middle of the largest country.
fn square_in_a_country(d: &Document, half: f64) -> (Vec<LonLat>, map_core::EntityId) {
    let area = |e: map_core::EntityId| d.faces_of_tree(e).iter().map(|f| d.topo.face_area(*f, d.radius())).sum::<f64>();
    let c = *d.countries().iter().max_by(|a, b| area(**a).total_cmp(&area(**b))).unwrap();
    let (at, _) = d.label_anchor(c).unwrap();
    let ring = vec![
        LonLat::new(at.lon - half, at.lat - half),
        LonLat::new(at.lon + half, at.lat - half),
        LonLat::new(at.lon + half, at.lat + half),
        LonLat::new(at.lon - half, at.lat + half),
    ];
    (ring, c)
}

#[test]
fn the_wizard_draws_every_border_and_river_as_a_curve() {
    let d = world();
    assert!(d.topo.edges.values().all(|e| e.smooth));
    assert!(!d.rivers.is_empty());
    assert!(d.rivers.keys().all(|id| d.curves.contains_key(id)), "rivers are curves");
    // a curve drawn finer has more points, and keeps the points it has
    let e = d.topo.edges.values().max_by_key(|e| e.pts.len()).unwrap();
    let coarse = d.topo.edge_display(e, 1e-2, None);
    let fine = d.topo.edge_display(e, 1e-4, None);
    assert!(fine.len() > coarse.len() && coarse.len() >= e.pts.len() + 2);
}

#[test]
fn a_cut_keeps_smooth_borders_smooth_and_drawn_lines_straight() {
    let d = world();
    // a new country of a square cut out of the largest one
    let (ring, _) = square_in_a_country(&d, 4.0);
    let mut n = d.clone();
    let x = n.add_entity(map_core::EntityKind::Country, "新国");
    let (n, _) = overlay::apply(&n, &ring, DrawIntent::Take(x)).unwrap();
    n.topo.validate().unwrap();
    let on_square = |p: LonLat| ring.iter().zip(ring.iter().cycle().skip(1)).any(|(a, b)| {
        let (dx, dy) = (b.lon - a.lon, b.lat - a.lat);
        let t = (((p.lon - a.lon) * dx + (p.lat - a.lat) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (p.lon - a.lon - dx * t).hypot(p.lat - a.lat - dy * t) < 1e-6
    });
    let (mut straight, mut smooth) = (0, 0);
    for e in n.topo.edges.values() {
        let full = n.topo.edge_full(e);
        if full.iter().all(|p| on_square(*p)) {
            assert!(!e.smooth, "the square's sides are drawn straight");
            straight += 1;
        } else if full.iter().all(|p| !on_square(*p)) || full.len() > 4 {
            assert!(e.smooth, "the old borders stay smooth: {full:?}");
            smooth += 1;
        }
    }
    assert!(straight >= 1 && smooth > 10, "{straight} {smooth}");
    // the same square asked to be natural is smooth
    let mut m = d.clone();
    let y = m.add_entity(map_core::EntityKind::Country, "自然国");
    let (m, _) = overlay::apply_smooth(&m, &ring, &[], DrawIntent::Take(y), &ring).unwrap();
    let sides: Vec<_> = m.topo.edges.values().filter(|e| m.topo.edge_full(e).iter().all(|p| on_square(*p))).collect();
    assert!(!sides.is_empty() && sides.iter().all(|e| e.smooth));
}
