//! City plans: streets with widths in metres, plots (blocks, parks,
//! squares, water...) and buildings, for maps looked at down to the
//! street. Like hatched areas they are layout over the land and change no
//! territory; each carries an optional year range. Shapes are stored in
//! longitude and latitude and worked out in metres in a local plane
//! ([`Plane`]).
//!
//! [`fill`] lays a town out inside an outline:
//! - a street grid turned along the streets already there, or else along
//!   the outline's long axis, with avenues through the middle;
//! - the blocks the streets leave;
//! - lots cut from each block by halving it across its longest side until
//!   the lots are small enough (the oriented-bounding-box subdivision of
//!   Vanegas et al., "Procedural generation of parcels in urban
//!   modeling", 2012), a deep block first into two rows back to back;
//! - a building on each lot that reaches a street, set back from the lot's
//!   edges, taller towards the middle, shops along the avenues.
//!
//! The town's figures (floor area, people, jobs) follow from the buildings
//! ([`UrbanStats`]).

use crate::doc::Document;
use crate::geom::{self, LonLat, P2};
use crate::sample::Rng;
use crate::symbol::in_years;
use geo::algorithm::buffer::{BufferStyle, LineCap, LineJoin};
use geo::{BooleanOps, Buffer, LineString, MinimumRotatedRect, MultiLineString, MultiPolygon, Polygon};
use imbl::OrdMap;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub type UrbanId = u64;

/// Floor area per resident and per job, m² (a planning rule of thumb; old
/// towns were denser).
pub const FLOOR_PER_PERSON: f64 = 30.0;
pub const FLOOR_PER_JOB: f64 = 25.0;
/// The most a single fill may make; larger outlines are refused.
pub const MAX_FILL_ITEMS: usize = 200_000;
/// The most a fill may make on a large map (the world's main board); a
/// town's own street board ([`street_board`]) takes [`MAX_FILL_ITEMS`].
pub const MAIN_MAP_FILL_ITEMS: usize = 40_000;

/// A local plane in metres around a point, x east and y north. Points go
/// there and back exactly; lengths are true along the parallel and the
/// meridian through the point (a town's width off it changes them by a
/// small fraction of a percent).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub at: LonLat,
    mx: f64,
    my: f64,
}

impl Plane {
    pub fn new(at: LonLat, radius_km: f64) -> Self {
        let my = radius_km * 1000.0 * std::f64::consts::PI / 180.0;
        Self { at, mx: my * at.lat.to_radians().cos().max(1e-9), my }
    }

    /// A plane at the middle of the points' extent.
    pub fn around(pts: &[LonLat], radius_km: f64) -> Self {
        let Some(a) = pts.first() else { return Self::new(LonLat::new(0.0, 0.0), radius_km) };
        let (mut w, mut s, mut e, mut n) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in pts {
            let x = a.lon + geom::lon_delta(a.lon, p.lon);
            (w, e, s, n) = (w.min(x), e.max(x), s.min(p.lat), n.max(p.lat));
        }
        Self::new(LonLat::new(geom::wrap_lon((w + e) * 0.5), (s + n) * 0.5), radius_km)
    }

    pub fn to_m(&self, p: LonLat) -> P2 {
        [geom::lon_delta(self.at.lon, p.lon) * self.mx, (p.lat - self.at.lat) * self.my]
    }

    pub fn to_ll(&self, q: P2) -> LonLat {
        LonLat::new(geom::wrap_lon(self.at.lon + q[0] / self.mx), (self.at.lat + q[1] / self.my).clamp(-90.0, 90.0))
    }

    /// Metres in a degree of longitude and of latitude here.
    pub fn metres_per_degree(&self) -> [f64; 2] {
        [self.mx, self.my]
    }
}

/// What a street is: its usual width and how it is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum StreetClass {
    Avenue,
    #[default]
    Street,
    Lane,
    Path,
}

