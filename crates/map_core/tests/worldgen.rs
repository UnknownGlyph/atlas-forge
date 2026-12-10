//! The new-world wizard: a valid map with about the land asked for,
//! countries that cover it with different colours from their neighbours,
//! rivers that run downhill to the sea, capitals inside their countries,
//! the same world from the same seed — and unclaimed land when no
//! countries are asked for.

use map_core::worldgen::{generate, WorldSpec};
use map_core::{EntityKind, FaceKind, BACKGROUND};
use std::collections::HashSet;

fn spec(seed: u64) -> WorldSpec {
    WorldSpec { seed, countries: 14, rivers: 8, ..WorldSpec::default() }
}

#[test]
fn a_world_with_countries_rivers_and_capitals() {
    let (d, rep) = generate(&spec(3)).unwrap();
    eprintln!("{rep:?}");
    d.topo.validate().expect("a valid topology");
    assert!((rep.land - 0.32).abs() < 0.07, "land {:.3}", rep.land);
    assert!(rep.landmasses >= 1 && rep.faces >= rep.countries);
    // countries hold all the land; names are different
    let countries: Vec<_> = d.countries();
    assert_eq!(countries.len(), rep.countries);
    assert_eq!(rep.countries, 14, "the countries asked for");
    let names: HashSet<&str> = countries.iter().map(|e| d.entities[e].name.as_str()).collect();
    assert_eq!(names.len(), countries.len());
    for (f, x) in d.topo.faces.iter() {
        if *f != BACKGROUND && x.kind == FaceKind::Land {
            assert!(d.owner.contains_key(f), "land with no country");
        }
    }
    assert!(countries.iter().all(|e| !d.faces_of(*e).is_empty()));
    // neighbours in different colours
    for (a, ns) in d.country_neighbours() {
        for b in ns {
            assert_ne!(d.entities[&a].color, d.entities[&b].color);
        }
    }
    // capitals inside their countries
    let cities: Vec<_> = d.entities.iter().filter(|(_, x)| x.kind == EntityKind::City).collect();
    assert_eq!(cities.len(), rep.cities);
    assert!(rep.cities >= rep.countries / 2);
    for (c, x) in &cities {
        let at = x.pos.unwrap();
        let owner = d.owner.get(&d.topo.face_at(at)).copied();
        assert!(owner.is_some_and(|o| d.entities[&o].capital == Some(**c)), "{} is not in its country", x.name);
    }
    // rivers: named, running downhill, ending by the sea
    let t = d.terrain.as_ref().expect("the elevation is kept");
    assert_eq!((t.w, t.h), (720, 360));
    assert!(rep.rivers >= 3, "{} rivers", rep.rivers);
    for r in d.rivers.values() {
        assert!(!r.name.is_empty() && r.pts.len() >= 4);
        let (src, mouth) = (r.pts[0], *r.pts.last().unwrap());
        assert!(t.at(src.lon, src.lat) > t.at(mouth.lon, mouth.lat), "{} runs uphill", r.name);
        assert!(t.at(mouth.lon, mouth.lat) < 400.0, "{} ends far from the sea", r.name);
    }
    // no land at the map's edge or round a pole
    for e in d.topo.edges.values() {
        for p in d.topo.edge_full(e) {
            assert!(p.lon.abs() < 179.0 && p.lat.abs() < 85.0, "{p:?}");
        }
    }
}

#[test]
fn the_same_seed_the_same_world() {
    // face revisions are cache keys unique within the process (two worlds
    // made one after the other never share them), not content: set aside
    let without_revs = |mut d: map_core::Document| {
        let ids: Vec<_> = d.topo.faces.keys().copied().collect();
        for f in ids {
            let mut face = d.topo.faces[&f].clone();
            face.rev = 0;
            d.topo.faces.insert(f, face);
        }
        d
    };
    let a = without_revs(generate(&spec(9)).unwrap().0);
    let b = without_revs(generate(&spec(9)).unwrap().0);
    assert_eq!(a.topo.edges.len(), b.topo.edges.len());
    // the very same: every point of every edge, every face, name and colour
    assert!(a == b, "the same seed made two different worlds");
    let names = |d: &map_core::Document| d.entities.values().map(|e| e.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&a), names(&b));
    let c = generate(&spec(10)).unwrap().0;
    assert_ne!(names(&a), names(&c));
}

#[test]
fn land_without_countries() {
    let (d, rep) = generate(&WorldSpec { countries: 0, rivers: 0, land: 0.25, continents: 2, seed: 4, ..WorldSpec::default() }).unwrap();
    d.topo.validate().unwrap();
    assert_eq!(rep.countries, 0);
    assert!(d.countries().is_empty() && d.owner.is_empty() && d.rivers.is_empty());
    assert!(d.topo.faces.values().filter(|f| f.kind == FaceKind::Land).count() >= rep.landmasses);
}

