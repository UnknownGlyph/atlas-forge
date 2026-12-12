//! Geography for a map already drawn ("为已有地图生成地理"): heights for
//! the land and the sea floor that fit the coasts as they are, valleys for
//! the rivers drawn, the main rivers the map lacks, and the climate on the
//! new ground. Unlike the creation aids (the new-world wizard, the lasso,
//! the sketch brush), it adds nothing the author has to draw around and
//! moves nothing drawn: coasts, lakes, borders and rivers stay where they
//! are, and what the map already says about its relief — peak and volcano
//! symbols, mountain ranges drawn as lines of peaks, areas named as
//! mountains or plateaus — is honoured.
//!
//! The land is raised roughly as it is on Earth, then carved by its rivers:
//! 1. Every cell of a whole-globe grid is read from the map: sea, land or
//!    lake. Distances to the coast are worked out on both sides, with the
//!    coast each cell is nearest to.
//! 2. Uplift: continents rise inland; a long mountain belt runs some 150 km
//!    inland along the stretches of coast that face a wide ocean (active
//!    margins, as the Andes), more belts lie in the interior where a
//!    low-frequency pattern puts them (old collisions, as the Alps), small
//!    islands rise to a central peak; the map's own peaks, ranges and
//!    mountain areas are added; uplift is lessened along the rivers drawn,
//!    so their valleys stay low.
//! 3. The land is brought towards the steady state of the stream-power law
//!    ([`crate::erosion`]): branching valleys, ridges, broad lowlands; the
//!    coasts do not move. Lakes are levelled at their lowest shore; each
//!    river drawn is cut so that it never rises on its way to the mouth.
//! 4. The sea floor: a continental shelf (narrow off the active margins,
//!    with a trench beyond), the slope, the abyssal plain, and mid-ocean
//!    ridges halfway between the landmasses.
//! 5. If asked, the main streams of the largest catchments the map has no
//!    river along are added and named; the planet's climate model is run on
//!    the new ground.

use crate::climate::{Project, Scenario};
use crate::deco::Deco;
use crate::doc::{Document, LineFeature, LineId};
use crate::erosion::{self, Globe, Ring};
use crate::geom::{self, LonLat};
use crate::names::{self, NameKind, NameStyle};
use crate::symbol::SymbolKind;
use crate::terrain::Terrain;
use crate::topo::{FaceKind, BACKGROUND};
use crate::worldgen::{fbm, unit};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::f64::consts::TAU;
use std::sync::Arc;

/// How the geography is made.
#[derive(Clone, Debug, PartialEq)]
pub struct GeoSpec {
    pub seed: u64,
    /// Grid cells per degree: 4 (a quarter of a degree) or 8.
    pub per_degree: u32,
    /// How much of the land is mountains, 0.2–2 (1: about as on Earth).
    pub relief: f64,
    /// The highest ground, metres.
    pub peak_m: f64,
    /// How far the rivers carve the land, 0–1.
    pub erosion: f64,
    /// Main rivers to add where the map has none along them.
    pub rivers: usize,
    /// Work out the climate on the new ground.
    pub climate: bool,
}

impl Default for GeoSpec {
    fn default() -> Self {
        Self { seed: 1, per_degree: 4, relief: 1.0, peak_m: 6000.0, erosion: 0.7, rivers: 0, climate: true }
    }
}

/// What was made.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct GeoReport {
    /// The grid, columns × rows.
    pub grid: [usize; 2],
    pub land_km2: f64,
    pub highest_m: f64,
    pub mean_m: f64,
    pub deepest_m: f64,
    /// Share of the land above 1500 m.
    pub mountain_share: f64,
    /// Peaks, ranges and mountain areas taken from the map.
    pub from_map: usize,
    /// Rivers drawn on the map, given valleys down to their mouths.
    pub rivers_kept: usize,
    /// Rivers added, by name.
    pub rivers_added: Vec<String>,
    pub climate: bool,
    pub ms: f64,
    /// Milliseconds in each part, in order (for the performance view).
    pub phases: Vec<(&'static str, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    Sea,
    Land,
    Lake,
}


fn centre(g: &Globe, c: usize) -> LonLat {
    LonLat::new(-180.0 + ((c % g.w) as f64 + 0.5) * 360.0 / g.w as f64, g.lat(c / g.w))
}

fn cell_of(g: &Globe, p: LonLat) -> usize {
    let x = (((p.lon + 180.0).rem_euclid(360.0)) / 360.0 * g.w as f64) as usize;
    let y = ((90.0 - p.lat.clamp(-90.0, 90.0)) / 180.0 * g.h as f64) as usize;
    y.min(g.h - 1) * g.w + x.min(g.w - 1)
}

fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn scaled(v: [f64; 3], k: f64) -> [f64; 3] {
    [v[0] * k, v[1] * k, v[2] * k]
}

/// The point `angle` radians away along `bearing` (from north, clockwise).
fn destination(p: LonLat, bearing: f64, angle: f64) -> LonLat {
    let (la, lo) = (p.lat.to_radians(), p.lon.to_radians());
    let lat = (la.sin() * angle.cos() + la.cos() * angle.sin() * bearing.cos()).clamp(-1.0, 1.0).asin();
    let lon = lo + (bearing.sin() * angle.sin() * la.cos()).atan2(angle.cos() - la.sin() * lat.sin());
    LonLat::new(geom::wrap_lon(lon.to_degrees()), lat.to_degrees())
}

/// Metres between two places (on a sphere of radius `r`).
fn metres(a: LonLat, b: LonLat, r: f64) -> f64 {
    geom::geo_dist_deg(a, b).to_radians() * r
}

/// Each cell read from the map at its centre.
fn classify(doc: &Document, g: &Globe) -> Vec<Cell> {
    let faces = crate::environment::face_grid::sample(&doc.topo, g.w, g.h, |c| centre(g, c));
    let ocean = crate::climate::ocean_faces(doc);
    let bg = doc.background_kind();
    faces
        .iter()
        .map(|f| {
            let kind = if *f == BACKGROUND { bg } else { doc.topo.faces.get(f).map_or(bg, |x| x.kind) };
            match kind {
                FaceKind::Land => Cell::Land,
                _ if *f == BACKGROUND || ocean.contains(f) => Cell::Sea,
                _ => Cell::Lake,
            }
        })
        .collect()
}