impl StreetClass {
    pub const ALL: [StreetClass; 4] = [StreetClass::Avenue, StreetClass::Street, StreetClass::Lane, StreetClass::Path];
    pub fn name(self) -> &'static str {
        match self {
            StreetClass::Avenue => "大道",
            StreetClass::Street => "街道",
            StreetClass::Lane => "小巷",
            StreetClass::Path => "步道",
        }
    }
    /// Its usual width between the building lines, metres.
    pub fn width(self) -> f64 {
        match self {
            StreetClass::Avenue => 24.0,
            StreetClass::Street => 12.0,
            StreetClass::Lane => 6.0,
            StreetClass::Path => 3.0,
        }
    }
    /// Fill and casing colours.
    pub fn colors(self) -> ([u8; 4], [u8; 4]) {
        match self {
            StreetClass::Avenue => ([252, 236, 170, 255], [196, 170, 110, 255]),
            StreetClass::Street => ([255, 255, 255, 255], [190, 184, 176, 255]),
            StreetClass::Lane => ([250, 248, 244, 255], [200, 194, 186, 255]),
            StreetClass::Path => ([236, 226, 206, 255], [204, 190, 166, 255]),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Street {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The centre line.
    pub pts: Vec<LonLat>,
    /// Width between the building lines, metres.
    pub width: f64,
    #[serde(default)]
    pub class: StreetClass,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i32>,
}

impl Street {
    pub fn new(pts: Vec<LonLat>, class: StreetClass) -> Self {
        Self { name: String::new(), pts, width: class.width(), class, from: None, until: None }
    }
}

/// What a piece of open ground is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PlotKind {
    #[default]
    Block,
    Park,
    Square,
    Water,
    Field,
    Cemetery,
    /// A lot with no street to it: a garden or yard behind the houses.
    Yard,
    /// A town's built-up extent, under its blocks: what shows of it from afar.
    Town,
}

impl PlotKind {
    pub const ALL: [PlotKind; 8] = [PlotKind::Block, PlotKind::Park, PlotKind::Square, PlotKind::Water, PlotKind::Field, PlotKind::Cemetery, PlotKind::Yard, PlotKind::Town];
    pub fn name(self) -> &'static str {
        match self {
            PlotKind::Block => "街区",
            PlotKind::Park => "公园",
            PlotKind::Square => "广场",
            PlotKind::Water => "水面",
            PlotKind::Field => "农田",
            PlotKind::Cemetery => "墓地",
            PlotKind::Yard => "庭院",
            PlotKind::Town => "城区",
        }
    }
    pub fn color(self) -> [u8; 4] {
        match self {
            PlotKind::Block => [238, 233, 225, 255],
            PlotKind::Park => [198, 226, 176, 255],
            PlotKind::Square => [240, 232, 214, 255],
            PlotKind::Water => [168, 204, 232, 255],
            PlotKind::Field => [234, 230, 190, 255],
            PlotKind::Cemetery => [204, 220, 198, 255],
            PlotKind::Yard => [222, 234, 206, 255],
            PlotKind::Town => [206, 198, 190, 255],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plot {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The outline (first point not repeated) and any holes.
    pub ring: Vec<LonLat>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<LonLat>>,
    #[serde(default)]
    pub kind: PlotKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i32>,
}

impl Plot {
    pub fn new(ring: Vec<LonLat>, kind: PlotKind) -> Self {
        Self { name: String::new(), ring, holes: vec![], kind, from: None, until: None }
    }
}

/// What a building is used for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Use {
    #[default]
    Housing,
    Shops,
    Works,
    Public,
    Temple,
    Fort,
}

impl Use {
    pub const ALL: [Use; 6] = [Use::Housing, Use::Shops, Use::Works, Use::Public, Use::Temple, Use::Fort];
    pub fn name(self) -> &'static str {
        match self {
            Use::Housing => "住宅",
            Use::Shops => "商铺",
            Use::Works => "工坊",
            Use::Public => "公共建筑",
            Use::Temple => "宗教建筑",
            Use::Fort => "军事建筑",
        }
    }
    pub fn color(self) -> [u8; 4] {
        match self {
            Use::Housing => [214, 202, 188, 255],
            Use::Shops => [226, 190, 160, 255],
            Use::Works => [196, 194, 204, 255],
            Use::Public => [200, 184, 214, 255],
            Use::Temple => [222, 200, 150, 255],
            Use::Fort => [180, 170, 160, 255],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Building {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The footprint (first point not repeated).
    pub ring: Vec<LonLat>,
    /// Floors above the ground.
    pub levels: u8,
    #[serde(rename = "use", default)]
    pub usage: Use,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i32>,
}

impl Building {
    pub fn new(ring: Vec<LonLat>, levels: u8, usage: Use) -> Self {
        Self { name: String::new(), ring, levels, usage, from: None, until: None }
    }
}

/// One item of a plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UrbanRef {
    Street(UrbanId),
    Plot(UrbanId),
    Building(UrbanId),
}

impl UrbanRef {
    pub fn id(self) -> UrbanId {
        let (UrbanRef::Street(id) | UrbanRef::Plot(id) | UrbanRef::Building(id)) = self;
        id
    }
}

/// A map's streets, plots and buildings (ids from one counter).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UrbanPlan {
    next: UrbanId,
    #[serde(default)]
    pub streets: OrdMap<UrbanId, Street>,
    #[serde(default)]
    pub plots: OrdMap<UrbanId, Plot>,
    #[serde(default)]
    pub buildings: OrdMap<UrbanId, Building>,
}

impl UrbanPlan {
    pub fn is_empty(&self) -> bool {
        self.streets.is_empty() && self.plots.is_empty() && self.buildings.is_empty()
    }
    pub fn len(&self) -> usize {
        self.streets.len() + self.plots.len() + self.buildings.len()
    }
    fn alloc(&mut self) -> UrbanId {
        self.next += 1;
        self.next
    }
    pub fn add_street(&mut self, s: Street) -> UrbanId {
        let id = self.alloc();
        self.streets.insert(id, s);
        id
    }
    pub fn add_plot(&mut self, p: Plot) -> UrbanId {
        let id = self.alloc();
        self.plots.insert(id, p);
        id
    }
    pub fn add_building(&mut self, b: Building) -> UrbanId {
        let id = self.alloc();
        self.buildings.insert(id, b);
        id
    }
    pub fn remove(&mut self, r: UrbanRef) -> bool {
        match r {
            UrbanRef::Street(id) => self.streets.remove(&id).is_some(),
            UrbanRef::Plot(id) => self.plots.remove(&id).is_some(),
            UrbanRef::Building(id) => self.buildings.remove(&id).is_some(),
        }
    }

    /// Takes an item away from `year` on, leaving its past as it was: one
    /// there before `year` now ends the year before; one that begins in
    /// `year` or later goes; one already gone by then stays as it is. With
    /// no year selected (every year at once) it goes. Whether anything
    /// changed.
    pub fn retire(&mut self, r: UrbanRef, year: Option<i32>) -> bool {
        fn cut(from: Option<i32>, until: &mut Option<i32>, year: Option<i32>) -> Retire {
            match year {
                None => Retire::Remove,
                Some(y) if until.is_some_and(|t| t < y) => Retire::Keep,
                Some(y) if from.is_some_and(|f| f >= y) => Retire::Remove,
                Some(y) => {
                    *until = Some(y - 1);
                    Retire::Ended
                }
            }
        }
        let how = match r {
            UrbanRef::Street(id) => self.streets.get_mut(&id).map(|x| cut(x.from, &mut x.until, year)),
            UrbanRef::Plot(id) => self.plots.get_mut(&id).map(|x| cut(x.from, &mut x.until, year)),
            UrbanRef::Building(id) => self.buildings.get_mut(&id).map(|x| cut(x.from, &mut x.until, year)),
        };
        match how {
            Some(Retire::Remove) => self.remove(r),
            Some(Retire::Ended) => true,
            Some(Retire::Keep) | None => false,
        }
    }
    pub fn contains(&self, r: UrbanRef) -> bool {
        match r {
            UrbanRef::Street(id) => self.streets.contains_key(&id),
            UrbanRef::Plot(id) => self.plots.contains_key(&id),
            UrbanRef::Building(id) => self.buildings.contains_key(&id),
        }
    }

    /// Checks a plan read from a file or a script.
    pub fn validate(&self) -> Result<(), String> {
        if self.len() > 4 * MAX_FILL_ITEMS * 5 {
            return Err("城市平面的要素过多".into());
        }
        let ok = |p: &LonLat| p.lon.is_finite() && p.lat.is_finite() && (-90.0..=90.0).contains(&p.lat);
        let max = self.streets.keys().chain(self.plots.keys()).chain(self.buildings.keys()).copied().max().unwrap_or(0);
        if max > self.next {
            return Err("城市平面的编号无效".into());
        }
        for s in self.streets.values() {
            if s.pts.len() < 2 || !s.pts.iter().all(ok) || !(s.width.is_finite() && s.width > 0.0 && s.width <= 1000.0) {
                return Err("街道的点或宽度无效".into());
            }
        }
        for p in self.plots.values() {
            if p.ring.len() < 3 || !p.ring.iter().all(ok) || p.holes.iter().any(|h| h.len() < 3 || !h.iter().all(ok)) {
                return Err("地块的轮廓无效".into());
            }
        }
        for b in self.buildings.values() {
            if b.ring.len() < 3 || !b.ring.iter().all(ok) {
                return Err("建筑的轮廓无效".into());
            }
        }
        Ok(())
    }

    /// The figures of what is shown in `year` (everything without a year).
    pub fn stats(&self, radius_km: f64, year: Option<i32>) -> UrbanStats {
        let mut st = UrbanStats::default();
        for s in self.streets.values().filter(|s| in_years(s.from, s.until, year)) {
            let pl = Plane::around(&s.pts, radius_km);
            st.street_m += s.pts.windows(2).map(|w| dist(pl.to_m(w[0]), pl.to_m(w[1]))).sum::<f64>();
            st.streets += 1;
        }
        for p in self.plots.values().filter(|p| in_years(p.from, p.until, year)) {
            match p.kind {
                PlotKind::Block => st.blocks += 1,
                PlotKind::Park | PlotKind::Square | PlotKind::Cemetery => st.open += 1,
                _ => {}
            }
        }
        for b in self.buildings.values().filter(|b| in_years(b.from, b.until, year)) {
            let pl = Plane::around(&b.ring, radius_km);
            let ring: Vec<P2> = b.ring.iter().map(|p| pl.to_m(*p)).collect();
            st.add_building(geom::signed_area(&ring).abs(), b.levels, b.usage);
        }
        st
    }

    /// The item at `p`, within `tol` metres of a street's edge: a building
    /// first, then a street, then a plot. Only what is shown in `year`.
    pub fn hit(&self, p: LonLat, radius_km: f64, tol: f64, year: Option<i32>) -> Option<UrbanRef> {
        let pl = Plane::new(p, radius_km);
        let inside = |ring: &[LonLat]| {
            let r: Vec<P2> = ring.iter().map(|q| pl.to_m(*q)).collect();
            geom::point_in_poly([0.0, 0.0], &r)
        };
        let near = |pts: &[LonLat]| pts.iter().any(|q| {
            let m = pl.to_m(*q);
            m[0].abs() < 50_000.0 && m[1].abs() < 50_000.0
        });
        if let Some((id, _)) = self.buildings.iter().find(|(_, b)| in_years(b.from, b.until, year) && near(&b.ring) && inside(&b.ring)) {
            return Some(UrbanRef::Building(*id));
        }
        let street = self.streets.iter().filter(|(_, s)| in_years(s.from, s.until, year) && near(&s.pts)).map(|(id, s)| {
            let d = s.pts.windows(2).map(|w| seg_dist([0.0, 0.0], pl.to_m(w[0]), pl.to_m(w[1]))).fold(f64::INFINITY, f64::min);
            (*id, d - s.width * 0.5)
        }).filter(|(_, d)| *d <= tol).min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((id, _)) = street {
            return Some(UrbanRef::Street(id));
        }
        // the smallest plot around the point
        self.plots.iter().filter(|(_, q)| in_years(q.from, q.until, year) && near(&q.ring) && inside(&q.ring) && !q.holes.iter().any(|h| inside(h)))
            .min_by(|a, b| ring_area(&pl, &a.1.ring).total_cmp(&ring_area(&pl, &b.1.ring)))
            .map(|(id, _)| UrbanRef::Plot(*id))
    }

    /// Takes away, from `year` on (see [`UrbanPlan::retire`]), the plots
    /// and buildings with their middle inside `ring` (and the streets wholly
    /// inside too, unless `keep_streets`); returns how many were taken away
    /// or ended.
    pub fn clear_inside(&mut self, ring: &[LonLat], radius_km: f64, keep_streets: bool, year: Option<i32>) -> usize {
        let pl = Plane::around(ring, radius_km);
        let outline: Vec<P2> = ring.iter().map(|p| pl.to_m(*p)).collect();
        let mid_inside = |pts: &[LonLat]| {
            let m: Vec<P2> = pts.iter().map(|p| pl.to_m(*p)).collect();
            let c = [m.iter().map(|q| q[0]).sum::<f64>() / m.len() as f64, m.iter().map(|q| q[1]).sum::<f64>() / m.len() as f64];
            geom::point_in_poly(c, &outline)
        };
        let mut gone: Vec<UrbanRef> = Vec::new();
        gone.extend(self.plots.iter().filter(|(_, p)| mid_inside(&p.ring)).map(|(id, _)| UrbanRef::Plot(*id)));
        gone.extend(self.buildings.iter().filter(|(_, b)| mid_inside(&b.ring)).map(|(id, _)| UrbanRef::Building(*id)));
        if !keep_streets {
            gone.extend(self.streets.iter().filter(|(_, s)| s.pts.iter().all(|p| geom::point_in_poly(pl.to_m(*p), &outline))).map(|(id, _)| UrbanRef::Street(*id)));
        }
        gone.into_iter().filter(|r| self.retire(*r, year)).count()
    }
}

/// What taking an item away from a year does to it.
enum Retire {
    Keep,
    Ended,
    Remove,
}

/// A town's figures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UrbanStats {
    pub streets: usize,
    /// Length of the streets' centre lines, metres.
    pub street_m: f64,
    pub blocks: usize,
    /// Parks, squares and cemeteries.
    pub open: usize,
    pub buildings: usize,
    /// Ground covered by buildings, and their floor area, m².
    pub footprint_m2: f64,
    pub floor_m2: f64,
    /// Residents and jobs the floor area holds.
    pub people: f64,
    pub jobs: f64,
}

impl UrbanStats {
    fn add_building(&mut self, area: f64, levels: u8, usage: Use) {
        let floor = area * f64::from(levels.max(1));
        self.buildings += 1;
        self.footprint_m2 += area;
        self.floor_m2 += floor;
        match usage {
            Use::Housing => self.people += floor / FLOOR_PER_PERSON,
            // homes above the shops
            Use::Shops => {
                let ground = area;
                self.jobs += ground / FLOOR_PER_JOB;
                self.people += (floor - ground) / FLOOR_PER_PERSON;
            }
            Use::Works | Use::Public | Use::Temple | Use::Fort => self.jobs += floor / FLOOR_PER_JOB,
        }
    }
}

fn dist(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn seg_dist(p: P2, a: P2, b: P2) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    dist(p, [a[0] + dx * t, a[1] + dy * t])
}

fn ring_area(pl: &Plane, ring: &[LonLat]) -> f64 {
    let r: Vec<P2> = ring.iter().map(|q| pl.to_m(*q)).collect();
    geom::signed_area(&r).abs()
}

/// Turns a drawn outline square: the edges nearest to the main direction
/// (or across it) become exactly parallel (or perpendicular) to it, and
/// points between two edges of the same way are dropped. A footprint drawn
/// by hand comes out with right angles. Leaves outlines with fewer than
/// four turns as they are.
pub fn square_up(ring: &[LonLat], radius_km: f64) -> Vec<LonLat> {
    let n = ring.len();
    if n < 4 {
        return ring.to_vec();
    }
    let pl = Plane::around(ring, radius_km);
    let m: Vec<P2> = ring.iter().map(|p| pl.to_m(*p)).collect();
    // the main direction: edge directions folded by four, weighted by length
    let (mut c, mut s) = (0.0, 0.0);
    for i in 0..n {
        let (a, b) = (m[i], m[(i + 1) % n]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let (l, phi) = (dx.hypot(dy), dy.atan2(dx));
        c += l * (4.0 * phi).cos();
        s += l * (4.0 * phi).sin();
    }
    let theta = s.atan2(c) / 4.0;
    let (ct, st) = (theta.cos(), theta.sin());
    let rot: Vec<P2> = m.iter().map(|p| [p[0] * ct + p[1] * st, -p[0] * st + p[1] * ct]).collect();
    // each edge along (true) or across (false); runs of the same way merge
    let along: Vec<bool> = (0..n).map(|i| {
        let (a, b) = (rot[i], rot[(i + 1) % n]);
        (b[0] - a[0]).abs() >= (b[1] - a[1]).abs()
    }).collect();
    let Some(start) = (0..n).find(|&i| along[i] != along[(i + n - 1) % n]) else { return ring.to_vec() };
    // runs: (way, the points on it)
    let mut runs: Vec<(bool, Vec<P2>)> = Vec::new();
    for k in 0..n {
        let i = (start + k) % n;
        let (a, b) = (rot[i], rot[(i + 1) % n]);
        match runs.last_mut() {
            Some((w, pts)) if *w == along[i] => pts.push(b),
            _ => runs.push((along[i], vec![a, b])),
        }
    }
    if runs.len() < 4 || runs.len() % 2 == 1 {
        return ring.to_vec();
    }
    // a run's line: the mean across it, weighted by the run's segment lengths
    let level: Vec<f64> = runs.iter().map(|(w, pts)| {
        let k = usize::from(*w);
        let (mut sum, mut wt) = (0.0, 0.0);
        for q in pts.windows(2) {
            let l = dist(q[0], q[1]).max(1e-9);
            sum += (q[0][k] + q[1][k]) * 0.5 * l;
            wt += l;
        }
        sum / wt
    }).collect();
    let r = runs.len();
    let out: Vec<P2> = (0..r).map(|j| {
        // the corner where run j-1 ends and run j begins
        let (prev, cur) = ((j + r - 1) % r, j);
        let (y, x) = if runs[cur].0 { (level[cur], level[prev]) } else { (level[prev], level[cur]) };
        [x * ct - y * st, x * st + y * ct]
    }).collect();
    out.into_iter().map(|q| pl.to_ll(q)).collect()
}

/// How [`fill`] lays a town out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FillSpec {
    /// Street spacing along and across the grid, metres.
    pub block: [f64; 2],
    /// Every n-th street of the grid, counted from the middle, is an avenue
    /// (0: none).
    pub avenue_every: u32,
    /// The grid's direction, degrees anticlockwise from east; `None` along
    /// the streets already there or else the outline's long side.
    pub angle: Option<f64>,
    /// How much the streets wander, 0 (straight) to 1 (an old town).
    pub organic: f64,
    /// Lot frontage and depth, metres.
    pub lot: [f64; 2],
    /// Space left between a building and its lot's edges, metres.
    pub setback: f64,
    /// Floors in the middle and at the edge.
    pub levels: [u8; 2],
    /// Share of the blocks left as parks.
    pub parks: f64,
    pub detail: Detail,
    pub seed: u64,
    /// The most items the fill may make.
    #[serde(default = "max_fill_items")]
    pub limit: usize,
}

fn max_fill_items() -> usize {
    MAX_FILL_ITEMS
}

impl Default for FillSpec {
    fn default() -> Self {
        Self { block: [120.0, 80.0], avenue_every: 4, angle: None, organic: 0.0, lot: [14.0, 22.0], setback: 1.5, levels: [5, 2], parks: 0.06, detail: Detail::Buildings, seed: 1, limit: MAX_FILL_ITEMS }
    }
}

/// How far [`fill`] goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Detail {
    Streets,
    Blocks,
    #[default]
    Buildings,
}