#[test]
fn a_world_with_a_history() {
    let s = WorldSpec { history: Some((1000, 1400, 90)), ..spec(5) };
    let (mut d, rep) = generate(&s).unwrap();
    d.topo.validate().unwrap();
    assert!(rep.changes >= 30, "{} changes", rep.changes);
    let years = d.change_years();
    assert!(years.iter().all(|y| (1000..=1401).contains(y)) && years.len() >= 20, "{years:?}");
    // the map before the history has the countries asked for
    d.set_year(Some(999));
    let before = d.countries().into_iter().filter(|e| d.exists_in(*e, Some(999)) && !d.faces_of(*e).is_empty()).count();
    assert_eq!(before, rep.countries);
    // neighbours in any year differ in colour, names stay different
    d.set_year(None);
    for (a, ns) in d.country_neighbours() {
        for b in ns {
            assert_ne!(d.entities[&a].color, d.entities[&b].color);
        }
    }
    let names: Vec<&str> = d.countries().iter().map(|e| d.entities[e].name.as_str()).collect();
    let uniq: HashSet<&str> = names.iter().copied().collect();
    assert_eq!(uniq.len(), names.len(), "{names:?}");
}

/// The distance (degrees, flat near `p`) from `p` to the segment `a`–`b`.
fn to_segment(p: map_core::geom::LonLat, a: map_core::geom::LonLat, b: map_core::geom::LonLat) -> f64 {
    let k = p.lat.to_radians().cos();
    let (ax, ay, bx, by) = ((a.lon - p.lon) * k, a.lat - p.lat, (b.lon - p.lon) * k, b.lat - p.lat);
    let (dx, dy) = (bx - ax, by - ay);
    let t = if dx * dx + dy * dy > 0.0 { (-(ax * dx + ay * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0) } else { 0.0 };
    (ax + t * dx).hypot(ay + t * dy)
}

/// Points every `step` degrees along a line.
fn along_line(pts: &[map_core::geom::LonLat], step: f64) -> Vec<map_core::geom::LonLat> {
    let mut out = Vec::new();
    for w in pts.windows(2) {
        let n = ((w[1].lon - w[0].lon).hypot(w[1].lat - w[0].lat) / step).ceil().max(1.0) as usize;
        out.extend((0..n).map(|i| {
            let t = i as f64 / n as f64;
            map_core::geom::LonLat::new(w[0].lon + (w[1].lon - w[0].lon) * t, w[0].lat + (w[1].lat - w[0].lat) * t)
        }));
    }
    out.extend(pts.last().copied());
    out
}

/// Over a dozen seeds: the countries asked for, sizes that vary as real
/// ones do (a few large, many smaller), great rivers that often part two
/// countries, and capitals that stand by a river rather than in the
/// geometric middle. The figures are printed (`--nocapture`); river length
/// is measured along the rivers, to the border lines.
#[test]
fn countries_asked_for_sizes_that_vary_and_rivers_that_part_them() {
    use map_core::geom::LonLat;
    use std::collections::HashMap;
    let (mut exact, mut cv_sum, mut along, mut river_pts, mut by_river, mut capitals, mut smallest, mut ms) = (0, 0.0, 0usize, 0usize, 0usize, 0usize, f64::MAX, 0.0);
    let mut missing = 0;
    let seeds = 1..=12u64;
    let runs = seeds.clone().count() as f64;
    for seed in seeds {
        let (d, rep) = generate(&WorldSpec { seed, countries: 24, rivers: 12, ..WorldSpec::default() }).unwrap();
        ms += rep.ms;
        exact += usize::from(rep.countries == 24);
        let areas = d.areas_by_entity();
        let a: Vec<f64> = d.countries().iter().map(|e| areas.get(e).copied().unwrap_or(0.0)).collect();
        let mean = a.iter().sum::<f64>() / a.len() as f64;
        cv_sum += (a.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / a.len() as f64).sqrt() / mean;
        smallest = a.iter().map(|x| x / mean).fold(smallest, f64::min);
        // the segments of borders between two countries, by whole degree
        let mut border: HashMap<(i32, i32), Vec<(LonLat, LonLat)>> = HashMap::new();
        for e in d.topo.edges.values() {
            let (l, r) = (d.owner.get(&e.left), d.owner.get(&e.right));
            if l.is_some() && r.is_some() && l != r {
                for w in d.topo.edge_full(e).windows(2) {
                    let m = LonLat::new((w[0].lon + w[1].lon) * 0.5, (w[0].lat + w[1].lat) * 0.5);
                    border.entry((m.lon.floor() as i32, m.lat.floor() as i32)).or_default().push((w[0], w[1]));
                }
            }
        }
        let near = |p: LonLat, deg: f64| {
            let (i, j) = (p.lon.floor() as i32, p.lat.floor() as i32);
            (-1..=1).any(|di| (-1..=1).any(|dj| border.get(&(i + di, j + dj)).is_some_and(|v| v.iter().any(|(a, b)| to_segment(p, *a, *b) < deg))))
        };
        let samples: Vec<LonLat> = d.rivers.values().flat_map(|r| along_line(&r.pts, 0.05)).collect();
        river_pts += samples.len();
        along += samples.iter().filter(|p| near(**p, 0.3)).count();
        for x in d.entities.values().filter(|x| x.kind == EntityKind::City) {
            let at = x.pos.unwrap();
            capitals += 1;
            by_river += usize::from(d.rivers.values().any(|r| r.pts.windows(2).any(|w| to_segment(at, w[0], w[1]) < 0.6)));
        }
        missing += rep.countries - rep.cities.min(rep.countries);
    }
    let along = along as f64 / river_pts as f64;
    let by_river = by_river as f64 / capitals as f64;
    eprintln!(
        "exactly the countries asked for: {exact}/{runs}; size variation (cv) {:.2}; smallest / mean {smallest:.2}; river length on a border {:.0}%; capitals by a river {:.0}%; {missing} countries without a capital; {:.0} ms a world",
        cv_sum / runs, along * 100.0, by_river * 100.0, ms / runs
    );
    assert_eq!(missing, 0, "a capital in every country");
    // (before: 8 of 12 worlds had all the countries asked for, cv 0.43,
    // 4% of the rivers' length on a border, 6% of capitals by a river)
    assert_eq!(exact as f64, runs);
    assert!(cv_sum / runs > 0.48 && smallest > 0.03, "sizes: cv {:.2}, smallest {smallest:.2}", cv_sum / runs);
    assert!(along > 0.08, "rivers on borders {along:.2}");
    assert!(by_river > 0.12, "capitals by a river {by_river:.2}");
}

/// Many countries on few landmasses: as many distinct countries as asked
/// for, each with land (seeds are distinct cells); and land too broken for
/// any country stays on the map, unclaimed.
#[test]
fn many_countries_and_land_too_small_for_any() {
    let (d, rep) = generate(&WorldSpec { seed: 2, countries: 300, rivers: 0, continents: 1, land: 0.45, ..WorldSpec::default() }).unwrap();
    d.topo.validate().unwrap();
    assert_eq!(rep.countries, 300);
    assert!(d.countries().iter().all(|e| !d.faces_of(*e).is_empty()), "a country with no land");
    if let Ok((d, rep)) = generate(&WorldSpec { seed: 2, countries: 5, rivers: 0, continents: 8, land: 0.004, ..WorldSpec::default() }) {
        d.topo.validate().unwrap();
        assert!(rep.countries == 0 || d.countries().len() == rep.countries);
        assert!(d.topo.faces.values().any(|f| f.kind == FaceKind::Land), "the land is kept");
    }
}

/// Carving by rivers: the land becomes mostly low with a little high
/// ground, and the drainage network grows as Earth's does (Hack's law).
#[test]
fn rivers_carve_the_land_as_on_earth() {
    use map_core::erosion::{concavity, hack, Globe};
    let run = |erosion: f64| generate(&WorldSpec { seed: 5, countries: 0, rivers: 0, erosion, ..WorldSpec::default() }).unwrap().0.terrain.unwrap();
    let g = Globe { w: 720, h: 360, radius_m: 6.371e6 };
    let figures = |t: &map_core::terrain::Terrain| {
        let z: Vec<f64> = t.heights.iter().map(|h| *h as f64).collect();
        let land: Vec<bool> = z.iter().map(|h| *h > 0.0).collect();
        // by area: each row's cells weigh cos(latitude)
        let mut v: Vec<(f64, f64)> = (0..z.len()).filter(|c| land[*c]).map(|c| (z[c], (90.0 - (c / 720) as f64 * 0.5 - 0.25).to_radians().cos())).collect();
        let total: f64 = v.iter().map(|x| x.1).sum();
        let mean = v.iter().map(|x| x.0 * x.1).sum::<f64>() / total;
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut acc, mut median) = (0.0, 0.0);
        for (h, w) in &v {
            acc += w;
            median = *h;
            if acc >= total / 2.0 {
                break;
            }
        }
        let peak = v.last().unwrap().0;
        (mean, median, peak, hack(&g, &z, &land), concavity(&g, &z, &land))
    };
    let (flat, carved) = (figures(&run(0.0)), figures(&run(0.75)));
    println!("noise: mean {:.0} m, median {:.0} m, peak {:.0} m, Hack {:?}, concavity {:?}", flat.0, flat.1, flat.2, flat.3, flat.4);
    println!("carved: mean {:.0} m, median {:.0} m, peak {:.0} m, Hack {:?}, concavity {:?}", carved.0, carved.1, carved.2, carved.3, carved.4);
    // lower, and more of it low ground than high (the mean above the median)
    assert!(carved.1 < flat.1 && carved.0 > carved.1, "{flat:?} {carved:?}");
    let h = carved.3.expect("rivers");
    assert!((0.45..=0.7).contains(&h), "Hack's exponent {h}");
    assert!(carved.4.expect("rivers") > 0.2, "concave rivers");
}
