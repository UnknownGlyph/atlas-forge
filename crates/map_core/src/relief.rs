//! The terrain drawn as on a standard physical map: the land in layered
//! tints by height (green lowlands, yellow and brown uplands, white
//! summits), in natural colours (forest, steppe, desert, tundra and ice,
//! from the climate at each place's own height), or in the climate's
//! Köppen classes; the sea in blues that deepen with the depth. Hill
//! shading is baked in. The land and the sea are separate pictures: the
//! sea goes under the land's fills, the land over them, kept a cell inside
//! the coast so no tint spills into the sea.

use crate::climate::{koppen, Field, Period, Scenario};
use crate::doc::Document;
use crate::terrain::Terrain;
use serde::{Deserialize, Serialize};

/// How the land is coloured.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReliefMode {
    /// Not at all (the political map; hill shading alone, if any).
    #[default]
    None,
    /// Layered tints by height.
    Hypsometric,
    /// The colours of the ground cover the climate allows.
    Natural,
    /// The Köppen climate classes.
    Climate,
}

impl ReliefMode {
    pub const ALL: [ReliefMode; 4] = [ReliefMode::None, ReliefMode::Hypsometric, ReliefMode::Natural, ReliefMode::Climate];
    pub fn label(self) -> &'static str {
        match self {
            ReliefMode::None => "政区",
            ReliefMode::Hypsometric => "分层设色",
            ReliefMode::Natural => "自然色",
            ReliefMode::Climate => "气候类型",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            ReliefMode::None => "none",
            ReliefMode::Hypsometric => "hypsometric",
            ReliefMode::Natural => "natural",
            ReliefMode::Climate => "climate",
        }
    }
    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.key() == s)
    }
}

/// The map's relief colouring (part of its style).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Relief {
    pub mode: ReliefMode,
    /// How much the tints cover the countries' colours, 0–1.
    pub opacity: f32,
    /// The sea in depth tints too.
    pub sea: bool,
}

impl Default for Relief {
    fn default() -> Self {
        Self { mode: ReliefMode::None, opacity: 0.85, sea: true }
    }
}

impl Relief {
    pub fn on(&self) -> bool {
        self.mode != ReliefMode::None && self.opacity > 0.0
    }
}

/// Heights (m) and colours of the land's layered tints, after the usual
/// conventions of topographic maps.
pub const LAND_STOPS: [(f64, [u8; 3]); 19] = [
    (0.0, [172, 208, 165]),
    (50.0, [148, 191, 139]),
    (200.0, [168, 198, 143]),
    (400.0, [189, 204, 150]),
    (600.0, [209, 215, 171]),
    (800.0, [225, 228, 181]),
    (1000.0, [239, 235, 192]),
    (1300.0, [232, 225, 182]),
    (1600.0, [222, 214, 163]),
    (1900.0, [211, 202, 157]),
    (2300.0, [202, 185, 130]),
    (2700.0, [195, 167, 107]),
    (3100.0, [185, 152, 90]),
    (3600.0, [170, 135, 83]),
    (4100.0, [172, 154, 124]),
    (4600.0, [186, 174, 154]),
    (5100.0, [202, 195, 184]),
    (5600.0, [224, 222, 216]),
    (6300.0, [245, 244, 242]),
];

/// Depths (m, negative) and colours of the sea's tints.
pub const SEA_STOPS: [(f64, [u8; 3]); 9] = [
    (0.0, [216, 242, 254]),
    (-200.0, [198, 236, 255]),
    (-1000.0, [185, 227, 255]),
    (-2000.0, [172, 219, 251]),
    (-3000.0, [161, 210, 247]),
    (-4000.0, [150, 201, 240]),
    (-5000.0, [141, 193, 234]),
    (-6000.0, [132, 185, 227]),
    (-8000.0, [113, 171, 216]),
];

fn ramp(stops: &[(f64, [u8; 3])], h: f64) -> [f64; 3] {
    let up = stops.len() > 1 && stops[1].0 > stops[0].0;
    let before = |a: f64, b: f64| if up { a <= b } else { a >= b };
    if before(h, stops[0].0) {
        return stops[0].1.map(f64::from);
    }
    for w in stops.windows(2) {
        if before(h, w[1].0) {
            let t = (h - w[0].0) / (w[1].0 - w[0].0);
            return std::array::from_fn(|k| f64::from(w[0].1[k]) * (1.0 - t) + f64::from(w[1].1[k]) * t);
        }
    }
    stops[stops.len() - 1].1.map(f64::from)
}