impl Detail {
    pub const ALL: [Detail; 3] = [Detail::Streets, Detail::Blocks, Detail::Buildings];
    pub fn name(self) -> &'static str {
        match self {
            Detail::Streets => "只有街道",
            Detail::Blocks => "街道与街区",
            Detail::Buildings => "街道、街区与建筑",
        }
    }
}

/// What a fill makes, not yet in the plan.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fill {
    pub streets: Vec<Street>,
    pub plots: Vec<Plot>,
    pub buildings: Vec<Building>,
    pub stats: UrbanStats,
    /// The grid's direction used, degrees.
    pub angle: f64,
}

impl Fill {
    pub fn len(&self) -> usize {
        self.streets.len() + self.plots.len() + self.buildings.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn to_poly(ring: &[P2]) -> Polygon<f64> {
    Polygon::new(LineString::from(ring.iter().map(|p| (p[0], p[1])).collect::<Vec<_>>()), vec![])
}

/// The outer ring of a polygon, first point not repeated.
fn exterior(p: &Polygon<f64>) -> Vec<P2> {
    let mut r: Vec<P2> = p.exterior().coords().map(|c| [c.x, c.y]).collect();
    if r.len() > 1 && r.first() == r.last() {
        r.pop();
    }
    r
}

fn interiors(p: &Polygon<f64>) -> Vec<Vec<P2>> {
    p.interiors().iter().map(|h| {
        let mut r: Vec<P2> = h.coords().map(|c| [c.x, c.y]).collect();
        if r.len() > 1 && r.first() == r.last() {
            r.pop();
        }
        r
    }).collect()
}

/// Is the ring convex (either way round)?
fn convex(r: &[P2]) -> bool {
    let n = r.len();
    let (mut pos, mut neg) = (false, false);
    for i in 0..n {
        let (a, b, c) = (r[i], r[(i + 1) % n], r[(i + 2) % n]);
        let z = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
        let l = dist(a, b) * dist(b, c);
        if z > 1e-9 * l {
            pos = true;
        } else if z < -1e-9 * l {
            neg = true;
        }
    }
    !(pos && neg)
}

/// The part of a convex ring on the left of the line through `a` along `d`
/// (right with `left` false).
fn half(ring: &[P2], a: P2, d: P2, left: bool) -> Vec<P2> {
    let side = |p: P2| {
        let s = d[0] * (p[1] - a[1]) - d[1] * (p[0] - a[0]);
        if left { s } else { -s }
    };
    let n = ring.len();
    let mut out = Vec::with_capacity(n + 2);
    for i in 0..n {
        let (p, q) = (ring[i], ring[(i + 1) % n]);
        let (sp, sq) = (side(p), side(q));
        if sp >= 0.0 {
            out.push(p);
        }
        if (sp >= 0.0) != (sq >= 0.0) {
            let t = sp / (sp - sq);
            out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
        }
    }
    out
}

/// A ring cut in two by the line through `a` along `d`: the pieces.
fn cut(ring: &[P2], a: P2, d: P2) -> Vec<Vec<P2>> {
    if convex(ring) {
        return [half(ring, a, d, true), half(ring, a, d, false)].into_iter().filter(|r| r.len() >= 3).collect();
    }
    let big = ring.iter().map(|p| dist(*p, a)).fold(0.0, f64::max) * 4.0 + 1.0;
    let l = d[0].hypot(d[1]).max(1e-12);
    let (u, v) = ([d[0] / l * big, d[1] / l * big], [-d[1] / l * big, d[0] / l * big]);
    let poly = to_poly(ring);
    let mut out = Vec::new();
    for s in [1.0, -1.0] {
        let box_ = to_poly(&[[a[0] - u[0], a[1] - u[1]], [a[0] + u[0], a[1] + u[1]], [a[0] + u[0] + s * v[0], a[1] + u[1] + s * v[1]], [a[0] - u[0] + s * v[0], a[1] - u[1] + s * v[1]]]);
        for p in poly.intersection(&box_) {
            out.push(exterior(&p));
        }
    }
    out.retain(|r| r.len() >= 3);
    out
}

/// The oriented bounding box of a ring: its middle, long side (unit
/// direction, length) and short side length.
fn obb(ring: &[P2]) -> Option<(P2, P2, f64, f64)> {
    let rect = to_poly(ring).minimum_rotated_rect()?;
    let c = exterior(&rect);
    if c.len() < 4 {
        return None;
    }
    let (e1, e2) = ([c[1][0] - c[0][0], c[1][1] - c[0][1]], [c[2][0] - c[1][0], c[2][1] - c[1][1]]);
    let (l1, l2) = (e1[0].hypot(e1[1]), e2[0].hypot(e2[1]));
    let mid = [(c[0][0] + c[2][0]) * 0.5, (c[0][1] + c[2][1]) * 0.5];
    let (long, ll, sl) = if l1 >= l2 { (e1, l1, l2) } else { (e2, l2, l1) };
    if ll <= 0.0 {
        return None;
    }
    Some((mid, [long[0] / ll, long[1] / ll], ll, sl))
}

/// Is `p` on one of the ring's edges (within 5 cm)?
fn on_ring(p: P2, ring: &[P2]) -> bool {
    (0..ring.len()).any(|i| seg_dist(p, ring[i], ring[(i + 1) % ring.len()]) < 0.05)
}

/// The longest side of `ring` lying on the block's edge (its street
/// frontage): unit direction and length.
fn frontage(ring: &[P2], block: &[P2]) -> Option<(P2, f64)> {
    (0..ring.len()).filter_map(|i| {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let l = dist(a, b);
        (l > 1.0 && on_ring([(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], block)).then(|| ([(b[0] - a[0]) / l, (b[1] - a[1]) / l], l))
    }).max_by(|x, y| x.1.total_cmp(&y.1))
}

/// Lots of about `lot` (frontage, depth) cut from `ring`, a piece of
/// `block`. A block deeper than two lots is first halved along its length
/// into two rows back to back; after that each piece is cut across its
/// street frontage, so both halves keep a side on the street.
fn lots(ring: Vec<P2>, block: &[P2], lot: [f64; 2], rng: &mut Rng, out: &mut Vec<Vec<P2>>, depth: u32) {
    let area = geom::signed_area(&ring).abs();
    if area <= lot[0] * lot[1] * 1.7 || depth >= 18 {
        out.push(ring);
        return;
    }
    let Some((mid, long, ll, sl)) = obb(&ring) else {
        out.push(ring);
        return;
    };
    // where the cut goes through, and its direction
    let (at, along) = if sl > lot[1] * 2.5 {
        // two rows: a cut along the long side, through the middle
        let t = rng.range(-0.04, 0.04) * sl;
        ([mid[0] - long[1] * t, mid[1] + long[0] * t], long)
    } else {
        let Some((dir, _)) = frontage(&ring, block) else {
            out.push(ring);
            return;
        };
        // the piece's extent along its frontage
        let proj: Vec<f64> = ring.iter().map(|p| p[0] * dir[0] + p[1] * dir[1]).collect();
        let (lo, hi) = (proj.iter().copied().fold(f64::INFINITY, f64::min), proj.iter().copied().fold(f64::NEG_INFINITY, f64::max));
        if hi - lo < lot[0] * 1.5 {
            // narrow and deep: one lot
            let _ = ll;
            out.push(ring);
            return;
        }
        let s = lo + (hi - lo) * rng.range(0.42, 0.58) - (mid[0] * dir[0] + mid[1] * dir[1]);
        ([mid[0] + dir[0] * s, mid[1] + dir[1] * s], [-dir[1], dir[0]])
    };
    let pieces = cut(&ring, at, along);
    if pieces.len() < 2 {
        out.push(ring);
        return;
    }
    for p in pieces {
        if geom::signed_area(&p).abs() > 1.0 {
            lots(p, block, lot, rng, out, depth + 1);
        }
    }
}

/// A convex ring with every edge moved `d` inwards (empty when nothing is left).
fn inset_convex(ring: &[P2], d: f64) -> Vec<P2> {
    let ccw = geom::signed_area(ring) > 0.0;
    let mut r = ring.to_vec();
    let n = ring.len();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy);
        if l < 1e-9 {
            continue;
        }
        // the inward normal
        let nrm = if ccw { [-dy / l, dx / l] } else { [dy / l, -dx / l] };
        let a2 = [a[0] + nrm[0] * d, a[1] + nrm[1] * d];
        r = half(&r, a2, [dx, dy], ccw);
        if r.len() < 3 {
            return vec![];
        }
    }
    r
}

/// A building's footprint on a lot: the lot set back by `d`.
fn footprint(lot: &[P2], d: f64) -> Option<Vec<P2>> {
    let r = if convex(lot) {
        inset_convex(lot, d)
    } else {
        let style = BufferStyle::new(-d).line_join(LineJoin::Miter(2.0));
        to_poly(lot).buffer_with_style(style).into_iter().max_by(|a, b| geom::signed_area(&exterior(a)).abs().total_cmp(&geom::signed_area(&exterior(b)).abs())).map(|p| exterior(&p))?
    };
    (r.len() >= 3 && geom::signed_area(&r).abs() >= 24.0).then_some(r)
}

/// A wandering line: offsets across it, the sum of three waves of random phase.
fn wander(rng: &mut Rng, amp: f64, wave: f64) -> impl Fn(f64) -> f64 {
    let ph: Vec<(f64, f64, f64)> = (0..3).map(|k| (rng.range(0.0, std::f64::consts::TAU), wave / (k as f64 + 1.0), amp / (k as f64 + 1.5))).collect();
    move |s: f64| ph.iter().map(|(p, w, a)| a * (s / w * std::f64::consts::TAU + p).sin()).sum()
}

/// The main direction of the street segments inside `outline` (degrees), if
/// there are enough of them.
fn street_direction(plan: &UrbanPlan, pl: &Plane, outline: &[P2]) -> Option<f64> {
    let (mut c, mut s, mut total) = (0.0, 0.0, 0.0);
    for st in plan.streets.values() {
        let m: Vec<P2> = st.pts.iter().map(|p| pl.to_m(*p)).collect();
        for w in m.windows(2) {
            let mid = [(w[0][0] + w[1][0]) * 0.5, (w[0][1] + w[1][1]) * 0.5];
            if !geom::point_in_poly(mid, outline) {
                continue;
            }
            let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
            let (l, phi) = (dx.hypot(dy), dy.atan2(dx));
            c += l * (4.0 * phi).cos();
            s += l * (4.0 * phi).sin();
            total += l;
        }
    }
    (total > 50.0 && c.hypot(s) > 0.3 * total).then(|| (s.atan2(c) / 4.0).to_degrees())
}

/// Lays a town out inside `ring` (longitude and latitude) on a world of
/// radius `radius_km`, around the streets of `existing` (blocks are cut by
/// them too, and the grid follows them). Deterministic for a spec.
pub fn fill(ring: &[LonLat], radius_km: f64, spec: &FillSpec, existing: Option<&UrbanPlan>) -> Result<Fill, String> {
    if ring.len() < 3 {
        return Err("轮廓至少需要三个点".into());
    }
    if !(spec.block[0] >= 20.0 && spec.block[1] >= 20.0 && spec.lot[0] >= 4.0 && spec.lot[1] >= 4.0 && spec.setback >= 0.0 && spec.setback.is_finite()) {
        return Err("街区或地块的尺寸过小".into());
    }
    let pl = Plane::around(ring, radius_km);
    let outline: Vec<P2> = ring.iter().map(|p| pl.to_m(*p)).collect();
    let area = geom::signed_area(&outline).abs();
    if area < spec.block[0] * spec.block[1] * 0.5 {
        return Err("范围太小，放不下一个街区".into());
    }
    let lot_area = spec.lot[0] * spec.lot[1];
    let estimate = match spec.detail {
        Detail::Buildings => area / lot_area * 2.0,
        Detail::Blocks => area / (spec.block[0] * spec.block[1]) * 2.0,
        Detail::Streets => area / (spec.block[0] * spec.block[1]) * 0.1,
    };
    let limit = spec.limit.min(MAX_FILL_ITEMS);
    if estimate > limit as f64 {
        let hint = if limit < MAX_FILL_ITEMS { "，或在城市的街区画板中生成" } else { "" };
        return Err(format!("范围太大：约 {:.1} km²，按这一细节会生成约 {:.0} 个要素（上限 {limit}）。请缩小范围或降低细节{hint}", area / 1e6, estimate));
    }
    let mut rng = Rng::new(spec.seed ^ 0x5eed_c17e);
    let outline_poly = to_poly(&outline);
    let angle = spec.angle.or_else(|| existing.and_then(|e| street_direction(e, &pl, &outline))).unwrap_or_else(|| {
        obb(&outline).map_or(0.0, |(_, d, _, _)| d[1].atan2(d[0]).to_degrees())
    });
    let (ca, sa) = (angle.to_radians().cos(), angle.to_radians().sin());
    let to_grid = |p: P2| [p[0] * ca + p[1] * sa, -p[0] * sa + p[1] * ca];
    let from_grid = |q: P2| [q[0] * ca - q[1] * sa, q[0] * sa + q[1] * ca];
    let g: Vec<P2> = outline.iter().map(|p| to_grid(*p)).collect();
    let (u0, u1) = (g.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min), g.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max));
    let (v0, v1) = (g.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min), g.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max));
    let organic = spec.organic.clamp(0.0, 1.0);
    // the streets: lines along u (spaced block[1]) and along v (block[0]),
    // the middle ones avenues
    let mut lines: Vec<(StreetClass, Vec<P2>)> = Vec::new();
    for (along_u, spacing, lo, hi, a0, a1) in [(true, spec.block[1], v0, v1, u0, u1), (false, spec.block[0], u0, u1, v0, v1)] {
        let mid = (lo + hi) * 0.5;
        let count = ((hi - lo) / spacing).ceil() as i64 + 1;
        let first = mid - (count / 2) as f64 * spacing;
        let step = spacing.min(if along_u { spec.block[0] } else { spec.block[1] }) / 4.0;
        for k in 0..=count {
            let off = first + k as f64 * spacing + if organic > 0.0 { rng.range(-0.15, 0.15) * organic * spacing } else { 0.0 };
            if off < lo - spacing || off > hi + spacing {
                continue;
            }
            let class = if spec.avenue_every > 0 && (k - count / 2).rem_euclid(i64::from(spec.avenue_every)) == 0 { StreetClass::Avenue } else { StreetClass::Street };
            let bend = wander(&mut rng, organic * spacing * 0.22, spacing * 2.5);
            let (s0, s1) = (a0 - spacing, a1 + spacing);
            // (straight streets need only their ends)
            let n = if organic > 0.0 { ((s1 - s0) / step).ceil().max(1.0) as usize } else { 1 };
            let pts: Vec<P2> = (0..=n).map(|i| {
                let s = s0 + (s1 - s0) * i as f64 / n as f64;
                let o = off + bend(s);
                from_grid(if along_u { [s, o] } else { [o, s] })
            }).collect();
            lines.push((class, pts));
        }
    }
    // clipped to the outline; short stubs dropped
    let mut streets: Vec<Street> = Vec::new();
    let mut by_class: std::collections::BTreeMap<StreetClass, Vec<LineString<f64>>> = Default::default();
    for (class, pts) in lines {
        let mls = MultiLineString::new(vec![LineString::from(pts.iter().map(|p| (p[0], p[1])).collect::<Vec<_>>())]);
        for piece in outline_poly.clip(&mls, false) {
            let m: Vec<P2> = piece.coords().map(|c| [c.x, c.y]).collect();
            let len: f64 = m.windows(2).map(|w| dist(w[0], w[1])).sum();
            if m.len() < 2 || len < spec.block[0].min(spec.block[1]) * 0.3 {
                continue;
            }
            by_class.entry(class).or_default().push(piece.clone());
            streets.push(Street::new(m.iter().map(|q| pl.to_ll(*q)).collect(), class));
        }
    }
    // the streets already there that come near
    if let Some(e) = existing {
        let reach = outline.iter().map(|p| p[0].hypot(p[1])).fold(0.0, f64::max) * 1.5 + 100.0;
        for s in e.streets.values() {
            let m: Vec<P2> = s.pts.iter().map(|p| pl.to_m(*p)).collect();
            if m.iter().all(|q| q[0].hypot(q[1]) > reach) {
                continue;
            }
            by_class.entry(s.class).or_default().push(LineString::from(m.iter().map(|p| (p[0], p[1])).collect::<Vec<_>>()));
        }
    }
    let mut stats = UrbanStats { streets: streets.len(), street_m: streets.iter().map(|s| s.pts.windows(2).map(|w| dist(pl.to_m(w[0]), pl.to_m(w[1]))).sum::<f64>()).sum(), ..UrbanStats::default() };
    let mut out = Fill { streets, angle, ..Fill::default() };
    // the built-up extent, under the blocks
    out.plots.push(Plot::new(ring.to_vec(), PlotKind::Town));
    if spec.detail == Detail::Streets {
        out.stats = stats;
        return Ok(out);
    }
    // the ground the streets take, and the blocks they leave
    let mut bands = MultiPolygon::new(vec![]);
    for (class, ls) in &by_class {
        let style = BufferStyle::new(class.width() * 0.5).line_cap(LineCap::Butt).line_join(LineJoin::Round(0.3));
        let b = MultiLineString::new(ls.clone()).buffer_with_style(style);
        bands = if bands.0.is_empty() { b } else { bands.union(&b) };
    }
    let blocks = outline_poly.difference(&bands);
    let min_block = lot_area * 0.6;
    let mut kept: Vec<Polygon<f64>> = blocks.into_iter().filter(|b| geom::signed_area(&exterior(b)).abs() >= min_block).collect();
    // the block nearest the middle is the square
    let centre = {
        let c = geo::Centroid::centroid(&outline_poly).map_or([0.0, 0.0], |p| [p.x(), p.y()]);
        if geom::point_in_poly(c, &outline) { c } else { outline[0] }
    };
    let mid_of = |p: &Polygon<f64>| {
        let e = exterior(p);
        [e.iter().map(|q| q[0]).sum::<f64>() / e.len() as f64, e.iter().map(|q| q[1]).sum::<f64>() / e.len() as f64]
    };
    kept.sort_by(|a, b| dist(mid_of(a), centre).total_cmp(&dist(mid_of(b), centre)));
    let reach = outline.iter().map(|p| dist(*p, centre)).fold(1.0, f64::max);
    let avenues: Vec<Vec<P2>> = out.streets.iter().filter(|s| s.class == StreetClass::Avenue).map(|s| s.pts.iter().map(|p| pl.to_m(*p)).collect()).collect();
    let near_avenue = |p: P2| avenues.iter().any(|a| a.windows(2).any(|w| seg_dist(p, w[0], w[1]) < StreetClass::Avenue.width() * 0.5 + spec.lot[1] * 0.9));
    for (k, block) in kept.iter().enumerate() {
        let ring = exterior(block);
        let holes = interiors(block);
        let kind = if k == 0 && kept.len() >= 6 {
            PlotKind::Square
        } else if rng.next_f64() < spec.parks {
            PlotKind::Park
        } else {
            PlotKind::Block
        };
        out.plots.push(Plot {
            holes: holes.iter().map(|h| h.iter().map(|q| pl.to_ll(*q)).collect()).collect(),
            ..Plot::new(ring.iter().map(|q| pl.to_ll(*q)).collect(), kind)
        });
        match kind {
            PlotKind::Block => stats.blocks += 1,
            _ => stats.open += 1,
        }
        if spec.detail != Detail::Buildings || kind != PlotKind::Block || !holes.is_empty() {
            continue;
        }
        let mut pieces = Vec::new();
        lots(ring.clone(), &ring, spec.lot, &mut rng, &mut pieces, 0);
        for lot in pieces {
            // a lot reaches a street when one of its sides lies on the block's edge
            let access = (0..lot.len()).any(|i| {
                let (a, b) = (lot[i], lot[(i + 1) % lot.len()]);
                dist(a, b) > 1.0 && on_ring([(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], &ring)
            });
            if !access || rng.next_f64() < 0.06 {
                if !access {
                    out.plots.push(Plot::new(lot.iter().map(|q| pl.to_ll(*q)).collect(), PlotKind::Yard));
                }
                continue;
            }
            let Some(fp) = footprint(&lot, spec.setback) else { continue };
            let mid = [fp.iter().map(|q| q[0]).sum::<f64>() / fp.len() as f64, fp.iter().map(|q| q[1]).sum::<f64>() / fp.len() as f64];
            let t = (dist(mid, centre) / reach).clamp(0.0, 1.0);
            let (hi, lo) = (f64::from(spec.levels[0].max(1)), f64::from(spec.levels[1].max(1)));
            let levels = (lo + (hi - lo) * (1.0 - t).powf(1.5) + rng.range(-0.6, 0.6)).round().clamp(1.0, 200.0) as u8;
            let usage = if near_avenue(mid) && rng.next_f64() < 0.7 {
                Use::Shops
            } else if t > 0.6 && rng.next_f64() < 0.15 {
                Use::Works
            } else {
                Use::Housing
            };
            stats.add_building(geom::signed_area(&fp).abs(), levels, usage);
            out.buildings.push(Building::new(fp.iter().map(|q| pl.to_ll(*q)).collect(), levels, usage));
        }
    }
    out.stats = stats;
    Ok(out)
}