/// Distance (m) from the sources through the cells `inside`, with the
/// source each was reached from, as far as `limit` (beyond: infinite, no
/// source). Sources start half a cell from the coast.
fn spread(g: &Globe, ring: &Ring, inside: &[bool], sources: &[(usize, usize)], limit: f64) -> (Vec<f64>, Vec<usize>) {
    let n = g.w * g.h;
    let mut dist = vec![f64::INFINITY; n];
    let mut from = vec![usize::MAX; n];
    // (the distance, as an f32's bits, and the cell in one number: half
    // the memory of a pair, and compared at once)
    let key = |d: f64, c: usize| Reverse(((d as f32).to_bits() as u64) << 32 | c as u64);
    let mut heap = BinaryHeap::new();
    for &(c, s) in sources {
        let d0 = g.steps(c / g.w).1 * 0.5;
        if d0 < dist[c] {
            dist[c] = d0;
            from[c] = s;
            heap.push(key(d0, c));
        }
    }
    while let Some(Reverse(k)) = heap.pop() {
        let c = (k & 0xffff_ffff) as usize;
        let d = dist[c];
        if (k >> 32) as u32 > (d as f32).to_bits() {
            continue;
        }
        for (x, step) in ring.around(c) {
            if !inside[x] {
                continue;
            }
            let nd = d + step;
            if nd < dist[x] && nd <= limit {
                dist[x] = nd;
                from[x] = from[c];
                heap.push(key(nd, x));
            }
        }
    }
    (dist, from)
}

/// The landmasses (land and lakes joined at sides or corners): a label for
/// each cell (`u32::MAX` at sea) and the area of each, m².
fn landmasses(g: &Globe, ring: &Ring, landlike: &[bool]) -> (Vec<u32>, Vec<f64>) {
    let n = g.w * g.h;
    let mut label = vec![u32::MAX; n];
    let mut areas = Vec::new();
    for s in 0..n {
        if !landlike[s] || label[s] != u32::MAX {
            continue;
        }
        let id = areas.len() as u32;
        let mut area = 0.0;
        let mut stack = vec![s];
        label[s] = id;
        while let Some(c) = stack.pop() {
            area += ring.area(c);
            for (x, _) in ring.around(c) {
                if landlike[x] && label[x] == u32::MAX {
                    label[x] = id;
                    stack.push(x);
                }
            }
        }
        areas.push(area);
    }
    (label, areas)
}

/// How much open sea a coast looks out on, 0–1: along 16 bearings, how
/// far the sea reaches (up to `reach` m), the six widest averaged.
fn exposure(g: &Globe, cells: &[Cell], c: usize, reach: f64) -> f64 {
    let p = centre(g, c);
    let steps = 12;
    let mut open: Vec<f64> = (0..16)
        .map(|k| {
            let bearing = k as f64 * TAU / 16.0;
            let mut seen = 0.0;
            for s in 1..=steps {
                let d = reach * s as f64 / steps as f64;
                if cells[cell_of(g, destination(p, bearing, d / g.radius_m))] != Cell::Sea {
                    break;
                }
                seen = d;
            }
            seen / reach
        })
        .collect();
    open.sort_by(|a, b| b.total_cmp(a));
    open[..6].iter().sum::<f64>() / 6.0
}

/// Something the map says about its relief.
enum Feature {
    /// A peak or volcano: radius (m) and strength.
    Point(LonLat, f64, f64),
    /// A range drawn along its ridge.
    Line(Vec<LonLat>, f64, f64),
    /// An area of mountains (high, rough) or a plateau (high, even).
    Area(Vec<LonLat>, bool),
}

fn features(doc: &Document, km: f64) -> Vec<Feature> {
    let mut out = Vec::new();
    let shown = |from: Option<i32>, to: Option<i32>| doc.year.is_none_or(|y| from.is_none_or(|f| f <= y) && to.is_none_or(|t| y <= t));
    for s in doc.symbols.values().filter(|s| !s.hidden && shown(s.from, s.to)) {
        match s.kind {
            SymbolKind::Peak => out.push(Feature::Point(s.at, 45.0 * km, 1.7)),
            SymbolKind::Volcano => out.push(Feature::Point(s.at, 35.0 * km, 1.5)),
            _ => {}
        }
    }
    for r in doc.rivers.values().filter(|r| !r.hidden && r.pts.len() >= 2) {
        if r.route.as_ref().is_some_and(|st| st.deco == Deco::Peaks) {
            out.push(Feature::Line(r.pts.clone(), 70.0 * km, 1.45));
        }
    }
    for a in doc.areas.values().filter(|a| a.ring.len() >= 3) {
        let words = format!("{} {}", a.name, a.legend).to_lowercase();
        if ["高原", "plateau"].iter().any(|w| words.contains(w)) {
            out.push(Feature::Area(a.ring.clone(), false));
        } else if ["山", "岭", "峰", "mountain", "range", "highland"].iter().any(|w| words.contains(w)) {
            out.push(Feature::Area(a.ring.clone(), true));
        }
    }
    out
}

