//! Filling what is circled: an outline drawn on the map is first looked at
//! ([`survey`]: how much of it is land, whose, which cities, rivers and
//! town plans lie in it, how high it is when the map has terrain), which
//! gives what would suit it, best first; then it is filled ([`generate`])
//! with that and the figures that go with it:
//!
//! - **a town** on the land part of a small outline (streets, blocks,
//!   buildings: [`crate::urban::fill`]); its residents become the
//!   population of the city there, or of a new one;
//! - **islands** in the water part: one main island and smaller ones, with
//!   natural coasts;
//! - **settlements** on the land part of a large outline: towns placed by
//!   how good the ground is (near coasts and rivers, low and not too far
//!   north or south) and kept apart as market towns are (central-place
//!   spacing after Christaller, 1933), peopled by the land's carrying
//!   capacity, the urban share split by rank and size (Zipf's rule), named
//!   in the owner's style and joined by roads;
//! - **a lake** in the middle of the land part;
//! - **forest or mountains** as a hatched area over the land part.
//!
//! Everything is rules with stated assumptions, deterministic for a seed;
//! nothing is learnt. The result is a new document, so it can be shown
//! before it is applied.

use crate::doc::{Document, EntityId, EntityKind, FieldKind, Value as FieldValue};
use crate::geom::{self, LonLat, P2};
use crate::names::{NameKind, NameStyle};
use crate::overlay::{apply_smooth, DrawIntent};
use crate::sample::Rng;
use crate::topo::FaceKind;
use crate::urban::{self, FillSpec, Plane, UrbanStats};
use geo::{BooleanOps, LineString, MultiLineString, Polygon};
use serde::{Deserialize, Serialize};

/// What an outline can be filled with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Town,
    Islands,
    Settlements,
    Lake,
    Wilds,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Town, Kind::Islands, Kind::Settlements, Kind::Lake, Kind::Wilds];
    pub fn name(self) -> &'static str {
        match self {
            Kind::Town => "城镇",
            Kind::Islands => "岛屿",
            Kind::Settlements => "聚落与道路",
            Kind::Lake => "湖泊",
            Kind::Wilds => "林地或山地",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Kind::Town => "town",
            Kind::Islands => "islands",
            Kind::Settlements => "settlements",
            Kind::Lake => "lake",
            Kind::Wilds => "wilds",
        }
    }
    pub fn from_key(k: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|x| x.key() == k)
    }
}

/// Outlines at most this large (km²) suggest a town first.
pub const TOWN_KM2: f64 = 60.0;

/// What an outline holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Survey {
    pub area_km2: f64,
    /// Share of the outline that is land.
    pub land: f64,
    /// Land by owner (none: unclaimed), as shares of the land, largest first.
    pub owners: Vec<(Option<EntityId>, f64)>,
    pub cities: Vec<EntityId>,
    /// Rivers that run through it.
    pub rivers: usize,
    /// Items of the town plan inside.
    pub urban: usize,
    /// Mean and highest ground of its land, metres (maps with terrain).
    pub height: Option<[f64; 2]>,
    /// Land and water both.
    pub coast: bool,
    /// What would suit it, best first.
    pub suggestions: Vec<Kind>,
}

/// How [`generate`] fills an outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub kind: Kind,
    pub seed: u64,
    /// People per km² of the best land (pre-modern farming country: a few
    /// tens).
    pub density: f64,
    /// Share of the people living in towns.
    pub urban_share: f64,
    /// Distance between neighbouring towns, km.
    pub spacing_km: f64,
    /// Join new settlements by roads.
    pub roads: bool,
    /// How a town is laid out (its limit too).
    pub town: FillSpec,
}

impl Default for Spec {
    fn default() -> Self {
        Self { kind: Kind::Town, seed: 1, density: 40.0, urban_share: 0.15, spacing_km: 30.0, roads: true, town: FillSpec::default() }
    }
}

/// A city made or given figures by a fill.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CityNote {
    pub id: EntityId,
    pub name: String,
    pub population: f64,
    /// Made by the fill (else it was there).
    pub new: bool,
    /// The population was written (a city that had one keeps it).
    pub written: bool,
    /// The population it had, when it was kept.
    pub recorded: Option<f64>,
}

/// What a fill made.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Report {
    pub land_added_km2: f64,
    pub water_added_km2: f64,
    pub islands: usize,
    pub cities: Vec<CityNote>,
    pub roads: usize,
    pub road_km: f64,
    pub town: Option<UrbanStats>,
    /// The people the fill accounts for (rural ones included for settlements).
    pub people: f64,
    pub area_name: Option<String>,
    pub notes: Vec<String>,
    /// The coasts and shores drawn (islands, a lake), for a preview.
    #[serde(skip)]
    pub shapes: Vec<Vec<LonLat>>,
}

impl Report {
    /// One line on what was made.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.islands > 0 {
            parts.push(format!("{} 座岛，{:.0} km²", self.islands, self.land_added_km2));
        }
        if self.water_added_km2 > 0.0 {
            parts.push(format!("湖泊 {:.0} km²", self.water_added_km2));
        }
        if let Some(st) = &self.town {
            parts.push(format!("{} 条街道、{} 栋建筑", st.streets, st.buildings));
        }
        let new = self.cities.iter().filter(|c| c.new).count();
        if new > 0 {
            parts.push(format!("新建 {new} 座城市"));
        }
        if self.roads > 0 {
            parts.push(format!("{} 条道路 {:.0} km", self.roads, self.road_km));
        }
        if let Some(n) = &self.area_name {
            parts.push(format!("区域“{n}”"));
        }
        if self.people > 0.0 {
            parts.push(format!("约 {:.0} 人", self.people));
        }
        if parts.is_empty() { "没有变化".into() } else { parts.join("，") }
    }
}