/// A board for a town's streets: what lies within `half_km` of `at` on
/// `doc` (land with its lakes, rivers, the plan's items) copied onto a new
/// geographic map in Mercator (true angles, so right angles stay right),
/// with the town as a city at `at`, opening on that window. The land
/// belongs to no one there: the board is for the streets.
pub fn street_board(doc: &Document, at: LonLat, name: &str, half_km: f64) -> Result<Document, String> {
    use crate::overlay::{apply_with_holes, DrawIntent};
    use crate::topo::FaceKind;
    let r = doc.radius();
    let half = half_km.clamp(0.5, 50.0) * 1000.0;
    let pl = Plane::new(at, r);
    let win: Vec<P2> = vec![[-half, -half], [half, -half], [half, half], [-half, half]];
    let window = to_poly(&win);
    let ll: Vec<LonLat> = win.iter().map(|q| pl.to_ll(*q)).collect();
    let wb = bbox_ll(&ll);
    let mut d = Document::new(&format!("{name} · 街区图"), r);
    if doc.background_kind() == FaceKind::Land {
        d.set_background_kind(FaceKind::Land);
    }
    // land (or, on a land background, water) cut to the window
    let wanted = if doc.background_kind() == FaceKind::Land { FaceKind::Water } else { FaceKind::Land };
    let intent = if wanted == FaceKind::Land { DrawIntent::AddLand } else { DrawIntent::CarveWater };
    for (fid, face) in doc.topo.faces.iter() {
        if face.kind != wanted || face.outer.is_empty() || !boxes_meet(face.bbox, wb) {
            continue;
        }
        let (outer, holes) = doc.topo.face_planar(*fid);
        let m = |ring: &[P2]| -> Vec<P2> { ring.iter().map(|q| pl.to_m(LonLat::new(geom::wrap_lon(q[0]), q[1]))).collect() };
        let poly = Polygon::new(LineString::from(m(&outer).iter().map(|p| (p[0], p[1])).collect::<Vec<_>>()),
            holes.iter().map(|h| LineString::from(m(h).iter().map(|p| (p[0], p[1])).collect::<Vec<_>>())).collect());
        for piece in poly.intersection(&window) {
            let ring: Vec<LonLat> = exterior(&piece).iter().map(|q| pl.to_ll(*q)).collect();
            let hs: Vec<Vec<LonLat>> = interiors(&piece).iter().map(|h| h.iter().map(|q| pl.to_ll(*q)).collect()).collect();
            if ring.len() >= 3 {
                d = apply_with_holes(&d, &ring, &hs, intent)?.0;
            }
        }
    }
    // rivers, cut to the window
    for (id, river) in doc.rivers.iter().filter(|(_, x)| x.route.is_none() && !x.hidden) {
        let m: Vec<(f64, f64)> = river.pts.iter().map(|p| {
            let q = pl.to_m(*p);
            (q[0], q[1])
        }).collect();
        if river.pts.iter().all(|p| !in_box(*p, wb)) {
            continue;
        }
        for piece in window.clip(&MultiLineString::new(vec![LineString::from(m)]), false) {
            let pts: Vec<LonLat> = piece.coords().map(|c| pl.to_ll([c.x, c.y])).collect();
            if pts.len() >= 2 {
                let nid = crate::doc::LineId(d.topo.alloc());
                let _ = id;
                d.rivers.insert(nid, crate::doc::LineFeature { pts, ..river.clone() });
            }
        }
    }
    // the plan's items there
    let plan = doc.urban();
    if !plan.is_empty() {
        let near = |pts: &[LonLat]| pts.iter().any(|p| in_box(*p, wb));
        let mut copy = UrbanPlan::default();
        for s in plan.streets.values().filter(|s| near(&s.pts)) {
            copy.add_street(s.clone());
        }
        for p in plan.plots.values().filter(|p| near(&p.ring)) {
            copy.add_plot(p.clone());
        }
        for b in plan.buildings.values().filter(|b| near(&b.ring)) {
            copy.add_building(b.clone());
        }
        if !copy.is_empty() {
            d.urban = Some(Arc::new(copy));
        }
    }
    d.add_city(at, name);
    let [mx, my] = pl.metres_per_degree();
    d.home_view = Some(crate::doc::HomeView {
        projection: crate::projection::Projection::Mercator,
        central_meridian: at.lon,
        globe_latitude: at.lat.clamp(-89.0, 89.0),
        flat_extent: Some([(2.2 * half / mx).clamp(0.011, 360.0), (2.2 * half / my).clamp(0.011, 180.0)]),
    });
    Ok(d)
}