/// Distance (m) from `p` to a polyline, in the plane around `p`.
fn to_line(p: LonLat, line: &[LonLat], r: f64) -> f64 {
    let k = p.lat.to_radians().cos().max(0.05);
    let local = |q: LonLat| [geom::lon_delta(p.lon, q.lon) * k, q.lat - p.lat];
    let mut best = f64::INFINITY;
    for w in line.windows(2) {
        let (a, b) = (local(w[0]), local(w[1]));
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 { (-(a[0] * dx + a[1] * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
        let (x, y) = (a[0] + dx * t, a[1] + dy * t);
        best = best.min((x * x + y * y).sqrt());
    }
    best.to_radians() * r
}

/// The cells within `reach` m of a feature's points (a box around them).
fn cells_near(g: &Globe, pts: &[LonLat], reach: f64) -> Vec<usize> {
    let deg = (reach / g.radius_m).to_degrees();
    let path = geom::unwrap_path(pts, None);
    let b = geom::bbox(&path);
    let lat_pad = deg;
    let mid = ((b[1] + b[3]) * 0.5).to_radians().cos().max(0.05);
    let lon_pad = (deg / mid).min(180.0);
    let (lat0, lat1) = ((b[1] - lat_pad).max(-90.0), (b[3] + lat_pad).min(90.0));
    let (lon0, lon1) = (b[0] - lon_pad, b[2] + lon_pad);
    let per = g.w as f64 / 360.0;
    let rows = (((90.0 - lat1) / 180.0 * g.h as f64).floor() as usize).min(g.h - 1)..=(((90.0 - lat0) / 180.0 * g.h as f64).floor() as usize).min(g.h - 1);
    let cols = (((lon0 + 180.0) * per).floor() as i64)..=(((lon1 + 180.0) * per).floor() as i64);
    let mut out = Vec::new();
    let span = (cols.end() - cols.start() + 1).min(g.w as i64);
    for j in rows {
        for k in 0..span {
            let i = (cols.start() + k).rem_euclid(g.w as i64) as usize;
            out.push(j * g.w + i);
        }
    }
    out
}

/// The cells a line passes through, in order, each once.
fn path_cells(g: &Globe, pts: &[LonLat]) -> Vec<usize> {
    let step = 180.0 / g.h as f64 * 0.4;
    let mut out: Vec<usize> = Vec::new();
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let d = geom::lon_delta(a.lon, b.lon);
        let n = ((d.abs().max((b.lat - a.lat).abs()) / step).ceil() as usize).max(1);
        for k in 0..=n {
            let t = k as f64 / n as f64;
            let c = cell_of(g, LonLat::new(geom::wrap_lon(a.lon + d * t), a.lat + (b.lat - a.lat) * t));
            if out.last() != Some(&c) {
                out.push(c);
            }
        }
    }
    out
}

/// `f` of every cell of a `w` × `h` grid, the rows shared among the
/// processors. Each cell is worked out alone, so the result is the same
/// however the work is shared.
pub(crate) fn par_map<T: Send + Default + Clone>(w: usize, h: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let mut out = vec![T::default(); w * h];
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 16);
    if threads == 1 || w * h < 50_000 {
        for (c, v) in out.iter_mut().enumerate() {
            *v = f(c);
        }
        return out;
    }
    // more pieces than processors: land and sea are not spread evenly by row
    let rows = h.div_ceil(threads * 4).max(1);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let pieces: Vec<std::sync::Mutex<&mut [T]>> = out.chunks_mut(rows * w).map(std::sync::Mutex::new).collect();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(piece) = pieces.get(k) else { break };
                let mut piece = piece.lock().unwrap_or_else(|p| p.into_inner());
                let start = k * rows * w;
                for (i, v) in piece.iter_mut().enumerate() {
                    *v = f(start + i);
                }
            });
        }
    });
    drop(pieces);
    out
}