/// A filled copy of the document and what was made.
pub struct Outcome {
    pub doc: Document,
    pub kind: Kind,
    pub report: Report,
}

/// Most towns one fill places (the road planner joins them all).
pub const MAX_TOWNS: usize = 80;

/// A grid of samples over an outline's box and a margin around it
/// (unwrapped longitudes): the sea or land just outside counts too.
struct Grid {
    w: usize,
    h: usize,
    x0: f64,
    y0: f64,
    dx: f64,
    dy: f64,
    /// In the outline.
    inside: Vec<bool>,
    land: Vec<bool>,
    owner: Vec<Option<EntityId>>,
    /// Weight of a cell (its share of the sphere's area, as cos latitude).
    weight: Vec<f64>,
}

impl Grid {
    fn new(doc: &Document, ring: &[LonLat], cells: usize, margin_km: f64) -> Self {
        let planar = geom::ring_to_planar(ring);
        let b = geom::bbox(&planar);
        // at least two cells of margin, so the outline's edge is seen
        let cell = ((b[2] - b[0]).max(1e-9) * (b[3] - b[1]).max(1e-9) / cells as f64).sqrt();
        let my = (margin_km / doc.radius()).to_degrees().min((b[3] - b[1]) * 0.5).max(cell * 2.0);
        let mx = (my / ((b[1] + b[3]) * 0.5).to_radians().cos().max(0.05)).min((b[2] - b[0]) * 0.5).max(cell * 2.0);
        let b = [b[0] - mx, (b[1] - my).max(-89.9), b[2] + mx, (b[3] + my).min(89.9)];
        let (bw, bh) = ((b[2] - b[0]).max(1e-9), (b[3] - b[1]).max(1e-9));
        let k = (cells as f64 / (bw * bh)).sqrt();
        let (w, h) = (((bw * k).ceil() as usize).clamp(4, 400), ((bh * k).ceil() as usize).clamp(4, 400));
        let (dx, dy) = (bw / w as f64, bh / h as f64);
        let n = w * h;
        let mut g = Grid { w, h, x0: b[0], y0: b[1], dx, dy, inside: vec![false; n], land: vec![false; n], owner: vec![None; n], weight: vec![0.0; n] };
        for j in 0..h {
            for i in 0..w {
                let (x, y) = (b[0] + (i as f64 + 0.5) * dx, b[1] + (j as f64 + 0.5) * dy);
                let c = j * w + i;
                g.inside[c] = geom::point_in_poly([x, y], &planar);
                let p = LonLat::new(geom::wrap_lon(x), y);
                let f = doc.topo.face_at(p);
                g.land[c] = doc.topo.faces.get(&f).is_some_and(|x| x.kind == FaceKind::Land);
                g.owner[c] = if g.land[c] { doc.owner.get(&f).copied() } else { None };
                g.weight[c] = y.to_radians().cos().max(0.0);
            }
        }
        g
    }
    fn at(&self, c: usize) -> LonLat {
        let (i, j) = (c % self.w, c / self.w);
        LonLat::new(geom::wrap_lon(self.x0 + (i as f64 + 0.5) * self.dx), self.y0 + (j as f64 + 0.5) * self.dy)
    }
    fn cell_of(&self, p: LonLat) -> Option<usize> {
        // (longitudes continuous with the box)
        let mut x = p.lon;
        while x < self.x0 {
            x += 360.0;
        }
        while x > self.x0 + 360.0 {
            x -= 360.0;
        }
        let (i, j) = (((x - self.x0) / self.dx).floor(), ((p.lat - self.y0) / self.dy).floor());
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.w && (j as usize) < self.h).then(|| j as usize * self.w + i as usize)
    }
    /// Distance in cells to the nearest cell where `src` holds (two-pass
    /// chamfer, 1 and √2).
    fn distance(&self, src: &[bool]) -> Vec<f64> {
        let (w, h) = (self.w, self.h);
        let mut d: Vec<f64> = src.iter().map(|s| if *s { 0.0 } else { f64::INFINITY }).collect();
        let s2 = std::f64::consts::SQRT_2;
        for j in 0..h {
            for i in 0..w {
                let c = j * w + i;
                let mut v = d[c];
                if i > 0 { v = v.min(d[c - 1] + 1.0); }
                if j > 0 {
                    v = v.min(d[c - w] + 1.0);
                    if i > 0 { v = v.min(d[c - w - 1] + s2); }
                    if i + 1 < w { v = v.min(d[c - w + 1] + s2); }
                }
                d[c] = v;
            }
        }
        for j in (0..h).rev() {
            for i in (0..w).rev() {
                let c = j * w + i;
                let mut v = d[c];
                if i + 1 < w { v = v.min(d[c + 1] + 1.0); }
                if j + 1 < h {
                    v = v.min(d[c + w] + 1.0);
                    if i + 1 < w { v = v.min(d[c + w + 1] + s2); }
                    if i > 0 { v = v.min(d[c + w - 1] + s2); }
                }
                d[c] = v;
            }
        }
        d
    }
}

/// The outline's area on the sphere, km².
fn area_km2(ring: &[LonLat], r: f64) -> f64 {
    geom::spherical_area(&geom::ring_to_planar(ring), r).abs()
}

fn inside(ring: &[LonLat], p: LonLat) -> bool {
    let planar = geom::ring_to_planar(ring);
    let b = geom::bbox(&planar);
    geom::point_in_poly_wrapped([p.lon, p.lat], &planar, &b)
}