/// The box of some points, longitudes continuous from the first.
fn bbox_ll(pts: &[LonLat]) -> [f64; 4] {
    let a = pts[0];
    pts.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, p| {
        let x = a.lon + geom::lon_delta(a.lon, p.lon);
        [b[0].min(x), b[1].min(p.lat), b[2].max(x), b[3].max(p.lat)]
    })
}

/// Do two boxes meet (longitudes compared every way round)?
fn boxes_meet(a: [f64; 4], b: [f64; 4]) -> bool {
    a[1] <= b[3] && b[1] <= a[3] && [-360.0, 0.0, 360.0].iter().any(|k| a[0] + k <= b[2] && b[0] <= a[2] + k)
}

fn in_box(p: LonLat, b: [f64; 4]) -> bool {
    p.lat >= b[1] && p.lat <= b[3] && [-360.0, 0.0, 360.0].iter().any(|k| p.lon + k >= b[0] && p.lon + k <= b[2])
}

static EMPTY: std::sync::OnceLock<UrbanPlan> = std::sync::OnceLock::new();

impl Document {
    /// The map's city plan (empty when it has none).
    pub fn urban(&self) -> &UrbanPlan {
        self.urban.as_deref().unwrap_or_else(|| EMPTY.get_or_init(UrbanPlan::default))
    }