/// Makes the geography of `doc` (see the module notes) on a copy.
pub fn generate(doc: &Document, spec: &GeoSpec) -> Result<(Document, GeoReport), String> {
    let t0 = std::time::Instant::now();
    let mut phases: Vec<(&'static str, f64)> = Vec::new();
    let mut last = t0;
    let mut lap = |name: &'static str| {
        let now = std::time::Instant::now();
        phases.push((name, (now - last).as_secs_f64() * 1e3));
        last = now;
    };
    let per = spec.per_degree.clamp(1, 12) as usize;
    let g = Globe { w: 360 * per, h: 180 * per, radius_m: doc.radius().max(1.0) * 1000.0 };
    let n = g.w * g.h;
    let ring = Ring::new(&g);
    let seed = spec.seed;
    let relief = spec.relief.clamp(0.1, 3.0);
    // lengths of the land's features grow a little with the planet
    let km = 1000.0 * (g.radius_m / 6.371e6).clamp(0.25, 1.5);

    // 1. the map on the grid, and distances to the coast
    let cells = classify(doc, &g);
    lap("读取地图");
    let landlike: Vec<bool> = cells.iter().map(|c| *c != Cell::Sea).collect();
    let land_n = landlike.iter().filter(|l| **l).count();
    if land_n == 0 {
        return Err("地图上还没有陆地：先画出陆地，再为它生成地理".into());
    }
    if land_n == n {
        return Err("整张地图都是陆地，没有海岸可依：至少需要一片海".into());
    }
    let sea: Vec<bool> = landlike.iter().map(|l| !l).collect();
    let coast_land: Vec<(usize, usize)> = (0..n).filter(|c| landlike[*c] && ring.around(*c).any(|(x, _)| sea[x])).map(|c| (c, c)).collect();
    let coast_sea: Vec<(usize, usize)> = (0..n)
        .filter(|c| sea[*c])
        .filter_map(|c| ring.around(c).find(|(x, _)| landlike[*x]).map(|(x, _)| (c, x)))
        .collect();
    // the two sides at once, and the landmasses
    let (((d_land, coast_of), (d_sea, shore_of)), (mass, mass_area)) = std::thread::scope(|s| {
        let inland = s.spawn(|| spread(&g, &ring, &landlike, &coast_land, f64::INFINITY));
        let masses = s.spawn(|| landmasses(&g, &ring, &landlike));
        let offshore = spread(&g, &ring, &sea, &coast_sea, f64::INFINITY);
        ((inland.join().expect("distances inland"), offshore), masses.join().expect("landmasses"))
    });

    // the mid-ocean ridges (midway between the shores of different
    // landmasses) need only the sea: worked out alongside the land
    let ridges = {
        let (sea, shore_of, mass) = (sea.clone(), shore_of.clone(), mass.clone());
        std::thread::spawn(move || {
            let ring = Ring::new(&g);
            let mut src = Vec::new();
            for c in 0..n {
                if sea[c] && shore_of[c] != usize::MAX {
                    let m = mass[shore_of[c]];
                    if ring.around(c).any(|(x, _)| sea[x] && shore_of[x] != usize::MAX && mass[shore_of[x]] != m) {
                        src.push((c, c));
                    }
                }
            }
            if src.is_empty() {
                vec![f64::INFINITY; n]
            } else {
                spread(&g, &ring, &sea, &src, 1600.0 * km).0
            }
        })
    };
    lap("网格与海岸距离");
    // the coasts on a wide ocean, and which of them are active margins
    let mut active = vec![0.0f64; n];
    {
        let reach = 900.0 * km;
        let coast: Vec<usize> = coast_land.iter().map(|c| c.0).collect();
        let is_coast: HashSet<usize> = coast.iter().copied().collect();
        let mut e: std::collections::HashMap<usize, f64> = coast.iter().map(|&c| (c, exposure(&g, &cells, c, reach))).collect();
        for _ in 0..8 {
            e = coast
                .iter()
                .map(|&c| {
                    let (s, k) = ring.around(c).filter(|(x, _)| is_coast.contains(x)).fold((e[&c], 1.0), |(s, k), (x, _)| (s + e[&x], k + 1.0));
                    (c, s / k)
                })
                .collect();
        }
        for &c in &coast {
            // only some stretches of the open coasts (on Earth about a third)
            let v = unit(centre(&g, c).lon, centre(&g, c).lat);
            let stretch = smoothstep(0.0, 0.22, fbm(scaled(v, 1.4), 3, seed.wrapping_add(21)));
            let big = smoothstep(0.08e12, 0.8e12, mass_area[mass[c] as usize] / (km / 1000.0).powi(2));
            active[c] = smoothstep(0.45, 0.7, e[&c]) * stretch * big;
        }
    }

    lap("主动大陆边缘");
    // the rivers drawn, and how far each cell is from one
    let drawn: Vec<&LineFeature> = doc.rivers.values().filter(|r| r.route.is_none() && !r.hidden && r.pts.len() >= 2).collect();
    let river_cells: Vec<(usize, usize)> = drawn.iter().flat_map(|r| path_cells(&g, &r.pts)).filter(|c| landlike[*c]).map(|c| (c, c)).collect();
    let all = vec![true; n];
    // (only as far as it matters: the valleys' 60 km and a few cells)
    let near_river = (200.0 * km).max(3.5 * std::f64::consts::PI * g.radius_m / g.h as f64);
    let (d_river, _) = if river_cells.is_empty() { (vec![f64::INFINITY; n], vec![]) } else { spread(&g, &ring, &all, &river_cells, near_river) };

    lap("已画河流距离");
    // 2. uplift (relative: about 1 on a high range)
    let mut max_inland = vec![0.0f64; mass_area.len()];
    for c in 0..n {
        if landlike[c] {
            let m = mass[c] as usize;
            max_inland[m] = max_inland[m].max(d_land[c]);
        }
    }
    let mut u = par_map(g.w, g.h, |c| {
        if !landlike[c] {
            return 0.0;
        }
        let p = centre(&g, c);
        let v = unit(p.lon, p.lat);
        let d = d_land[c];
        // the continent rises from its coasts; broad swells and basins
        // inland gather the rivers into great catchments
        let mut x = 0.07 + 0.1 * (1.0 - (-d / (400.0 * km)).exp());
        x += 0.14 * fbm(scaled(v, 3.2), 3, seed.wrapping_add(2)) * smoothstep(0.0, 300.0 * km, d);
        // hills, broad and small (the small ones break up the slopes, so
        // the rivers branch instead of running side by side)
        x += 0.2 * fbm(scaled(v, 9.0), 5, seed.wrapping_add(3)) * smoothstep(0.0, 40.0 * km, d);
        x += 0.1 * fbm(scaled(v, 45.0), 4, seed.wrapping_add(10)) * smoothstep(0.0, 25.0 * km, d);
        // belts in the interior: ridged noise where a broad pattern allows
        let warp = [fbm(scaled(v, 1.7), 3, seed.wrapping_add(4)), fbm(scaled(v, 1.7), 3, seed.wrapping_add(5)), fbm(scaled(v, 1.7), 3, seed.wrapping_add(6))];
        let q = [v[0] + 0.35 * warp[0], v[1] + 0.35 * warp[1], v[2] + 0.35 * warp[2]];
        let ridge = 1.0 - fbm(scaled(q, 2.6), 4, seed.wrapping_add(7)).abs() * 2.0;
        let allowed = smoothstep(0.02, 0.25, fbm(scaled(v, 1.2), 2, seed.wrapping_add(9)) + 0.08 * (relief - 1.0));
        let belt = smoothstep(0.78 - 0.08 * (relief - 1.0), 0.97, ridge) * allowed * smoothstep(40.0 * km, 260.0 * km, d);
        x += 1.15 * relief * belt;
        // a cordillera along an active margin
        let src = coast_of[c];
        if src != usize::MAX {
            let a = active[src];
            if a > 0.0 {
                let along = 0.75 + 0.25 * fbm(scaled(v, 7.0), 3, seed.wrapping_add(8));
                x += 1.35 * relief * a * along * (-((d - 150.0 * km) / (90.0 * km)).powi(2)).exp();
            }
        }
        // small islands rise to a peak
        let m = mass[c] as usize;
        if mass_area[m] < 8.0e10 * (km / 1000.0).powi(2) && max_inland[m] > 0.0 {
            x += 0.7 * relief * (d / max_inland[m]).clamp(0.0, 1.0).powf(1.5);
        }
        x
    });
    lap("抬升");
    // what the map says (a massif at least a cell or so across, however
    // coarse the grid)
    let feats = features(doc, km);
    let cell_m = std::f64::consts::PI * g.radius_m / g.h as f64;
    for f in &feats {
        match f {
            Feature::Point(at, r, k) => {
                let r = &r.max(1.3 * cell_m);
                for c in cells_near(&g, &[*at], r * 2.5) {
                    if landlike[c] {
                        let d = metres(centre(&g, c), *at, g.radius_m);
                        u[c] += k * relief.max(0.6) * (-(d / r).powi(2)).exp();
                    }
                }
            }
            Feature::Line(pts, r, k) => {
                let r = &r.max(1.3 * cell_m);
                for c in cells_near(&g, pts, r * 2.5) {
                    if landlike[c] {
                        let p = centre(&g, c);
                        let d = to_line(p, pts, g.radius_m);
                        let along = 0.8 + 0.2 * fbm(scaled(unit(p.lon, p.lat), 11.0), 3, seed.wrapping_add(12));
                        u[c] += k * relief.max(0.6) * along * (-(d / r).powi(2)).exp();
                    }
                }
            }
            Feature::Area(ring, rough) => {
                let planar = geom::ring_to_planar(ring);
                let bb = geom::bbox(&planar);
                let mut closed = ring.clone();
                closed.push(ring[0]);
                for c in cells_near(&g, ring, 60.0 * km) {
                    if !landlike[c] {
                        continue;
                    }
                    let p = centre(&g, c);
                    let inside = geom::point_in_poly_wrapped([p.lon, p.lat], &planar, &bb);
                    let edge = to_line(p, &closed, g.radius_m);
                    let k = if inside { smoothstep(0.0, 50.0 * km, edge) } else { 0.0 };
                    if *rough {
                        let ridge = 1.0 - fbm(scaled(unit(p.lon, p.lat), 14.0), 3, seed.wrapping_add(13)).abs() * 2.0;
                        u[c] += k * (0.7 + 0.5 * ridge) * relief.max(0.6);
                    } else {
                        u[c] += k * 0.85;
                    }
                }
            }
        }
    }
    // the valleys of the rivers drawn; and a little roughness from place
    // to place, so streams wander and join as on real ground instead of
    // running down the grid side by side
    for c in 0..n {
        if landlike[c] {
            let rough = 0.75 + 0.5 * jitter(c as u64, seed);
            u[c] = (u[c] * rough * (0.35 + 0.65 * smoothstep(0.0, 60.0 * km, d_river[c]))).max(0.03);
        }
    }

    lap("地图线索");
    // 3. carved by the rivers
    let mut ranked: Vec<f64> = (0..n).filter(|c| landlike[*c]).map(|c| u[c]).collect();
    ranked.sort_by(|a, b| a.total_cmp(b));
    let top = ranked[((ranked.len() as f64 * 0.999) as usize).min(ranked.len() - 1)].max(1e-6);
    let peak = spec.peak_m.clamp(200.0, 20000.0);
    let mut z: Vec<f64> = (0..n).map(|c| if landlike[c] { ((u[c] / top).min(1.0) * peak).max(1.0) } else { -1.0 }).collect();
    {
        // the steady state of the stream-power law (worked a thousand times
        // larger, so no low ground is cut off at the floor of a metre), and
        // the network its rivers make
        const SCALE: f64 = 1000.0;
        let mut steady: Vec<f64> = z.iter().map(|h| h * SCALE).collect();
        erosion::carve(&g, &mut steady, &landlike, &u, &erosion::Spec { strength: 1.0, iterations: 16, measure: false, ..Default::default() });
        for h in steady.iter_mut() {
            *h /= SCALE;
        }
        let (down, order, _) = erosion::routing(&g, &steady, &landlike);
        // as far towards it as asked, the slopes softened a little
        let s = spec.erosion.clamp(0.0, 1.0);
        for c in 0..n {
            if landlike[c] {
                z[c] = (1.0 - s) * z[c] + s * steady[c];
            }
        }
        let prev = z;
        z = par_map(g.w, g.h, |c| {
            if !landlike[c] {
                return prev[c];
            }
            let (sum, k) = ring.around(c).filter(|(x, _)| landlike[*x]).fold((0.0, 0.0), |(a, k), (x, _)| (a + prev[x], k + 1.0));
            if k > 0.0 { 0.6 * prev[c] + 0.4 * sum / k } else { prev[c] }
        });
        // every place above the one it drains to, so the water still finds
        // its way along the rivers' network (no pits, no flats)
        for &c in &order {
            let r = down[c];
            if landlike[c] && r != usize::MAX && landlike[r] {
                z[c] = z[c].max(z[r] + 1e-4 * ring.step(c, r));
            }
        }
    }
    lap("河流侵蚀");
    // the land's heights as on Earth: the highest ground at the peak asked
    // for, and most land low (Earth's land averages about a seventh of a
    // 6000 m peak); one power of the height for all, so what drained
    // still drains
    {
        let land: Vec<usize> = (0..n).filter(|c| landlike[*c]).collect();
        let high = land.iter().map(|c| z[*c]).fold(1.0, f64::max);
        let area: f64 = land.iter().map(|c| ring.area(*c)).sum();
        // (a little in proportion too, so the lowlands keep their gentle slopes)
        let shape = |f: f64, gamma: f64| 0.06 * f + 0.94 * f.powf(gamma);
        // the heights in 4096 classes (area and mean height of each), so
        // trying a power costs a few thousand steps, not one per cell
        const BINS: usize = 4096;
        let mut bins = vec![(0.0f64, 0.0f64); BINS];
        for &c in &land {
            let f = z[c].max(0.0) / high;
            let b = &mut bins[((f * BINS as f64) as usize).min(BINS - 1)];
            let a = ring.area(c);
            b.0 += a;
            b.1 += f * a;
        }
        let bins: Vec<(f64, f64)> = bins.into_iter().filter(|b| b.0 > 0.0).map(|(a, fa)| (a, fa / a)).collect();
        let mean_at = |gamma: f64| bins.iter().map(|(a, f)| peak * shape(*f, gamma) * a).sum::<f64>() / area;
        let want = peak * (0.105 * relief.powf(0.6)).clamp(0.04, 0.3);
        let (mut lo, mut hi) = (0.5f64, 4.0f64);
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            if mean_at(mid) > want {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let gamma = 0.5 * (lo + hi);
        for &c in &land {
            z[c] = 1.0 + (peak - 1.0) * shape(z[c].max(0.0) / high, gamma);
        }
    }
    lap("高度分布");
    // lakes at the level of their lowest shore
    {
        let mut seen = vec![false; n];
        for s in 0..n {
            if cells[s] != Cell::Lake || seen[s] {
                continue;
            }
            let mut lake = vec![s];
            seen[s] = true;
            let mut i = 0;
            let mut shore = f64::INFINITY;
            while i < lake.len() {
                let c = lake[i];
                i += 1;
                for (x, _) in ring.around(c) {
                    match cells[x] {
                        Cell::Lake if !seen[x] => {
                            seen[x] = true;
                            lake.push(x);
                        }
                        Cell::Land => shore = shore.min(z[x]),
                        _ => {}
                    }
                }
            }
            let level = if shore.is_finite() { (shore - 1.0).max(1.0) } else { 1.0 };
            for c in lake {
                z[c] = level;
            }
        }
    }
    lap("湖面");
    // the rivers drawn run down to their mouths (one that ends inland goes
    // on, unseen, the way the water would, so its valley drains)
    let mut kept = 0;
    let (down, _, _) = erosion::routing(&g, &z, &landlike);
    for r in &drawn {
        let mut path = path_cells(&g, &r.pts);
        if path.len() < 2 {
            continue;
        }
        let wet = |c: usize| cells[c] != Cell::Land;
        let (a, b) = (path[0], path[path.len() - 1]);
        if (wet(a) && !wet(b)) || (wet(a) == wet(b) && z[a] < z[b]) {
            path.reverse();
        }
        if !path.iter().any(|c| wet(*c)) {
            let mut c = path[path.len() - 1];
            let mut seen = HashSet::new();
            while down[c] != usize::MAX && seen.insert(c) && seen.len() < 20_000 {
                c = down[c];
                path.push(c);
                if wet(c) {
                    break;
                }
            }
        }
        let mut level = f64::INFINITY;
        let mut cut = false;
        for &c in &path {
            match cells[c] {
                Cell::Sea => break,
                Cell::Lake => level = level.min(z[c]),
                Cell::Land => {
                    level = (level.min(z[c]) - 0.5).max(1.0);
                    z[c] = level;
                    cut = true;
                    // the valley sides
                    for (x, _) in ring.around(c) {
                        if cells[x] == Cell::Land && z[x] > level {
                            z[x] = level + (z[x] - level) * 0.6;
                        }
                    }
                }
            }
        }
        kept += usize::from(cut);
    }

    lap("已画河谷");
    // 4. the sea floor
    let d_ridge = ridges.join().expect("distances to the ridges");
    lap("洋中脊距离（余下）");
    let land_z = z;
    let z = par_map(g.w, g.h, |c| {
        if !sea[c] {
            return land_z[c];
        }
        let p = centre(&g, c);
        let v = unit(p.lon, p.lat);
        let d = d_sea[c];
        let a = if shore_of[c] == usize::MAX { 0.0 } else { active[coast_of[shore_of[c]].min(n - 1)].max(active[shore_of[c]]) };
        let shelf = (120.0 * (0.6 + 0.8 * (0.5 + 0.5 * fbm(scaled(v, 3.0), 3, seed.wrapping_add(31)))) * (1.0 - 0.75 * a)) * km;
        let mut depth = if d < shelf {
            -10.0 - 120.0 * d / shelf
        } else if d < shelf + 80.0 * km {
            -130.0 - 2900.0 * ((d - shelf) / (80.0 * km)).powf(0.8)
        } else {
            -3030.0 - 1600.0 * (1.0 - (-(d - shelf - 80.0 * km) / (400.0 * km)).exp())
        };
        depth -= 2600.0 * a * (-((d - 160.0 * km) / (60.0 * km)).powi(2)).exp();
        // a mid-ocean ridge: a broad swell, a little rough along its crest
        let crest = (-(d_ridge[c] / (450.0 * km)).powi(2)).exp();
        depth += (1700.0 + 300.0 * fbm(scaled(v, 20.0), 3, seed.wrapping_add(33))) * crest * smoothstep(300.0 * km, 900.0 * km, d);
        depth += 320.0 * fbm(scaled(v, 8.0), 4, seed.wrapping_add(32)) * smoothstep(0.0, 200.0 * km, d);
        depth.min(-1.0)
    });

    lap("海底");
    // the result as the map's terrain
    let mut d = doc.clone();
    let heights: Vec<i16> = z.iter().map(|h| h.round().clamp(-11000.0, 9000.0) as i16).collect();
    d.terrain = Some(Arc::new(Terrain::new(g.w as u32, g.h as u32, heights)));

    lap("存为地形");
    // 5. rivers the map lacks
    let mut added = Vec::new();
    if spec.rivers > 0 {
        let no_lakes: Vec<bool> = (0..n).map(|c| cells[c] == Cell::Land).collect();
        let (down, order, _) = erosion::routing(&g, &z, &landlike);
        let area = erosion::areas(&g, &down, &order, &landlike);
        let mut mouths: Vec<usize> = (0..n).filter(|c| no_lakes[*c] && (down[*c] == usize::MAX || sea[down[*c]])).collect();
        mouths.sort_by(|a, b| area[*b].total_cmp(&area[*a]));
        let largest = mouths.first().map_or(0.0, |m| area[*m]);
        let a_min = (largest * 0.02).max(1.5e10 * (km / 1000.0).powi(2));
        let mut taken: HashSet<String> = d.entities.values().map(|e| e.name.clone()).chain(d.rivers.values().map(|r| r.name.clone())).collect();
        for &mouth in &mouths {
            if added.len() >= spec.rivers || area[mouth] < 4.0 * a_min {
                break;
            }
            let mut path = vec![mouth];
            let mut c = mouth;
            while path.len() < 4000 {
                let up = ring.around(c).map(|x| x.0).filter(|x| down[*x] == c && no_lakes[*x]).max_by(|a, b| area[*a].total_cmp(&area[*b]));
                match up {
                    Some(x) if area[x] >= a_min => {
                        path.push(x);
                        c = x;
                    }
                    _ => break,
                }
            }
            if path.len() < 6 {
                continue;
            }
            let near = path.iter().filter(|c| d_river[**c] < 2.5 * g.steps(**c / g.w).1).count();
            if near * 10 > path.len() * 3 {
                continue;
            }
            path.reverse();
            let mut pts: Vec<LonLat> = path.iter().map(|c| centre(&g, *c)).collect();
            if down[mouth] != usize::MAX {
                let (a, b) = (centre(&g, mouth), centre(&g, down[mouth]));
                pts.push(LonLat::new(geom::wrap_lon(a.lon + geom::lon_delta(a.lon, b.lon) * 0.5), (a.lat + b.lat) * 0.5));
            }
            let pts = crate::smooth::natural(&chaikin(&chaikin(&pts)), false, 0.1, seed.wrapping_add(mouth as u64));
            let owner = d.owner.get(&d.topo.face_at(centre(&g, mouth))).copied();
            let style = owner.and_then(|o| d.name_style_for(o)).unwrap_or(NameStyle::Huaxia);
            // (not one that says its kind twice, as 安江江)
            let name = names::unique(style, NameKind::River, 6, seed.wrapping_add(mouth as u64), &taken)
                .into_iter()
                .find(|n| {
                    let c: Vec<char> = n.chars().collect();
                    c.len() < 2 || c[c.len() - 1] != c[c.len() - 2]
                })
                .unwrap_or_else(|| format!("河流{}", added.len() + 1));
            taken.insert(name.clone());
            let id = LineId(d.topo.alloc());
            let many = pts.len();
            d.rivers.insert(id, LineFeature { name: name.clone(), pts, route: None, legend: String::new(), show_name: false, hidden: false });
            if (3..=2000).contains(&many) {
                let _ = d.curve_from_points(id, true);
            }
            added.push(name);
        }
    }

    lap("补充河流");
    // the climate on the new ground
    if spec.climate {
        let mut project = doc.climate.as_deref().cloned().unwrap_or_else(|| Project { visible: false, ..Default::default() });
        let ground = crate::climate::sample(&d, &project.surface_edits, project.background);
        let scenario = Scenario::new(project.settings.clone(), d.year, project.region, &ground)?;
        project.current = Some(Arc::new(scenario));
        project.selected = None;
        d.climate = Some(Arc::new(project));
    }

    lap("气候");
    // the report
    let mut land_area = 0.0;
    let (mut sum, mut high, mut deep, mut mountains) = (0.0, f64::MIN, 0.0f64, 0.0);
    for c in 0..n {
        if landlike[c] {
            let a = ring.area(c);
            land_area += a;
            sum += z[c] * a;
            high = high.max(z[c]);
            if z[c] > 1500.0 {
                mountains += a;
            }
        } else {
            deep = deep.min(z[c]);
        }
    }
    let report = GeoReport {
        grid: [g.w, g.h],
        land_km2: land_area / 1e6,
        highest_m: high,
        mean_m: sum / land_area.max(1.0),
        deepest_m: deep,
        mountain_share: mountains / land_area.max(1.0),
        from_map: feats.len(),
        rivers_kept: kept,
        rivers_added: added,
        climate: spec.climate,
        ms: t0.elapsed().as_secs_f64() * 1e3,
        phases,
    };
    Ok((d, report))
}

/// A number in 0–1 for each place (a hash).
fn jitter(c: u64, seed: u64) -> f64 {
    let mut x = c.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ seed.wrapping_mul(0xD1B5_4A32_D192_ED03);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// A line with its corners cut (Chaikin), ends kept.
fn chaikin(pts: &[LonLat]) -> Vec<LonLat> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = vec![pts[0]];
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let dl = geom::lon_delta(a.lon, b.lon);
        let at = |t: f64| LonLat::new(geom::wrap_lon(a.lon + dl * t), a.lat + (b.lat - a.lat) * t);
        out.push(at(0.25));
        out.push(at(0.75));
    }
    out.push(pts[pts.len() - 1]);
    out
}