/// Looks at what `ring` holds and what would suit it.
pub fn survey(doc: &Document, ring: &[LonLat]) -> Result<Survey, String> {
    if ring.len() < 3 {
        return Err("范围至少需要三个点".into());
    }
    let area = area_km2(ring, doc.radius());
    if area.is_nan() || area <= 1e-6 {
        return Err("范围没有面积".into());
    }
    let g = Grid::new(doc, ring, 1600, 0.0);
    let (mut total, mut land) = (0.0, 0.0);
    let mut owners: std::collections::HashMap<Option<EntityId>, f64> = Default::default();
    let mut heights: Vec<(f64, f64)> = Vec::new();
    for c in 0..g.inside.len() {
        if !g.inside[c] {
            continue;
        }
        total += g.weight[c];
        if g.land[c] {
            land += g.weight[c];
            *owners.entry(g.owner[c]).or_default() += g.weight[c];
            if let Some(t) = &doc.terrain {
                let p = g.at(c);
                heights.push((t.at(p.lon, p.lat), g.weight[c]));
            }
        }
    }
    // a tiny outline may miss every cell centre: look at its middle
    if total == 0.0 {
        let p = ring[0];
        let f = doc.topo.face_at(p);
        let is_land = doc.topo.faces.get(&f).is_some_and(|x| x.kind == FaceKind::Land);
        total = 1.0;
        if is_land {
            land = 1.0;
            owners.insert(doc.owner.get(&f).copied(), 1.0);
        }
    }
    let share = land / total;
    let mut owners: Vec<(Option<EntityId>, f64)> = owners.into_iter().map(|(o, w)| (o, w / land.max(1e-12))).collect();
    owners.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let cities: Vec<EntityId> = doc.entities.iter().filter(|(id, e)| e.kind == EntityKind::City && doc.exists_in(**id, doc.year) && e.pos.is_some_and(|p| inside(ring, p))).map(|(id, _)| *id).collect();
    let rivers = doc.rivers.values().filter(|r| r.route.is_none() && r.pts.iter().any(|p| inside(ring, *p))).count();
    let urban = {
        let plan = doc.urban();
        plan.buildings.values().filter(|b| inside(ring, b.ring[0])).count() + plan.streets.values().filter(|s| s.pts.iter().any(|p| inside(ring, *p))).count()
    };
    let height = (!heights.is_empty()).then(|| {
        let wt: f64 = heights.iter().map(|h| h.1).sum();
        [heights.iter().map(|h| h.0 * h.1).sum::<f64>() / wt.max(1e-12), heights.iter().map(|h| h.0).fold(f64::NEG_INFINITY, f64::max)]
    });
    let coast = share > 0.02 && share < 0.98;
    let land_km2 = area * share;
    let mut suggestions = Vec::new();
    if share >= 0.7 {
        if area <= TOWN_KM2 {
            suggestions.extend([Kind::Town, Kind::Lake, Kind::Wilds]);
        } else {
            suggestions.extend([Kind::Settlements, Kind::Wilds, Kind::Lake]);
            if land_km2 <= TOWN_KM2 * 4.0 {
                suggestions.push(Kind::Town);
            }
        }
    } else if share <= 0.3 {
        suggestions.push(Kind::Islands);
        if (1.0..=TOWN_KM2).contains(&land_km2) {
            suggestions.push(Kind::Town);
        } else if land_km2 > TOWN_KM2 {
            suggestions.push(Kind::Settlements);
        }
    } else {
        // a coast: on the land part
        if land_km2 <= TOWN_KM2 {
            suggestions.extend([Kind::Town, Kind::Islands]);
        } else {
            suggestions.extend([Kind::Settlements, Kind::Islands, Kind::Wilds]);
        }
    }
    Ok(Survey { area_km2: area, land: share, owners, cities, rivers, urban, height, coast, suggestions })
}

/// The land inside `ring`, as polygons with holes in a plane around it.
fn land_pieces(doc: &Document, ring: &[LonLat], pl: &Plane) -> Vec<Polygon<f64>> {
    let m = |pts: &[LonLat]| -> LineString<f64> { LineString::from(pts.iter().map(|p| { let q = pl.to_m(*p); (q[0], q[1]) }).collect::<Vec<_>>()) };
    let outline = Polygon::new(m(ring), vec![]);
    let planar = geom::ring_to_planar(ring);
    let rb = geom::bbox(&planar);
    let meets = |b: [f64; 4]| b[1] <= rb[3] && rb[1] <= b[3] && [-360.0, 0.0, 360.0].iter().any(|k| b[0] + k <= rb[2] && rb[0] <= b[2] + k);
    let mut out = Vec::new();
    let land_bg = doc.background_kind() == FaceKind::Land;
    if land_bg {
        // land everywhere but the water faces
        let mut rest = geo::MultiPolygon::new(vec![outline.clone()]);
        for (f, face) in doc.topo.faces.iter() {
            if face.kind != FaceKind::Water || face.outer.is_empty() || !meets(face.bbox) {
                continue;
            }
            let (o, _) = doc.topo.face_planar(*f);
            let ll: Vec<LonLat> = o.iter().map(|q| LonLat::new(geom::wrap_lon(q[0]), q[1])).collect();
            rest = rest.difference(&Polygon::new(m(&ll), vec![]));
        }
        return rest.0;
    }
    for (f, face) in doc.topo.faces.iter() {
        if face.kind != FaceKind::Land || face.outer.is_empty() || !meets(face.bbox) {
            continue;
        }
        let (o, holes) = doc.topo.face_planar(*f);
        let to = |r: &[P2]| -> Vec<LonLat> { r.iter().map(|q| LonLat::new(geom::wrap_lon(q[0]), q[1])).collect() };
        let poly = Polygon::new(m(&to(&o)), holes.iter().map(|h| m(&to(h))).collect());
        out.extend(poly.intersection(&outline));
    }
    out
}

fn ring_of(p: &Polygon<f64>, pl: &Plane) -> Vec<LonLat> {
    let mut r: Vec<LonLat> = p.exterior().coords().map(|c| pl.to_ll([c.x, c.y])).collect();
    if r.len() > 1 && r.first() == r.last() {
        r.pop();
    }
    r
}