/// The land's tint at a height.
pub fn land_tint(h: f64) -> [u8; 3] {
    ramp(&LAND_STOPS, h).map(|v| v.round() as u8)
}

/// The sea's tint at a depth.
pub fn sea_tint(h: f64) -> [u8; 3] {
    ramp(&SEA_STOPS, h).map(|v| v.round() as u8)
}

/// The natural colour of each Köppen class (in [`koppen::CODES`] order):
/// rain forest, savanna, desert, steppe, Mediterranean scrub, temperate
/// and boreal forest, tundra, ice.
pub const NATURAL: [[u8; 3]; 30] = [
    [78, 132, 72],   // Af
    [96, 142, 78],   // Am
    [158, 172, 100], // Aw
    [234, 216, 170], // BWh
    [218, 206, 168], // BWk
    [205, 192, 130], // BSh
    [192, 188, 142], // BSk
    [170, 172, 112], // Csa
    [150, 166, 106], // Csb
    [140, 160, 112], // Csc
    [132, 164, 96],  // Cwa
    [124, 160, 98],  // Cwb
    [130, 156, 108], // Cwc
    [118, 160, 92],  // Cfa
    [128, 166, 104], // Cfb
    [138, 160, 116], // Cfc
    [150, 162, 110], // Dsa
    [136, 156, 106], // Dsb
    [118, 140, 104], // Dsc
    [116, 134, 108], // Dsd
    [126, 158, 98],  // Dwa
    [116, 150, 98],  // Dwb
    [100, 132, 98],  // Dwc
    [104, 128, 104], // Dwd
    [124, 158, 100], // Dfa
    [112, 150, 100], // Dfb
    [92, 126, 96],   // Dfc
    [98, 122, 102],  // Dfd
    [176, 174, 152], // ET
    [244, 246, 250], // EF
];

/// The legend's height classes (lower bound, colour).
pub fn legend_heights() -> Vec<(f64, [u8; 3])> {
    [0.0, 200.0, 500.0, 1000.0, 2000.0, 3000.0, 4000.0, 5000.0].into_iter().map(|h| (h, land_tint(h + 1.0))).collect()
}

/// How lit each cell is against a light from the north-west: below 0 in
/// shadow, above 0 lit (about −1–1), as in [`Terrain::shade`].
fn lighting(t: &Terrain, radius_km: f64, sea_too: bool) -> Vec<f32> {
    let (w, h) = (t.w as usize, t.h as usize);
    let mut out = vec![0.0f32; w * h];
    if w < 3 || h < 3 {
        return out;
    }
    let r = radius_km * 1000.0;
    let dy = std::f64::consts::PI * r / h as f64;
    let dx: Vec<f64> = (0..h).map(|j| (90.0 - (j as f64 + 0.5) * 180.0 / h as f64).to_radians().cos().max(0.02) * std::f64::consts::TAU * r / w as f64).collect();
    let z = |i: usize, j: usize| f64::from(t.heights[j * w + i]);
    let slope = |i: usize, j: usize| {
        let (east, west) = ((i + 1) % w, (i + w - 1) % w);
        let gx = (z(east, j) - z(west, j)) / (2.0 * dx[j]);
        let gy = (z(i, j.saturating_sub(1)) - z(i, (j + 1).min(h - 1))) / (2.0 * dy);
        (gx, gy)
    };
    let mut steep: Vec<f64> = Vec::new();
    for j in 0..h {
        for i in (0..w).step_by(2) {
            if t.heights[j * w + i] > 0 {
                let (gx, gy) = slope(i, j);
                steep.push(gx.hypot(gy));
            }
        }
    }
    if steep.is_empty() {
        return out;
    }
    let rank = steep.len() * 95 / 100;
    let p95 = steep.select_nth_unstable_by(rank, f64::total_cmp).1.max(1e-6);
    let light = [-1.0f64, 1.0, 1.4];
    let ln = (light[0] * light[0] + light[1] * light[1] + light[2] * light[2]).sqrt();
    let flat = light[2] / ln;
    for j in 0..h {
        for i in 0..w {
            let land = t.heights[j * w + i] > 0;
            if !land && !sea_too {
                continue;
            }
            // the sea floor faintly
            let (k, soft) = if land { (1.2 / p95, 1.0) } else { (1.0 / p95, 0.3) };
            let (gx, gy) = slope(i, j);
            let n = [-gx * k, -gy * k, 1.0];
            let nn = (n[0] * n[0] + n[1] * n[1] + 1.0).sqrt();
            let lit = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]) / (nn * ln);
            out[j * w + i] = ((lit - flat) * soft) as f32;
        }
    }
    out
}