    pub fn urban_mut(&mut self) -> &mut UrbanPlan {
        Arc::make_mut(self.urban.get_or_insert_with(Default::default))
    }

    /// Puts a fill into the plan, shown from the selected year on; returns
    /// the new items.
    pub fn apply_fill(&mut self, fill: Fill) -> Vec<UrbanRef> {
        let year = self.year;
        let plan = self.urban_mut();
        let mut made = Vec::with_capacity(fill.len());
        for mut s in fill.streets {
            s.from = s.from.or(year);
            made.push(UrbanRef::Street(plan.add_street(s)));
        }
        for mut p in fill.plots {
            p.from = p.from.or(year);
            made.push(UrbanRef::Plot(plan.add_plot(p)));
        }
        for mut b in fill.buildings {
            b.from = b.from.or(year);
            made.push(UrbanRef::Building(plan.add_building(b)));
        }
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f64 = 6371.0;

    /// A square `half` metres each way around (lon, lat).
    fn square(lon: f64, lat: f64, half: f64) -> Vec<LonLat> {
        let pl = Plane::new(LonLat::new(lon, lat), R);
        [[-half, -half], [half, -half], [half, half], [-half, half]].iter().map(|q| pl.to_ll(*q)).collect()
    }

    #[test]
    fn the_plane_is_exact_and_true_to_scale() {
        let pl = Plane::new(LonLat::new(179.99, 45.0), R);
        for q in [[0.0, 0.0], [1234.5, -987.25], [-3000.0, 2500.0]] {
            let back = pl.to_m(pl.to_ll(q));
            assert!((back[0] - q[0]).abs() < 1e-6 && (back[1] - q[1]).abs() < 1e-6, "{back:?}");
        }
        // a degree of latitude is about 111 km
        assert!((pl.metres_per_degree()[1] - 111_195.0).abs() < 10.0);
        // across the date line
        let east = pl.to_ll([2000.0, 0.0]);
        assert!(east.lon < -179.0, "{east:?}");
    }

    #[test]
    fn a_hand_drawn_footprint_is_squared() {
        let pl = Plane::new(LonLat::new(10.0, 50.0), R);
        // a 20 × 12 m house drawn a little crooked, turned 30°
        let (c, s) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
        let raw = [[0.0, 0.0], [20.3, 0.4], [20.0, 12.2], [10.0, 12.1], [-0.3, 11.8]];
        let ring: Vec<LonLat> = raw.iter().map(|p| pl.to_ll([p[0] * c - p[1] * s, p[0] * s + p[1] * c])).collect();
        let sq = square_up(&ring, R);
        assert_eq!(sq.len(), 4, "the point on the straight side goes");
        let m: Vec<P2> = sq.iter().map(|p| pl.to_m(*p)).collect();
        for i in 0..4 {
            let (a, b, d) = (m[i], m[(i + 1) % 4], m[(i + 2) % 4]);
            let dot = (b[0] - a[0]) * (d[0] - b[0]) + (b[1] - a[1]) * (d[1] - b[1]);
            // (exact in the plane it was squared in; this one is a few km off)
            assert!(dot.abs() < 1e-5 * dist(a, b) * dist(b, d), "right angles: {dot}");
        }
        let area = geom::signed_area(&m).abs();
        assert!((area - 240.0).abs() < 12.0, "{area}");
    }

    #[test]
    fn lots_cover_the_block_and_reach_its_edge() {
        let block = vec![[0.0, 0.0], [110.0, 0.0], [110.0, 70.0], [0.0, 70.0]];
        let mut out = Vec::new();
        lots(block.clone(), &block, [14.0, 22.0], &mut Rng::new(3), &mut out, 0);
        let total: f64 = out.iter().map(|r| geom::signed_area(r).abs()).sum();
        assert!((total - 7700.0).abs() < 1e-6, "the lots cover the block: {total}");
        assert!(out.len() >= 16, "{}", out.len());
        // most lots front the street
        let edge = |p: P2| (0..4).any(|i| seg_dist(p, block[i], block[(i + 1) % 4]) < 0.05);
        let fronting = out.iter().filter(|r| (0..r.len()).any(|i| {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            dist(a, b) > 1.0 && edge([(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5])
        })).count();
        assert!(fronting * 10 >= out.len() * 9, "{fronting} of {}", out.len());
        for r in &out {
            let fp = footprint(r, 1.5);
            if let Some(fp) = fp {
                assert!(geom::signed_area(&fp).abs() < geom::signed_area(r).abs());
            }
        }
    }

    #[test]
    fn a_town_fills_its_outline_with_streets_blocks_and_houses() {
        let ring = square(116.4, 39.9, 600.0);
        let f = fill(&ring, R, &FillSpec { angle: Some(0.0), ..FillSpec::default() }, None).unwrap();
        assert!(f.streets.len() >= 20, "{}", f.streets.len());
        assert!(f.streets.iter().any(|s| s.class == StreetClass::Avenue));
        assert!(f.plots.iter().filter(|p| p.kind == PlotKind::Block).count() >= 40);
        assert_eq!(f.plots.iter().filter(|p| p.kind == PlotKind::Square).count(), 1);
        assert!(f.buildings.len() > 500, "{}", f.buildings.len());
        // the figures follow from the buildings
        let s = f.stats;
        assert_eq!(s.buildings, f.buildings.len());
        assert!(s.floor_m2 > s.footprint_m2 * 1.5 && s.people > 5_000.0 && s.jobs > 100.0, "{s:?}");
        // buildings stay inside the outline and off the streets
        let pl = Plane::around(&ring, R);
        let outline: Vec<P2> = ring.iter().map(|p| pl.to_m(*p)).collect();
        let centre_lines: Vec<Vec<P2>> = f.streets.iter().map(|s| s.pts.iter().map(|p| pl.to_m(*p)).collect()).collect();
        for b in f.buildings.iter().step_by(7) {
            for p in &b.ring {
                let m = pl.to_m(*p);
                assert!(geom::point_in_poly(m, &outline) || outline.iter().any(|q| dist(*q, m) < 1.0));
                let d = centre_lines.iter().flat_map(|l| l.windows(2).map(|w| seg_dist(m, w[0], w[1]))).fold(f64::INFINITY, f64::min);
                assert!(d >= StreetClass::Street.width() * 0.5 - 0.01, "a building on a street: {d}");
            }
        }
        // the same spec gives the same town
        let again = fill(&ring, R, &FillSpec { angle: Some(0.0), ..FillSpec::default() }, None).unwrap();
        assert_eq!(again, f);
        // taller in the middle
        let mid_levels: Vec<u8> = f.buildings.iter().filter(|b| dist(pl.to_m(b.ring[0]), [0.0, 0.0]) < 150.0).map(|b| b.levels).collect();
        let edge_levels: Vec<u8> = f.buildings.iter().filter(|b| dist(pl.to_m(b.ring[0]), [0.0, 0.0]) > 500.0).map(|b| b.levels).collect();
        let mean = |v: &[u8]| v.iter().map(|x| f64::from(*x)).sum::<f64>() / v.len().max(1) as f64;
        assert!(mean(&mid_levels) > mean(&edge_levels) + 1.0, "{} {}", mean(&mid_levels), mean(&edge_levels));
    }

    #[test]
    fn the_grid_follows_the_streets_already_there() {
        let ring = square(0.0, 0.0, 400.0);
        let pl = Plane::around(&ring, R);
        let mut plan = UrbanPlan::default();
        let (c, s) = (35f64.to_radians().cos(), 35f64.to_radians().sin());
        plan.add_street(Street::new(vec![pl.to_ll([-300.0 * c, -300.0 * s]), pl.to_ll([300.0 * c, 300.0 * s])], StreetClass::Avenue));
        let f = fill(&ring, R, &FillSpec { detail: Detail::Blocks, ..FillSpec::default() }, Some(&plan)).unwrap();
        assert!((f.angle - 35.0).abs() < 0.5 || (f.angle + 55.0).abs() < 0.5, "{}", f.angle);
        // the blocks keep off the old avenue
        for p in &f.plots {
            for q in &p.ring {
                let m = pl.to_m(*q);
                let d = seg_dist(m, [-300.0 * c, -300.0 * s], [300.0 * c, 300.0 * s]);
                assert!(d > StreetClass::Avenue.width() * 0.5 - 0.05, "{d}");
            }
        }
    }

    #[test]
    fn a_huge_outline_is_refused_and_a_plan_validates() {
        let big = square(0.0, 0.0, 40_000.0);
        assert!(fill(&big, R, &FillSpec::default(), None).is_err());
        assert!(fill(&big, R, &FillSpec { detail: Detail::Streets, ..FillSpec::default() }, None).is_ok());
        let mut d = Document::new("城", R);
        let f = fill(&square(0.0, 0.0, 300.0), R, &FillSpec::default(), None).unwrap();
        let n = f.len();
        let made = d.apply_fill(f);
        assert_eq!(made.len(), n);
        d.urban().validate().unwrap();
        let st = d.urban().stats(R, None);
        assert!(st.buildings > 50 && st.street_m > 1000.0, "{st:?}");
        // something to pick in the middle of a building
        let b = d.urban().buildings.values().next().unwrap().clone();
        let pl = Plane::around(&b.ring, R);
        let mid: Vec<P2> = b.ring.iter().map(|p| pl.to_m(*p)).collect();
        let c = pl.to_ll([mid.iter().map(|q| q[0]).sum::<f64>() / mid.len() as f64, mid.iter().map(|q| q[1]).sum::<f64>() / mid.len() as f64]);
        assert!(matches!(d.urban().hit(c, R, 1.0, None), Some(UrbanRef::Building(_))));
        let gone = d.urban_mut().clear_inside(&square(0.0, 0.0, 1000.0), R, false, None);
        assert_eq!(gone, n);
        assert!(d.urban().is_empty());
    }

    #[test]
    fn taking_away_from_a_year_leaves_the_years_before() {
        let mut plan = UrbanPlan::default();
        let built = |from: Option<i32>, until: Option<i32>| Building { from, until, ..Building::new(square(0.0, 0.0, 10.0), 2, Use::Housing) };
        let old = plan.add_building(built(Some(1700), None));
        let planned = plan.add_building(built(Some(1850), None));
        let gone = plan.add_building(built(Some(1600), Some(1720)));
        let always = plan.add_building(built(None, None));
        let far = plan.add_building(Building { from: Some(1700), ..Building::new(square(1.0, 1.0, 10.0), 2, Use::Housing) });
        let count = |plan: &UrbanPlan, y: i32| plan.buildings.values().filter(|b| in_years(b.from, b.until, Some(y))).count();
        assert_eq!((count(&plan, 1750), count(&plan, 1800), count(&plan, 1900)), (3, 3, 4));
        // cleared in 1800: what stood before ends in 1799, what was to come goes
        let n = plan.clear_inside(&square(0.0, 0.0, 500.0), R, false, Some(1800));
        assert_eq!(n, 3, "the old one and the timeless one end, the planned one goes");
        assert_eq!(plan.buildings[&old].until, Some(1799));
        assert_eq!(plan.buildings[&always].until, Some(1799));
        assert!(!plan.buildings.contains_key(&planned));
        assert_eq!(plan.buildings[&gone].until, Some(1720), "already gone by then");
        assert_eq!(plan.buildings[&far].until, None, "outside");
        assert_eq!((count(&plan, 1750), count(&plan, 1800), count(&plan, 1900)), (3, 1, 1));
        // one item in its first year goes; with no year, everything inside goes
        assert!(plan.retire(UrbanRef::Building(far), Some(1700)));
        assert!(!plan.buildings.contains_key(&far));
        assert!(!plan.retire(UrbanRef::Building(gone), Some(1800)), "nothing to do");
        plan.clear_inside(&square(0.0, 0.0, 500.0), R, false, None);
        assert!(plan.buildings.is_empty());
    }

    #[test]
    fn a_street_board_takes_the_land_and_town_around_a_city() {
        use crate::overlay::{apply, DrawIntent};
        let mut d = Document::new("世界", R);
        d = apply(&d, &[LonLat::new(-1.0, -1.0), LonLat::new(1.0, -1.0), LonLat::new(1.0, 1.0), LonLat::new(-1.0, 1.0)], DrawIntent::AddLand).unwrap().0;
        // a lake by the town, and the town itself
        d = apply(&d, &square(0.02, 0.0, 400.0), DrawIntent::CarveWater).unwrap().0;
        let f = fill(&square(0.0, 0.0, 600.0), R, &FillSpec { detail: Detail::Blocks, ..FillSpec::default() }, None).unwrap();
        d.apply_fill(f);
        d.urban_mut().add_building(Building::new(square(0.5, 0.5, 10.0), 2, Use::Housing));
        let b = street_board(&d, LonLat::new(0.0, 0.0), "甲城", 3.0).unwrap();
        assert!(b.home_view.unwrap().valid());
        // land around, the lake inside it, the town's blocks, not the far building
        let land = |p: LonLat| b.topo.faces[&b.topo.face_at(p)].kind == crate::topo::FaceKind::Land;
        assert!(land(LonLat::new(0.0, 0.0)) && land(LonLat::new(-0.02, 0.02)));
        assert!(!land(LonLat::new(0.02, 0.0)), "the lake");
        assert!(!land(LonLat::new(0.1, 0.0)), "outside the window is sea");
        assert!(!b.urban().plots.is_empty() && b.urban().buildings.is_empty());
        assert!(b.entities.values().any(|e| e.name == "甲城"));
        b.topo.validate().unwrap();
    }
}