fn poly_area(p: &Polygon<f64>) -> f64 {
    use geo::Area;
    p.unsigned_area()
}

/// The name style for new names on land of `owner`.
fn style_for(doc: &Document, owner: Option<EntityId>) -> NameStyle {
    owner.and_then(|o| doc.name_style_for(o)).unwrap_or(NameStyle::Huaxia)
}

fn taken_names(doc: &Document) -> std::collections::HashSet<String> {
    doc.entities.values().map(|e| e.name.clone()).collect()
}

/// Writes `people` as a city's `population` from `year` (the field made
/// when missing), unless it has a value already; returns whether it was
/// written and the value it had.
pub fn record_population(doc: &mut Document, city: EntityId, people: f64, year: Option<i32>) -> (bool, Option<f64>) {
    let field = match doc.field_by_key("population") {
        Some(f) => f,
        None => match doc.add_field("population", "人口", FieldKind::Number, None) {
            Ok(f) => f,
            Err(_) => return (false, None),
        },
    };
    if let Some(had) = doc.raw_value(city, field).and_then(|v| v.as_num()) {
        return (false, Some(had));
    }
    doc.set_value(city, field, year, Some(FieldValue::Num(people.round())));
    (true, None)
}

/// Fills `ring` on a copy of `doc` as `spec` asks.
pub fn generate(doc: &Document, ring: &[LonLat], spec: &Spec) -> Result<Outcome, String> {
    let sv = survey(doc, ring)?;
    let mut d = doc.clone();
    let mut report = Report::default();
    match spec.kind {
        Kind::Town => town(&mut d, ring, spec, &sv, &mut report)?,
        Kind::Islands => islands(&mut d, ring, spec, &sv, &mut report)?,
        Kind::Settlements => settlements(&mut d, ring, spec, &sv, &mut report)?,
        Kind::Lake => lake(&mut d, ring, spec, &mut report)?,
        Kind::Wilds => wilds(&mut d, ring, spec, &sv, &mut report)?,
    }
    d.topo.validate().map_err(|e| format!("生成后拓扑无效：{e}"))?;
    Ok(Outcome { doc: d, kind: spec.kind, report })
}

/// A town on the land inside the outline.
fn town(d: &mut Document, ring: &[LonLat], spec: &Spec, sv: &Survey, report: &mut Report) -> Result<(), String> {
    let r = d.radius();
    let pl = Plane::around(ring, r);
    let pieces: Vec<Polygon<f64>> = land_pieces(d, ring, &pl).into_iter().filter(|p| poly_area(p) >= spec.town.block[0] * spec.town.block[1] * 0.5).collect();
    if pieces.is_empty() {
        return Err("范围内没有足够的陆地放下一个街区".into());
    }
    let mut stats = UrbanStats::default();
    let mut existing = d.urban().clone();
    let year = d.year;
    existing.clear_inside(ring, r, true, year);
    d.urban_mut().clear_inside(ring, r, true, year);
    for (k, piece) in pieces.iter().enumerate() {
        let outline = ring_of(piece, &pl);
        let mut ts = spec.town;
        ts.seed = spec.seed.wrapping_add(k as u64 * 7_919);
        let mut fill = urban::fill(&outline, r, &ts, Some(&existing))?;
        // nothing on the lakes inside the land
        if !piece.interiors().is_empty() {
            let wet = |pts: &[LonLat]| {
                let c = pts.iter().fold([0.0, 0.0], |s, p| { let q = pl.to_m(*p); [s[0] + q[0], s[1] + q[1]] });
                let c = pl.to_ll([c[0] / pts.len() as f64, c[1] / pts.len() as f64]);
                d.topo.faces.get(&d.topo.face_at(c)).is_some_and(|f| f.kind == FaceKind::Water)
            };
            fill.buildings.retain(|b| !wet(&b.ring));
            fill.plots.retain(|p| p.kind == urban::PlotKind::Town || !wet(&p.ring));
            let mut streets = Vec::new();
            for s in fill.streets {
                let line = LineString::from(s.pts.iter().map(|p| { let q = pl.to_m(*p); (q[0], q[1]) }).collect::<Vec<_>>());
                for part in piece.clip(&MultiLineString::new(vec![line]), false) {
                    let pts: Vec<LonLat> = part.coords().map(|c| pl.to_ll([c.x, c.y])).collect();
                    if pts.len() >= 2 {
                        streets.push(urban::Street { pts, ..s.clone() });
                    }
                }
            }
            fill.streets = streets;
            fill.stats = recount(&fill, r);
        }
        add_stats(&mut stats, &fill.stats);
        d.apply_fill(fill);
    }
    report.town = Some(stats);
    report.people = stats.people;
    // the residents: the city there, or a new one at the town's middle
    let biggest = pieces.iter().max_by(|a, b| poly_area(a).total_cmp(&poly_area(b))).unwrap();
    match sv.cities.as_slice() {
        [c] => {
            let (written, recorded) = record_population(d, *c, stats.people, d.year);
            report.cities.push(CityNote { id: *c, name: d.entities[c].name.clone(), population: stats.people.round(), new: false, written, recorded });
        }
        [] => {
            let ext = geom::ring_to_planar(&ring_of(biggest, &pl));
            let holes: Vec<Vec<P2>> = biggest.interiors().iter().map(|h| geom::ring_to_planar(&h.coords().map(|c| pl.to_ll([c.x, c.y])).collect::<Vec<_>>())).collect();
            let at = geom::interior_point(&ext, &holes).map_or_else(|| ring[0], |(q, _)| LonLat::new(geom::wrap_lon(q[0]), q[1]));
            let owner = d.owner.get(&d.topo.face_at(at)).copied();
            let name = crate::names::unique(style_for(d, owner), NameKind::City, 1, spec.seed, &taken_names(d)).pop().unwrap_or_else(|| "新城".into());
            let id = d.add_city(at, &name);
            let (written, _) = record_population(d, id, stats.people, d.year);
            report.cities.push(CityNote { id, name, population: stats.people.round(), new: true, written, recorded: None });
        }
        many => report.notes.push(format!("范围内有 {} 座城市，人口未写入", many.len())),
    }
    Ok(())
}