fn shade(c: [f64; 3], lit: f32, strength: f32) -> [u8; 3] {
    let d = f64::from(lit * strength);
    if d < 0.0 {
        // shadow: towards a warm dark
        let a = (-d * 1.6).min(0.6);
        [c[0] * (1.0 - a) + 40.0 * a, c[1] * (1.0 - a) + 34.0 * a, c[2] * (1.0 - a) + 30.0 * a].map(|v| v.round().clamp(0.0, 255.0) as u8)
    } else {
        let a = (d * 1.2).min(0.4);
        [c[0] * (1.0 - a) + 255.0 * a, c[1] * (1.0 - a) + 252.0 * a, c[2] * (1.0 - a) + 240.0 * a].map(|v| v.round().clamp(0.0, 255.0) as u8)
    }
}

/// The climate at a place, its temperatures brought to `height` (6.5 °C
/// a kilometre) — monthly temperatures and rain, bilinear between the
/// model's cells.
fn climate_at(s: &Scenario, lon: f64, lat: f64, height: f64) -> ([f64; 12], [f64; 12]) {
    use crate::climate::{H, W};
    let fx = (lon + 180.0) / 360.0 * W as f64 - 0.5;
    let fy = (90.0 - lat) / 180.0 * H as f64 - 0.5;
    let (x0, y0) = (fx.floor(), fy.floor().clamp(0.0, (H - 1) as f64));
    let (tx, ty) = (fx - x0, (fy - y0).clamp(0.0, 1.0));
    let cell = |x: f64, y: f64| (y.clamp(0.0, (H - 1) as f64) as usize) * W + (x as i64).rem_euclid(W as i64) as usize;
    let corners = [(cell(x0, y0), (1.0 - tx) * (1.0 - ty)), (cell(x0 + 1.0, y0), tx * (1.0 - ty)), (cell(x0, y0 + 1.0), (1.0 - tx) * ty), (cell(x0 + 1.0, y0 + 1.0), tx * ty)];
    let mut temp = [0.0; 12];
    let mut rain = [0.0; 12];
    let mut ground = 0.0;
    for (i, k) in corners {
        ground += f64::from(s.cells[i].ground.height.max(0.0)) * k;
        for m in 0..12 {
            temp[m] += f64::from(s.value(i, Field::Temperature, Period::Month(m as u8))) * k;
            rain[m] += f64::from(s.value(i, Field::Rain, Period::Month(m as u8))) * k;
        }
    }
    let lapse = 0.0065 * (height - ground);
    for t in &mut temp {
        *t -= lapse;
    }
    (temp, rain)
}

/// The two pictures (global, equirectangular, the terrain's size): the
/// land's tints (clear at sea and along the coast) and the sea's (opaque).
pub struct Rasters {
    pub w: u32,
    pub h: u32,
    pub land: Vec<u8>,
    pub sea: Option<Vec<u8>>,
    /// The Köppen classes covering at least a hundredth of the land, the
    /// widest first, at most 12 (for the key), when drawn by climate.
    pub classes: Vec<usize>,
    /// The natural or climate colours had no climate to go by.
    pub no_climate: bool,
}

/// The map's relief as pictures (`None`: no terrain, or no relief).
pub fn rasters(doc: &Document) -> Option<Rasters> {
    let t = doc.terrain.as_deref()?;
    if !doc.style.relief.on() {
        return None;
    }
    let scenario = doc.climate.as_deref().and_then(|p| p.shown()).map(|s| &**s);
    let water = water_mask(doc, t.w as usize, t.h as usize);
    rasters_of(t, scenario, Some(&water), &doc.style.relief, doc.style.hillshade, doc.radius())
}

/// Where the map has water (sea, lakes) at the centres of a global grid's
/// cells, as drawn: the land's tints keep off it even where the heights
/// were made before the coast was redrawn.
pub fn water_mask(doc: &Document, w: usize, h: usize) -> Vec<bool> {
    water_mask_of(&doc.topo, w, h)
}