impl GeoReport {
    /// In a line (Chinese).
    pub fn summary(&self) -> String {
        let mut s = format!(
            "地形 {}×{}：最高 {:.0} m，陆地平均 {:.0} m，海拔 1500 m 以上占 {:.0}%，最深 {:.0} m",
            self.grid[0],
            self.grid[1],
            self.highest_m,
            self.mean_m,
            self.mountain_share * 100.0,
            self.deepest_m
        );
        if self.from_map > 0 {
            s += &format!("；依地图上的 {} 处山峰、山脉与山地", self.from_map);
        }
        if self.rivers_kept > 0 {
            s += &format!("；{} 条已画河流顺谷入海", self.rivers_kept);
        }
        if !self.rivers_added.is_empty() {
            s += &format!("；新增河流 {}", self.rivers_added.join("、"));
        }
        if self.climate {
            s += "；已计算气候";
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbol::MapSymbol;

    /// Two continents across an ocean, a lake in one, a river drawn.
    fn world() -> Document {
        let mut d = Document::new("测试", 6371.0);
        let sq = |x0: f64, y0: f64, x1: f64, y1: f64| vec![LonLat::new(x0, y0), LonLat::new(x1, y0), LonLat::new(x1, y1), LonLat::new(x0, y1)];
        d.add_ring_face(&sq(-60.0, -30.0, -10.0, 40.0), FaceKind::Land).unwrap();
        d.add_ring_face(&sq(20.0, -20.0, 70.0, 45.0), FaceKind::Land).unwrap();
        d = crate::overlay::apply(&d, &sq(30.0, 20.0, 34.0, 24.0), crate::overlay::DrawIntent::CarveWater).unwrap().0;
        let river = LineId(d.topo.alloc());
        let pts = vec![LonLat::new(-40.0, 30.0), LonLat::new(-30.0, 20.0), LonLat::new(-20.0, 15.0), LonLat::new(-8.0, 12.0)];
        d.rivers.insert(river, LineFeature { name: "长河".into(), pts, route: None, legend: String::new(), show_name: false, hidden: false });
        d
    }

    fn quick() -> GeoSpec {
        GeoSpec { per_degree: 1, climate: false, ..Default::default() }
    }

    #[test]
    fn the_coasts_stay_where_they_are_and_the_sea_floor_deepens_offshore() {
        let d = world();
        let (out, rep) = generate(&d, &quick()).unwrap();
        let t = out.terrain.as_ref().unwrap();
        let g = Globe { w: t.w as usize, h: t.h as usize, radius_m: 6.371e6 };
        let cells = classify(&d, &g);
        for (c, kind) in cells.iter().enumerate() {
            let h = t.heights[c];
            match kind {
                Cell::Land | Cell::Lake => assert!(h >= 1, "land below the sea at {:?}: {h}", centre(&g, c)),
                Cell::Sea => assert!(h <= -1, "sea above it at {:?}: {h}", centre(&g, c)),
            }
        }
        assert!(rep.highest_m > 2000.0 && rep.highest_m <= 6001.0, "{rep:?}");
        // mostly low land, as on Earth (mean 840 m, a tenth or so above 1500 m)
        assert!(rep.mean_m > 200.0 && rep.mean_m < 1300.0, "{rep:?}");
        assert!(rep.mountain_share > 0.03 && rep.mountain_share < 0.35, "{rep:?}");
        // the shelf is shallow, the middle of the ocean deep
        assert!(t.at(-9.5, 0.0) > -400.0, "{}", t.at(-9.5, 0.0));
        assert!(t.at(5.0, 0.0) < -2000.0, "{}", t.at(5.0, 0.0));
        // nothing drawn moved
        assert_eq!(out.topo.faces.len(), d.topo.faces.len());
        assert_eq!(out.rivers.len(), d.rivers.len());
        // the same seed, the same ground
        let again = generate(&d, &quick()).unwrap().0;
        assert_eq!(again.terrain.as_ref().unwrap().heights, t.heights);
    }

    /// The figures at the usual grid (run by hand: `-- --ignored --nocapture`).
    #[test]
    #[ignore = "manual: prints the figures of the usual grid"]
    fn figures_at_a_quarter_degree() {
        let (_, rep) = generate(&world(), &GeoSpec { climate: false, ..Default::default() }).unwrap();
        println!("{rep:?}");
    }

    #[test]
    fn a_river_drawn_runs_downhill_and_a_lake_is_level() {
        let d = world();
        let (out, rep) = generate(&d, &quick()).unwrap();
        assert_eq!(rep.rivers_kept, 1);
        let t = out.terrain.as_ref().unwrap();
        let g = Globe { w: t.w as usize, h: t.h as usize, radius_m: 6.371e6 };
        let r = d.rivers.values().next().unwrap();
        let path: Vec<usize> = path_cells(&g, &r.pts).into_iter().filter(|c| t.heights[*c] > 0).collect();
        for w in path.windows(2) {
            assert!(t.heights[w[1]] <= t.heights[w[0]], "the river climbs: {} → {}", t.heights[w[0]], t.heights[w[1]]);
        }
        let lake = [cell_of(&g, LonLat::new(31.5, 21.5)), cell_of(&g, LonLat::new(32.5, 22.5))];
        assert_eq!(t.heights[lake[0]], t.heights[lake[1]], "a lake is level");
    }

    #[test]
    fn peaks_and_ranges_drawn_raise_the_ground() {
        let mut d = world();
        let plain = generate(&d, &quick()).unwrap().0;
        let at = LonLat::new(50.0, 10.0);
        let id = LineId(d.topo.alloc());
        d.symbols.insert(id, MapSymbol::new(SymbolKind::Peak, at));
        let range = LineId(d.topo.alloc());
        let style = crate::doc::RouteStyle { deco: Deco::Peaks, ..crate::roads::road_style() };
        d.rivers.insert(range, LineFeature { name: "大岭".into(), pts: vec![LonLat::new(-50.0, -20.0), LonLat::new(-45.0, 0.0)], route: Some(style), legend: String::new(), show_name: false, hidden: false });
        let (out, rep) = generate(&d, &quick()).unwrap();
        assert_eq!(rep.from_map, 2);
        let (a, b) = (plain.terrain.unwrap(), out.terrain.unwrap());
        assert!(b.at(at.lon, at.lat) > a.at(at.lon, at.lat) + 300.0, "{} → {}", a.at(at.lon, at.lat), b.at(at.lon, at.lat));
        assert!(b.at(-47.5, -10.0) > a.at(-47.5, -10.0) + 300.0, "{} → {}", a.at(-47.5, -10.0), b.at(-47.5, -10.0));
    }

    #[test]
    fn rivers_are_added_where_none_are_drawn_and_the_climate_is_worked_out() {
        let d = world();
        let (out, rep) = generate(&d, &GeoSpec { per_degree: 1, rivers: 3, climate: true, ..Default::default() }).unwrap();
        assert!(!rep.rivers_added.is_empty(), "{rep:?}");
        assert_eq!(out.rivers.len(), d.rivers.len() + rep.rivers_added.len());
        let t = out.terrain.as_ref().unwrap();
        for r in out.rivers.values().filter(|r| r.name != "长河") {
            let (a, b) = (r.pts[0], r.pts[r.pts.len() - 1]);
            assert!(t.at(a.lon, a.lat) > t.at(b.lon, b.lat), "{}: from {} to {}", r.name, t.at(a.lon, a.lat), t.at(b.lon, b.lat));
        }
        let climate = out.climate.as_ref().expect("a climate");
        assert!(climate.current.is_some() && !climate.visible);
        // drawn in natural colours from that climate: several kinds of ground
        let mut shown = out.clone();
        shown.style.relief.mode = crate::relief::ReliefMode::Natural;
        let r = crate::relief::rasters(&shown).unwrap();
        assert!(!r.no_climate && r.classes.len() >= 3, "{:?}", r.classes);
        assert!(generate(&Document::new("空", 6371.0), &quick()).is_err(), "no land, nothing to fit");
    }
}

#[cfg(test)]
mod timing {
    /// Time taken by each part (run by hand: `-- --ignored timing --nocapture`).
    #[test]
    #[ignore = "manual: timings"]
    fn timing() {
        use super::*;
        {
            // one pass of the drainage on the fine grid
            let g = Globe { w: 2880, h: 1440, radius_m: 6.371e6 };
            let n = g.w * g.h;
            let land: Vec<bool> = (0..n).map(|c| jitter(c as u64 / 97, 3) < 0.35 || (c % g.w) < g.w / 3).collect();
            let z: Vec<f64> = (0..n).map(|c| if land[c] { 100.0 + 900.0 * jitter(c as u64, 1) } else { -1.0 }).collect();
            let t = std::time::Instant::now();
            let (down, order, _) = erosion::routing(&g, &z, &land);
            let tr = t.elapsed().as_secs_f64() * 1e3;
            let t = std::time::Instant::now();
            let a = erosion::areas(&g, &down, &order, &land);
            println!("fine grid, {} land: routing {tr:.0} ms, areas {:.0} ms ({})", order.len(), t.elapsed().as_secs_f64() * 1e3, a.len());
            // a surface with no pits: each place a little above where it drains
            let mut z2 = vec![-1.0; n];
            for &c in &order {
                z2[c] = if down[c] == usize::MAX || !land[down[c]] { 1.0 } else { z2[down[c]] + 1.0 };
            }
            for _ in 0..2 {
                let t = std::time::Instant::now();
                let (_, o2, _) = erosion::routing(&g, &z2, &land);
                println!("  no pits: routing {:.0} ms ({})", t.elapsed().as_secs_f64() * 1e3, o2.len());
            }
            let t = std::time::Instant::now();
            erosion::carve(&g, &mut z2.clone(), &land, &vec![1.0; n], &erosion::Spec { iterations: 4, strength: 1.0, measure: false, ..Default::default() });
            println!("  carve, 4 passes: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        }
        let demo = crate::sample::demo_world();
        for per in [4u32, 8] {
            let t = std::time::Instant::now();
            let (mut d, rep) = generate(&demo, &GeoSpec { per_degree: per, rivers: 6, climate: true, ..Default::default() }).unwrap();
            println!("per_degree {per}: generate {:.0} ms (report {:.0} ms)", t.elapsed().as_secs_f64() * 1e3, rep.ms);
            println!("  {}", rep.phases.iter().map(|(n, ms)| format!("{n} {ms:.0}")).collect::<Vec<_>>().join(" · "));
            for mode in [crate::relief::ReliefMode::Hypsometric, crate::relief::ReliefMode::Natural] {
                d.style.relief.mode = mode;
                let t = std::time::Instant::now();
                let w = crate::relief::water_mask(&d, d.terrain.as_ref().unwrap().w as usize, d.terrain.as_ref().unwrap().h as usize);
                let tw = t.elapsed().as_secs_f64() * 1e3;
                let t = std::time::Instant::now();
                let r = crate::relief::rasters_of(d.terrain.as_ref().unwrap(), d.climate.as_ref().and_then(|c| c.shown()).map(|s| &**s), Some(&w), &d.style.relief, 0.6, 6371.0);
                println!("  {:?}: water mask {tw:.0} ms, rasters {:.0} ms ({})", mode, t.elapsed().as_secs_f64() * 1e3, r.is_some());
            }
        }
    }
}