fn recount(fill: &urban::Fill, r: f64) -> UrbanStats {
    let mut plan = urban::UrbanPlan::default();
    for s in &fill.streets {
        plan.add_street(s.clone());
    }
    for p in &fill.plots {
        plan.add_plot(p.clone());
    }
    for b in &fill.buildings {
        plan.add_building(b.clone());
    }
    plan.stats(r, None)
}

fn add_stats(a: &mut UrbanStats, b: &UrbanStats) {
    a.streets += b.streets;
    a.street_m += b.street_m;
    a.blocks += b.blocks;
    a.open += b.open;
    a.buildings += b.buildings;
    a.footprint_m2 += b.footprint_m2;
    a.floor_m2 += b.floor_m2;
    a.people += b.people;
    a.jobs += b.jobs;
}

/// Land made from `ring` with a natural coast; the land area it adds and
/// the coast.
fn add_island(d: &mut Document, ring: &[LonLat], seed: u64) -> Result<(f64, Vec<LonLat>), String> {
    let coast = crate::smooth::natural(ring, true, 0.2, seed);
    let (next, rep) = apply_smooth(d, &coast, &[], DrawIntent::AddLand, &coast)?;
    *d = next;
    Ok((rep.added_km2, coast))
}

/// Islands in the water inside the outline.
fn islands(d: &mut Document, ring: &[LonLat], spec: &Spec, sv: &Survey, report: &mut Report) -> Result<(), String> {
    let r = d.radius();
    let g = Grid::new(d, ring, 2500, 1.0);
    let water: Vec<bool> = (0..g.inside.len()).map(|c| g.inside[c] && !g.land[c]).collect();
    if !water.iter().any(|w| *w) {
        return Err("范围内没有水域".into());
    }
    // blocked: land, outside the outline, or an island placed already
    let mut blocked: Vec<bool> = water.iter().map(|w| !w).collect();
    let mut rng = Rng::new(spec.seed ^ 0x15_1a_4d);
    let water_km2 = sv.area_km2 * (1.0 - sv.land);
    let count = (1.0 + (water_km2 / 20_000.0).sqrt() * 2.0).round().clamp(1.0, 7.0) as usize;
    let mid_lat = g.y0 + g.dy * g.h as f64 * 0.5;
    let cell_km = (g.dy.to_radians() * r).min((g.dx.to_radians() * r * mid_lat.to_radians().cos()).max(1e-9));
    let mut main: Option<LonLat> = None;
    for k in 0..count {
        // the roomiest free water (distance to anything blocked)
        let room = g.distance(&blocked);
        let Some(c) = (0..room.len()).filter(|c| !blocked[*c]).max_by(|a, b| (room[*a] * rng_jitter(*a, spec.seed)).total_cmp(&(room[*b] * rng_jitter(*b, spec.seed)))) else { break };
        let space_km = room[c] * cell_km;
        if space_km < cell_km * 2.0 {
            break;
        }
        // the main island takes most of the room, the others less; the
        // outline of a blob reaches 1.35 of its radius
        let centre = g.at(c);
        let share = if k == 0 { 0.65 } else { rng.range(0.3, 0.55) };
        let squash = rng.range(0.6, 1.0);
        let mut placed = None;
        for shrink in [1.0, 0.75, 0.55] {
            let rad_km = space_km * share * shrink / 1.35;
            let ry = (rad_km / r).to_degrees();
            let rx = ry / centre.lat.to_radians().cos().max(0.05);
            let shape = crate::sample::blob(&mut rng, centre, rx, ry * squash, 48, 0.35);
            if shape.iter().all(|p| inside(ring, *p)) {
                placed = Some((shape, rad_km));
                break;
            }
        }
        let Some((shape, rad_km)) = placed else {
            // keep the next try off this spot
            blocked[c] = true;
            continue;
        };
        match add_island(d, &shape, spec.seed.wrapping_add(k as u64)) {
            Ok((a, coast)) => {
                report.land_added_km2 += a;
                report.shapes.push(coast);
                report.islands += 1;
                main.get_or_insert(centre);
            }
            Err(e) => report.notes.push(format!("一座岛没有画成：{e}")),
        }
        // the island and a strait around it
        let keep_km = rad_km * 1.35 + space_km * 0.15;
        for (q, b) in blocked.iter_mut().enumerate() {
            if !*b && geom::geo_dist_deg(g.at(q), centre).to_radians() * r < keep_km {
                *b = true;
            }
        }
    }
    if report.islands == 0 {
        return Err("范围内的水域放不下岛屿".into());
    }
    // a port on the main island when it is big enough to feed one; the
    // islands' people at half the best land's density (their ground is
    // middling); the port is the largest of the towns the land would hold
    // a spacing apart, with its share by rank and size
    if report.land_added_km2 > 300.0 {
        let at = main.unwrap_or(ring[0]);
        let name = crate::names::unique(style_for(d, None), NameKind::City, 1, spec.seed, &taken_names(d)).pop().unwrap_or_else(|| "新港".into());
        report.people = report.land_added_km2 * spec.density * 0.5;
        let towns = (report.land_added_km2 / spec.spacing_km.max(1.0).powi(2)).round().max(1.0) as usize;
        let harmonic: f64 = (1..=towns).map(|k| 1.0 / k as f64).sum();
        let people = report.people * spec.urban_share.clamp(0.0, 1.0) / harmonic;
        if towns > 1 {
            report.notes.push(format!("岛上的土地可养活约 {towns} 座城镇，只设了最大的港口；其余可再圈选生成聚落"));
        }
        let id = d.add_city(at, &name);
        let (written, _) = record_population(d, id, people, d.year);
        report.cities.push(CityNote { id, name, population: people.round(), new: true, written, recorded: None });
    }
    Ok(())
}