/// As [`water_mask`], from the map's shapes alone (all it depends on).
pub fn water_mask_of(topo: &crate::topo::Topology, w: usize, h: usize) -> Vec<bool> {
    use crate::topo::{FaceKind, BACKGROUND};
    let centre = |c: usize| crate::geom::LonLat::new(-180.0 + ((c % w) as f64 + 0.5) * 360.0 / w as f64, 90.0 - ((c / w) as f64 + 0.5) * 180.0 / h as f64);
    let faces = crate::environment::face_grid::sample(topo, w, h, centre);
    let bg = topo.faces.get(&BACKGROUND).map_or(FaceKind::Water, |f| f.kind);
    // a face's kind looked up once per run of cells, not once per cell
    let mut last = (BACKGROUND, bg);
    faces
        .iter()
        .map(|f| {
            if *f != last.0 {
                last = (*f, if *f == BACKGROUND { bg } else { topo.faces.get(f).map_or(bg, |x| x.kind) });
            }
            last.1 != FaceKind::Land
        })
        .collect()
}

/// As [`rasters`], from the parts it is drawn from (to work in the
/// background without the whole map); `water` from [`water_mask`].
pub fn rasters_of(t: &Terrain, scenario: Option<&Scenario>, water: Option<&[bool]>, r: &Relief, hillshade: f32, radius_km: f64) -> Option<Rasters> {
    if !r.on() {
        return None;
    }
    let water = water.filter(|m| m.len() == t.heights.len());
    let dry = |c: usize| t.heights[c] > 0 && water.is_none_or(|m| !m[c]);
    let (w, h) = (t.w as usize, t.h as usize);
    let mode = match (r.mode, scenario) {
        (ReliefMode::Natural | ReliefMode::Climate, None) => ReliefMode::Hypsometric,
        (m, _) => m,
    };
    let lit = lighting(t, radius_km, r.sea);
    let strength = hillshade.clamp(0.0, 1.0);
    let alpha = (r.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    // each cell alone (its colour, and its climate class or 255), shared
    // among the processors
    const NONE: u8 = 255;
    let cells: Vec<([u8; 4], u8)> = crate::geogen::par_map(w, h, |c| {
        let (i, j) = (c % w, c / w);
        let lat = 90.0 - (j as f64 + 0.5) * 180.0 / h as f64;
        {
            let z = f64::from(t.heights[c]);
            if !dry(c) {
                return ([0; 4], NONE);
            }
            // a cell inside the coast: land here and all round
            let inner = (j > 0 && j + 1 < h)
                && [(-1i64, -1i64), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)].iter().all(|(di, dj)| {
                    let x = (i as i64 + di).rem_euclid(w as i64) as usize;
                    let y = (j as i64 + dj) as usize;
                    dry(y * w + x)
                });
            if !inner {
                return ([0; 4], NONE);
            }
            let mut class = NONE;
            let colour = match (mode, scenario) {
                (ReliefMode::Natural | ReliefMode::Climate, Some(s)) => {
                    let lon = -180.0 + (i as f64 + 0.5) * 360.0 / w as f64;
                    let (temp, rain) = climate_at(s, lon, lat, z);
                    let k = koppen::classify(&temp, &rain, lat >= 0.0).min(29);
                    class = k as u8;
                    if mode == ReliefMode::Climate {
                        koppen::COLOURS[k].map(f64::from)
                    } else {
                        // bare rock high up where nothing grows thick
                        let base = NATURAL[k].map(f64::from);
                        let rock = [168.0, 156.0, 138.0];
                        let bare = if k >= 28 { 0.0 } else { smoothstep(2600.0, 4200.0, z) * 0.6 };
                        std::array::from_fn(|n| base[n] * (1.0 - bare) + rock[n] * bare)
                    }
                }
                _ => ramp(&LAND_STOPS, z),
            };
            let rgb = shade(colour, lit[c], strength);
            ([rgb[0], rgb[1], rgb[2], alpha], class)
        }
    });
    let mut land = vec![0u8; w * h * 4];
    let mut found = [0usize; 30];
    let mut land_cells = 0usize;
    for (px, (rgba, class)) in land.as_chunks_mut::<4>().0.iter_mut().zip(&cells) {
        px.copy_from_slice(rgba);
        if *class != NONE {
            found[*class as usize] += 1;
            land_cells += 1;
        }
    }
    drop(cells);
    let sea = r.sea.then(|| {
        let mut px = vec![0u8; w * h * 4];
        for c in 0..w * h {
            let z = f64::from(t.heights[c]);
            // under the land the shallowest blue, so the coast blends into it
            let rgb = if z <= 0.0 { shade(ramp(&SEA_STOPS, z), lit[c], strength) } else { SEA_STOPS[0].1 };
            px[c * 4..c * 4 + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        px
    });
    // the classes that cover a share of the land worth a place in the key,
    // the widest first
    let mut classes: Vec<usize> = (0..30).filter(|k| found[*k] > 0 && found[*k] * 100 >= land_cells).collect();
    classes.sort_by_key(|k| std::cmp::Reverse(found[*k]));
    classes.truncate(12);
    Some(Rasters { w: t.w, h: t.h, land, sea, classes, no_climate: mode != r.mode })
}

fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A country's colour under the relief: mixed towards the lowland tint as
/// far as the relief covers it (the coastal strip the land picture leaves
/// shows this colour).
pub fn under_relief(style: &crate::doc::Style, c: [u8; 4]) -> [u8; 4] {
    let r = &style.relief;
    if !r.on() {
        return c;
    }
    let k = r.opacity.clamp(0.0, 1.0);
    let low = LAND_STOPS[1].1;
    let m = |a: u8, b: u8| (f32::from(a) * (1.0 - k) + f32::from(b) * k).round() as u8;
    [m(c[0], low[0]), m(c[1], low[1]), m(c[2], low[2]), c[3]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn tints_go_green_to_brown_to_white_and_pale_to_deep_blue() {
        let (low, mid, high, top) = (land_tint(20.0), land_tint(1500.0), land_tint(3500.0), land_tint(7000.0));
        assert!(low[1] > low[0] && low[1] > low[2], "lowlands green: {low:?}");
        assert!(mid[0] > low[0], "uplands yellower: {mid:?}");
        assert!(high[0] > high[2] + 60, "mountains brown: {high:?}");
        assert!(top.iter().all(|v| *v > 235), "summits white: {top:?}");
        let (shallow, deep) = (sea_tint(-50.0), sea_tint(-6000.0));
        assert!(shallow[0] > deep[0] && shallow[2] >= deep[2] && deep[2] > deep[0] + 60, "{shallow:?} {deep:?}");
        assert_eq!(ReliefMode::from_key("natural"), Some(ReliefMode::Natural));
    }

    #[test]
    fn the_land_picture_keeps_inside_the_coast_and_the_sea_is_whole() {
        let (w, h) = (36u32, 18u32);
        // land in the middle columns, sea elsewhere
        let heights: Vec<i16> = (0..w * h).map(|k| if (12..24).contains(&(k % w)) && (4..14).contains(&(k / w)) { 800 } else { -3000 }).collect();
        let mut d = Document::new("t", 6371.0);
        let t = Terrain::new(w, h, heights);
        d.terrain = Some(Arc::new(t.clone()));
        assert!(rasters(&d).is_none(), "no relief asked for");
        d.style.relief.mode = ReliefMode::Natural;
        // a map with no land drawn: no tints on its water, whatever the heights
        assert!(rasters(&d).unwrap().land.as_chunks::<4>().0.iter().all(|p| p[3] == 0));
        let r = rasters_of(&t, None, None, &d.style.relief, 0.6, 6371.0).unwrap();
        assert!(r.no_climate, "natural colours fall back to the height tints without a climate");
        let px = |v: &[u8], i: u32, j: u32| v[((j * w + i) * 4) as usize..((j * w + i) * 4 + 4) as usize].to_vec();
        assert_eq!(px(&r.land, 12, 8)[3], 0, "the coastal cell is left to the country's colour");
        assert!(px(&r.land, 18, 8)[3] > 200);
        assert_eq!(px(&r.land, 2, 8)[3], 0);
        let sea = r.sea.unwrap();
        assert_eq!(px(&sea, 2, 8)[3], 255);
        // flat sea floor: its depth's tint, unshaded
        assert_eq!(px(&sea, 2, 8)[..3], sea_tint(-3000.0));
        // and a lake drawn in the land's middle keeps its own colour
        let mut water = vec![false; (w * h) as usize];
        water[(8 * w + 18) as usize] = true;
        let lake = rasters_of(&t, None, Some(&water), &d.style.relief, 0.6, 6371.0).unwrap();
        assert_eq!(px(&lake.land, 18, 8)[3], 0);
        assert_eq!(px(&lake.land, 17, 8)[3], 0, "nor its shore");
        assert!(px(&lake.land, 15, 8)[3] > 200);
        d.style.relief.opacity = 0.0;
        assert!(rasters(&d).is_none());
    }
}