/// A small deterministic jitter per cell (0.85–1.15).
fn rng_jitter(c: usize, seed: u64) -> f64 {
    let mut x = (c as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ seed;
    x ^= x >> 31;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    0.85 + (x % 10_000) as f64 / 10_000.0 * 0.3
}

/// How good a cell's ground is for people, 0 to about 3.4.
fn suitability(d: &Document, g: &Grid, c: usize, to_coast: f64, to_river: f64, cell_km: f64) -> f64 {
    let p = g.at(c);
    let coast = (-to_coast * cell_km / 15.0).exp();
    let river = (-to_river * cell_km / 8.0).exp();
    let mut s = 1.0 + 1.2 * coast + 1.2 * river;
    if let Some(t) = &d.terrain {
        let h = t.at(p.lon, p.lat).max(0.0);
        // farming thins out above a few hundred metres
        s *= (1.0 - (h - 300.0).max(0.0) / 2500.0).clamp(0.05, 1.0);
    }
    let lat = p.lat.abs();
    // short growing seasons towards the poles; deserts are not known here
    s *= (1.0 - (lat - 50.0).max(0.0) / 25.0).clamp(0.02, 1.0);
    s
}

/// Towns, people and roads on the land inside the outline.
fn settlements(d: &mut Document, ring: &[LonLat], spec: &Spec, sv: &Survey, report: &mut Report) -> Result<(), String> {
    let r = d.radius();
    let g = Grid::new(d, ring, 6000, 30.0);
    let land: Vec<bool> = (0..g.inside.len()).map(|c| g.inside[c] && g.land[c]).collect();
    if !land.iter().any(|l| *l) {
        return Err("范围内没有陆地".into());
    }
    let mid_lat = g.y0 + g.dy * g.h as f64 * 0.5;
    let cell_km = (g.dy.to_radians() * r).min((g.dx.to_radians() * r * mid_lat.to_radians().cos()).max(1e-9));
    // distance to the sea and to rivers (cells), for the ground's quality
    let wet: Vec<bool> = (0..g.land.len()).map(|c| !g.land[c]).collect();
    let to_coast = g.distance(&wet);
    let mut on_river = vec![false; g.land.len()];
    for river in d.rivers.values().filter(|x| x.route.is_none()) {
        for w in river.pts.windows(2) {
            let n = ((geom::geo_dist_deg(w[0], w[1]) / g.dy.min(g.dx)).ceil() as usize).clamp(1, 2000);
            for k in 0..=n {
                let t = k as f64 / n as f64;
                let p = LonLat::new(w[0].lon + geom::lon_delta(w[0].lon, w[1].lon) * t, w[0].lat + (w[1].lat - w[0].lat) * t);
                if let Some(c) = g.cell_of(p) {
                    on_river[c] = true;
                }
            }
        }
    }
    let to_river = g.distance(&on_river);
    let score: Vec<f64> = (0..g.land.len()).map(|c| if land[c] { suitability(d, &g, c, to_coast[c], to_river[c], cell_km) } else { 0.0 }).collect();
    let land_km2 = sv.area_km2 * sv.land;
    // people: the land's carrying capacity, as density times the ground's quality
    let wsum: f64 = (0..land.len()).filter(|c| land[*c]).map(|c| g.weight[c]).sum();
    let mean_score = (0..land.len()).filter(|c| land[*c]).map(|c| score[c] * g.weight[c]).sum::<f64>() / wsum.max(1e-12);
    let people = land_km2 * spec.density * mean_score / 3.4;
    report.people = people;
    // towns: the best cells, a spacing apart (existing cities count); a
    // huge outline gets fewer, further apart
    let spacing = spec.spacing_km.max(1.0).max((land_km2 / MAX_TOWNS as f64).sqrt());
    if spacing > spec.spacing_km * 1.01 {
        report.notes.push(format!("范围很大，城镇间距放宽到约 {spacing:.0} km（最多 {MAX_TOWNS} 座）"));
    }
    let n_target = (land_km2 / (spacing * spacing)).round().clamp(1.0, MAX_TOWNS as f64) as usize;
    let min_deg = (spacing * 0.75 / r).to_degrees();
    // the order towns are placed in: the best ground first, a little at
    // random, and away from the outline's edge (a town there would have
    // half its country outside)
    let outside: Vec<bool> = g.inside.iter().map(|i| !i).collect();
    let to_edge = g.distance(&outside);
    let rank = |c: usize| score[c] * rng_jitter(c, spec.seed) * (0.7 + 0.3 * (to_edge[c] * cell_km / (spacing * 0.5)).min(1.0));
    let mut order: Vec<usize> = (0..land.len()).filter(|c| land[*c] && score[*c] > 0.1).collect();
    order.sort_by(|a, b| rank(*b).total_cmp(&rank(*a)));
    let mut places: Vec<(LonLat, f64)> = Vec::new();
    let existing: Vec<LonLat> = sv.cities.iter().filter_map(|c| d.entities[c].pos).collect();
    for c in order {
        if places.len() + existing.len() >= n_target.max(existing.len() + 1) {
            break;
        }
        let p = g.at(c);
        if existing.iter().chain(places.iter().map(|x| &x.0)).all(|q| geom::geo_dist_deg(p, *q) >= min_deg) {
            places.push((p, score[c]));
        }
    }
    if places.is_empty() && existing.is_empty() {
        return Err("找不到适合放城镇的陆地".into());
    }
    // the town dwellers by rank and size: the k-th largest has 1/k of the largest
    let towns = places.len() + existing.len();
    let harmonic: f64 = (1..=towns).map(|k| 1.0 / k as f64).sum();
    let urban_people = people * spec.urban_share.clamp(0.0, 1.0);
    let first = urban_people / harmonic.max(1e-9);
    // existing cities rank with the new ones by their ground
    let mut ranked: Vec<(Option<EntityId>, LonLat, f64)> = places.iter().map(|(p, s)| (None, *p, *s)).collect();
    for c in &sv.cities {
        if let Some(p) = d.entities[c].pos {
            let s = g.cell_of(p).map_or(1.0, |k| score[k].max(0.5));
            ranked.push((Some(*c), p, s * 1.05));
        }
    }
    ranked.sort_by(|a, b| b.2.total_cmp(&a.2));
    let owner_of = |d: &Document, p: LonLat| d.owner.get(&d.topo.face_at(p)).copied();
    let mut names = crate::names::unique(style_for(d, sv.owners.first().and_then(|o| o.0)), NameKind::City, places.len(), spec.seed, &taken_names(d));
    names.reverse();
    for (k, (id, p, _)) in ranked.iter().enumerate() {
        let pop = first / (k + 1) as f64;
        match id {
            Some(c) => {
                let (written, recorded) = record_population(d, *c, pop, d.year);
                report.cities.push(CityNote { id: *c, name: d.entities[c].name.clone(), population: pop.round(), new: false, written, recorded });
            }
            None => {
                let style_owner = owner_of(d, *p);
                let name = names.pop().unwrap_or_else(|| {
                    crate::names::unique(style_for(d, style_owner), NameKind::City, 1, spec.seed.wrapping_add(k as u64), &taken_names(d)).pop().unwrap_or_else(|| format!("新城{}", k + 1))
                });
                let c = d.add_city(*p, &name);
                let (written, _) = record_population(d, c, pop, d.year);
                report.cities.push(CityNote { id: c, name, population: pop.round(), new: true, written, recorded: None });
            }
        }
    }
    if spec.roads && report.cities.len() >= 2 {
        let spec_r = crate::roads::RoadSpec { cities: report.cities.iter().map(|c| c.id).collect(), ..Default::default() };
        match d.road_plan(&spec_r) {
            Ok(plan) => {
                report.roads = plan.roads.len();
                report.road_km = plan.roads.iter().map(|x| x.km).sum();
                d.apply_roads(&plan)?;
            }
            Err(e) => report.notes.push(format!("道路没有生成：{e}")),
        }
    }
    report.notes.push(format!("假设：最好的土地每平方千米 {:.0} 人，城镇人口占 {:.0}%，城镇间距约 {spacing:.0} km", spec.density, spec.urban_share * 100.0));
    Ok(())
}

/// A lake in the middle of the land inside the outline.
fn lake(d: &mut Document, ring: &[LonLat], spec: &Spec, report: &mut Report) -> Result<(), String> {
    let r = d.radius();
    let g = Grid::new(d, ring, 2500, 1.0);
    let land: Vec<bool> = (0..g.inside.len()).map(|c| g.inside[c] && g.land[c]).collect();
    let blocked: Vec<bool> = land.iter().map(|l| !l).collect();
    let room = g.distance(&blocked);
    let Some(c) = (0..room.len()).filter(|c| land[*c]).max_by(|a, b| room[*a].total_cmp(&room[*b])) else {
        return Err("范围内没有陆地".into());
    };
    let mid_lat = g.y0 + g.dy * g.h as f64 * 0.5;
    let cell_km = (g.dy.to_radians() * r).min((g.dx.to_radians() * r * mid_lat.to_radians().cos()).max(1e-9));
    let rad_km = room[c] * cell_km * 0.6;
    if rad_km < 0.05 {
        return Err("陆地太窄，放不下湖泊".into());
    }
    let mut rng = Rng::new(spec.seed ^ 0x1a_4e);
    let at = g.at(c);
    let ry = (rad_km / r).to_degrees();
    let rx = ry / at.lat.to_radians().cos().max(0.05);
    let squash = rng.range(0.55, 0.9);
    let shape = crate::smooth::natural(&crate::sample::blob(&mut rng, at, rx, ry * squash, 40, 0.3), true, 0.2, spec.seed);
    let (next, rep) = apply_smooth(d, &shape, &[], DrawIntent::CarveWater, &shape)?;
    *d = next;
    report.water_added_km2 = rep.carved_km2;
    report.shapes.push(shape);
    Ok(())
}

/// Forest, or mountains on high ground, as a hatched area over the land.
fn wilds(d: &mut Document, ring: &[LonLat], spec: &Spec, sv: &Survey, report: &mut Report) -> Result<(), String> {
    let r = d.radius();
    let pl = Plane::around(ring, r);
    let pieces = land_pieces(d, ring, &pl);
    let Some(biggest) = pieces.iter().max_by(|a, b| poly_area(a).total_cmp(&poly_area(b))) else {
        return Err("范围内没有陆地".into());
    };
    let high = sv.height.is_some_and(|h| h[0] > 800.0);
    let mut area = crate::area::AreaMark::new(ring_of(biggest, &pl));
    area.pattern = if high { crate::area::Pattern::Mountains } else { crate::area::Pattern::Trees };
    area.color = if high { [120, 96, 70, 255] } else { [56, 120, 60, 255] };
    let owner = sv.owners.first().and_then(|o| o.0);
    let style = style_for(d, owner);
    let name = if high {
        crate::names::unique(style, NameKind::Mountain, 1, spec.seed, &Default::default()).pop().unwrap_or_default()
    } else {
        crate::names::feature(style, "林", "Forest", spec.seed)
    };
    area.name = name.clone();
    area.from = d.year;
    let id = crate::doc::LineId(d.topo.alloc());
    d.areas.insert(id, area);
    report.area_name = Some(name);
    report.notes.push(if high { "按平均高程超过 800 m 标为山地".to_string() } else { "标为林地（地图没有地形或地势较低）".to_string() });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::apply;

    const R: f64 = 6371.0;

    fn sq(lon: f64, lat: f64, h: f64) -> Vec<LonLat> {
        vec![LonLat::new(lon - h, lat - h), LonLat::new(lon + h, lat - h), LonLat::new(lon + h, lat + h), LonLat::new(lon - h, lat + h)]
    }

    fn island_world() -> Document {
        let mut d = Document::new("测试", R);
        d = apply(&d, &sq(0.0, 30.0, 3.0), DrawIntent::AddLand).unwrap().0;
        d
    }

    #[test]
    fn an_outline_is_recognised_by_what_it_holds() {
        let d = island_world();
        // small, on land: a town
        let s = survey(&d, &sq(0.0, 30.0, 0.02)).unwrap();
        assert!(s.land > 0.99 && s.area_km2 < TOWN_KM2, "{s:?}");
        assert_eq!(s.suggestions[0], Kind::Town);
        // large, on land: settlements
        let s = survey(&d, &sq(0.0, 30.0, 2.0)).unwrap();
        assert_eq!(s.suggestions[0], Kind::Settlements);
        // in the sea: islands
        let s = survey(&d, &sq(10.0, 30.0, 2.0)).unwrap();
        assert!(s.land < 0.01);
        assert_eq!(s.suggestions[0], Kind::Islands);
        // over the coast: about half land
        let s = survey(&d, &sq(3.0, 30.0, 1.0)).unwrap();
        assert!(s.coast && (s.land - 0.5).abs() < 0.1, "{}", s.land);
    }

    #[test]
    fn settlements_are_spaced_peopled_by_rank_and_joined() {
        let d = island_world();
        // over the east coast (3° E): lon 1–4, lat 29–31
        let ring = vec![LonLat::new(1.0, 29.0), LonLat::new(4.0, 29.0), LonLat::new(4.0, 31.0), LonLat::new(1.0, 31.0)];
        let spec = Spec { kind: Kind::Settlements, seed: 4, spacing_km: 60.0, ..Spec::default() };
        let out = generate(&d, &ring, &spec).unwrap();
        let rep = &out.report;
        assert!((6..=20).contains(&rep.cities.len()), "{}", rep.cities.len());
        assert!(rep.roads >= rep.cities.len() - 1, "a road to every town");
        // rank and size: the second is half the first
        let pops: Vec<f64> = rep.cities.iter().map(|c| c.population).collect();
        assert!((pops[1] * 2.0 - pops[0]).abs() <= 2.0, "{pops:?}");
        // the figures are in the population field
        let f = out.doc.field_by_key("population").unwrap();
        for c in &rep.cities {
            assert_eq!(out.doc.raw_value(c.id, f).and_then(|v| v.as_num()), Some(c.population));
        }
        // kept apart
        let pos: Vec<LonLat> = rep.cities.iter().map(|c| out.doc.entities[&c.id].pos.unwrap()).collect();
        for (i, a) in pos.iter().enumerate() {
            for b in &pos[i + 1..] {
                assert!(geom::geo_dist_deg(*a, *b).to_radians() * R > 60.0 * 0.74);
            }
            assert!(a.lon < 3.0, "on the land");
        }
        // towns favour the coast: the strip within 0.3° of it is 15% of the
        // land, and holds far more of the towns than that
        let near_coast = pos.iter().filter(|p| p.lon > 2.7).count();
        assert!(near_coast * 4 >= pos.len(), "{near_coast} of {}", pos.len());
        // the same seed, the same towns
        let again = generate(&d, &ring, &spec).unwrap();
        assert_eq!(again.report.cities.iter().map(|c| c.name.clone()).collect::<Vec<_>>(), rep.cities.iter().map(|c| c.name.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn islands_rise_in_the_sea_and_a_lake_sinks_into_land() {
        let d = island_world();
        let out = generate(&d, &sq(10.0, 30.0, 2.0), &Spec { kind: Kind::Islands, seed: 2, ..Spec::default() }).unwrap();
        assert!(out.report.islands >= 1 && out.report.land_added_km2 > 1000.0, "{:?}", out.report);
        let land = |doc: &Document, p: LonLat| doc.topo.faces[&doc.topo.face_at(p)].kind == FaceKind::Land;
        assert!(!land(&out.doc, LonLat::new(10.0, 32.5)), "nothing outside the outline");
        let lake = generate(&d, &sq(0.0, 30.0, 1.0), &Spec { kind: Kind::Lake, seed: 2, ..Spec::default() }).unwrap();
        assert!(lake.report.water_added_km2 > 100.0, "{:?}", lake.report);
        assert!(land(&lake.doc, LonLat::new(0.0, 31.5)), "the land around stays");
    }

    #[test]
    fn a_town_on_a_coast_keeps_to_the_land_and_founds_a_city() {
        let d = island_world();
        // across the east coast at 3° E
        let ring = sq(3.0, 30.0, 0.012);
        let out = generate(&d, &ring, &Spec { kind: Kind::Town, seed: 9, ..Spec::default() }).unwrap();
        let st = out.report.town.unwrap();
        assert!(st.buildings > 20, "{st:?}");
        for b in out.doc.urban().buildings.values() {
            assert!(b.ring.iter().all(|p| p.lon < 3.0 + 1e-6), "buildings stay on the land");
        }
        let c = &out.report.cities[0];
        assert!(c.new && c.written && (c.population - st.people.round()).abs() < 1.0, "{c:?}");
        assert!(out.doc.entities[&c.id].pos.unwrap().lon < 3.0);
    }
}
