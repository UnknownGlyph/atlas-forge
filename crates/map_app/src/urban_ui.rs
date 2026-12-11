//! The city tool: streets with widths in metres, buildings, plots, and a
//! town filled into a drawn outline (shown as a preview first). Drawing
//! snaps to the plan's corners and streets, keeps right angles to the last
//! side and rounds lengths to whole metres; footprints can be squared or
//! drawn as rectangles from three clicks.
//!
//! The plan is drawn over the map and under the other drawn features, in
//! detail by zoom: plots once they are a pixel or so across (they show the
//! town's extent from afar), buildings from two pixels, streets at their
//! width in metres (a hairline below a pixel, the larger ones only), nothing
//! farther out than [`FAR_M_PER_PX`]. Triangles are made once per change
//! of an item and kept in a grid of small cells, so a frame only looks at
//! the cells in view.

use crate::app::{App, WorkContext};
use crate::view::{Tool, ViewGeom};
use eframe::egui::{self, Color32, Pos2, RichText, Shape, Stroke};
use imbl::ordmap::DiffItem;
use map_core::geom::{self, LonLat};
use map_core::urban::{self, Building, Detail, FillSpec, Plane, Plot, PlotKind, Street, StreetClass, UrbanPlan, UrbanRef, Use};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// Farther out than this many metres to a pixel the plan is not drawn
/// (blocks and other plots show the town's extent until then).
pub const FAR_M_PER_PX: f64 = 250.0;
/// Streets narrower than a pixel are hairlines until this scale.
const HAIRLINE_M_PER_PX: f64 = 60.0;
/// Grid cell of the drawing cache, degrees.
const CELL: f64 = 0.005;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum UrbanMode {
    #[default]
    Street,
    Building,
    Plot,
    Fill,
    Select,
}

impl UrbanMode {
    pub const ALL: [UrbanMode; 5] = [UrbanMode::Street, UrbanMode::Building, UrbanMode::Plot, UrbanMode::Fill, UrbanMode::Select];
    pub fn name(self) -> &'static str {
        match self {
            UrbanMode::Street => "街道",
            UrbanMode::Building => "建筑",
            UrbanMode::Plot => "地块",
            UrbanMode::Fill => "圈选生成",
            UrbanMode::Select => "选择",
        }
    }
    /// Draws a closed outline (else an open line, or nothing).
    pub fn closed(self) -> bool {
        matches!(self, UrbanMode::Building | UrbanMode::Plot | UrbanMode::Fill)
    }
}

/// A town laid out but not yet put into the plan.
pub struct Preview {
    pub ring: Vec<LonLat>,
    pub fill: urban::Fill,
    plan: Arc<UrbanPlan>,
    cache: RefCell<Cache>,
    /// What it was laid out for: another map, board, year or layer makes it
    /// stale.
    context: WorkContext,
    /// Whether it takes away what is inside first (as when laid out).
    replace: bool,
}

/// A town being laid out in the background: its outline, what it is laid
/// out for, and where it comes back.
struct TownJob {
    ring: Vec<LonLat>,
    context: WorkContext,
    replace: bool,
    made: std::sync::mpsc::Receiver<Result<(urban::Fill, UrbanPlan, u128), String>>,
}

pub struct UrbanUi {
    pub mode: UrbanMode,
    pub class: StreetClass,
    /// Width of new streets, metres.
    pub width: f64,
    pub levels: u8,
    pub usage: Use,
    pub plot: PlotKind,
    /// Turn drawn footprints square.
    pub square: bool,
    /// A footprint from three clicks: one side, then its depth.
    pub rect: bool,
    pub spec: FillSpec,
    /// A fill first takes away the plots and buildings inside its outline.
    pub replace: bool,
    pub selected: Option<UrbanRef>,
    pub preview: Option<Preview>,
    /// A town being laid out (a newer outline replaces it).
    job: Option<TownJob>,
    cache: RefCell<Cache>,
}

impl UrbanUi {
    /// Whether a town is being laid out.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
}

impl Default for UrbanUi {
    fn default() -> Self {
        Self {
            mode: UrbanMode::Street,
            class: StreetClass::Street,
            width: StreetClass::Street.width(),
            levels: 3,
            usage: Use::Housing,
            plot: PlotKind::Park,
            square: true,
            rect: false,
            spec: FillSpec::default(),
            replace: true,
            selected: None,
            preview: None,
            job: None,
            cache: RefCell::default(),
        }
    }
}

/// One item ready to draw.
struct Item {
    years: (Option<i32>, Option<i32>),
    /// Its extent, longitudes continuous from its first point.
    bbox: [f64; 4],
    /// A plot's or building's size, a street's width, metres.
    size: f64,
    fill: Color32,
    edge: Color32,
    /// A plot's or building's points (outline, then holes) or a street's centre line.
    pts: Vec<LonLat>,
    /// Where each ring of `pts` starts (plots and buildings).
    rings: Vec<usize>,
    tris: Vec<u32>,
    street: Option<StreetClass>,
}

#[derive(Default)]
pub(crate) struct Cache {
    streets: imbl::OrdMap<urban::UrbanId, Street>,
    plots: imbl::OrdMap<urban::UrbanId, Plot>,
    buildings: imbl::OrdMap<urban::UrbanId, Building>,
    radius: f64,
    items: HashMap<UrbanRef, Item>,
    order: Vec<UrbanRef>,
    cells: HashMap<(i32, i32), Vec<u32>>,
    /// Items spanning many cells, always looked at.
    wide: Vec<u32>,
    stamp: Vec<u32>,
    frame: u32,
}

fn c32(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

fn darker(c: [u8; 4], k: f32) -> Color32 {
    Color32::from_rgb((f32::from(c[0]) * k) as u8, (f32::from(c[1]) * k) as u8, (f32::from(c[2]) * k) as u8)
}

fn bbox_of(pts: &[LonLat]) -> [f64; 4] {
    let a = pts[0];
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for p in pts {
        let x = a.lon + geom::lon_delta(a.lon, p.lon);
        b = [b[0].min(x), b[1].min(p.lat), b[2].max(x), b[3].max(p.lat)];
    }
    b
}

/// Triangles of a ring with holes, made in a local plane.
fn triangles(rings: &[&[LonLat]], radius: f64) -> (Vec<LonLat>, Vec<usize>, Vec<u32>) {
    let all: Vec<LonLat> = rings.iter().flat_map(|r| r.iter().copied()).collect();
    let pl = Plane::around(rings[0], radius);
    let mut flat = Vec::with_capacity(all.len() * 2);
    let mut starts = Vec::new();
    for (k, r) in rings.iter().enumerate() {
        if k > 0 {
            starts.push(flat.len() / 2);
        }
        for p in r.iter() {
            let m = pl.to_m(*p);
            flat.extend([m[0], m[1]]);
        }
    }
    let tris = earcutr::earcut(&flat, &starts, 2).unwrap_or_default().into_iter().map(|i| i as u32).collect();
    let mut ring_starts = vec![0];
    ring_starts.extend(starts);
    (all, ring_starts, tris)
}

fn plot_item(p: &Plot, radius: f64) -> Item {
    let mut rings: Vec<&[LonLat]> = vec![&p.ring];
    rings.extend(p.holes.iter().map(|h| h.as_slice()));
    let (pts, starts, tris) = triangles(&rings, radius);
    let bbox = bbox_of(&p.ring);
    let size = Plane::around(&p.ring, radius).metres_per_degree()[1] * (bbox[3] - bbox[1]).max((bbox[2] - bbox[0]) * p.ring[0].lat.to_radians().cos());
    Item { years: (p.from, p.until), bbox, size, fill: c32(p.kind.color()), edge: darker(p.kind.color(), 0.85), pts, rings: starts, tris, street: None }
}

fn building_item(b: &Building, radius: f64) -> Item {
    let (pts, starts, tris) = triangles(&[&b.ring], radius);
    let bbox = bbox_of(&b.ring);
    let size = Plane::around(&b.ring, radius).metres_per_degree()[1] * (bbox[3] - bbox[1]).max((bbox[2] - bbox[0]) * b.ring[0].lat.to_radians().cos());
    // taller buildings a little darker
    let k = 1.0 - (f32::from(b.levels.min(20)) * 0.012);
    let c = b.usage.color();
    Item { years: (b.from, b.until), bbox, size, fill: darker(c, k), edge: darker(c, 0.7 * k), pts, rings: starts, tris, street: None }
}

fn street_item(s: &Street) -> Item {
    let (fill, casing) = s.class.colors();
    Item { years: (s.from, s.until), bbox: bbox_of(&s.pts), size: s.width, fill: c32(fill), edge: c32(casing), pts: s.pts.clone(), rings: vec![], tris: vec![], street: Some(s.class) }
}

impl Cache {
    /// Brings the items up to date with the plan (only what changed).
    fn update(&mut self, plan: &UrbanPlan, radius: f64) {
        let same = self.streets.ptr_eq(&plan.streets) && self.plots.ptr_eq(&plan.plots) && self.buildings.ptr_eq(&plan.buildings) && self.radius == radius;
        if same && !self.order.is_empty() {
            return;
        }
        if self.radius != radius {
            self.items.clear();
            self.streets = Default::default();
            self.plots = Default::default();
            self.buildings = Default::default();
        }
        for d in self.streets.diff(&plan.streets) {
            match d {
                DiffItem::Add(id, s) | DiffItem::Update { new: (id, s), .. } => {
                    self.items.insert(UrbanRef::Street(*id), street_item(s));
                }
                DiffItem::Remove(id, _) => {
                    self.items.remove(&UrbanRef::Street(*id));
                }
            }
        }
        for d in self.plots.diff(&plan.plots) {
            match d {
                DiffItem::Add(id, p) | DiffItem::Update { new: (id, p), .. } => {
                    self.items.insert(UrbanRef::Plot(*id), plot_item(p, radius));
                }
                DiffItem::Remove(id, _) => {
                    self.items.remove(&UrbanRef::Plot(*id));
                }
            }
        }
        for d in self.buildings.diff(&plan.buildings) {
            match d {
                DiffItem::Add(id, b) | DiffItem::Update { new: (id, b), .. } => {
                    self.items.insert(UrbanRef::Building(*id), building_item(b, radius));
                }
                DiffItem::Remove(id, _) => {
                    self.items.remove(&UrbanRef::Building(*id));
                }
            }
        }
        self.streets = plan.streets.clone();
        self.plots = plan.plots.clone();
        self.buildings = plan.buildings.clone();
        self.radius = radius;
        // drawing order: plots, streets, buildings
        self.order = self.items.keys().copied().collect();
        self.order.sort_by_key(|r| (match r { UrbanRef::Plot(_) => 0, UrbanRef::Street(_) => 1, UrbanRef::Building(_) => 2 }, r.id()));
        self.cells.clear();
        self.wide.clear();
        for (k, r) in self.order.iter().enumerate() {
            let b = self.items[r].bbox;
            let (x0, y0, x1, y1) = ((b[0] / CELL).floor() as i32, (b[1] / CELL).floor() as i32, (b[2] / CELL).floor() as i32, (b[3] / CELL).floor() as i32);
            if (x1 - x0 + 1) * (y1 - y0 + 1) > 64 {
                self.wide.push(k as u32);
                continue;
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    self.cells.entry((x, y)).or_default().push(k as u32);
                }
            }
        }
        self.stamp = vec![0; self.order.len()];
    }

    /// The items whose cells meet `view` (lon/lat box, longitudes may run
    /// past ±180), in drawing order; every item without a view.
    fn visible(&mut self, view: Option<[f64; 4]>) -> Vec<u32> {
        self.frame = self.frame.wrapping_add(1).max(1);
        let Some(v) = view else { return (0..self.order.len() as u32).collect() };
        let (x0, y0, x1, y1) = ((v[0] / CELL).floor() as i64, (v[1] / CELL).floor() as i64, (v[2] / CELL).floor() as i64, (v[3] / CELL).floor() as i64);
        if (x1 - x0 + 1) * (y1 - y0 + 1) > 20_000 {
            return (0..self.order.len() as u32).collect();
        }
        let mut out: Vec<u32> = self.wide.clone();
        for x in x0..=x1 {
            // cells are keyed by wrapped longitude
            let xw = (geom::wrap_lon((x as f64 + 0.5) * CELL) / CELL).floor() as i32;
            for y in y0..=y1 {
                if let Some(list) = self.cells.get(&(xw, y as i32)) {
                    for k in list {
                        if self.stamp[*k as usize] != self.frame {
                            self.stamp[*k as usize] = self.frame;
                            out.push(*k);
                        }
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }
}

/// The view's extent in lon/lat, when every sampled point of it is on the map.
fn view_box(vg: &ViewGeom) -> Option<[f64; 4]> {
    let r = vg.rect;
    let c = vg.to_lonlat(r.center())?;
    let mut b = [c.lon, c.lat, c.lon, c.lat];
    for i in 0..=4 {
        for j in 0..=4 {
            let p = r.min + egui::vec2(r.width() * i as f32 / 4.0, r.height() * j as f32 / 4.0);
            let q = vg.to_lonlat(p)?;
            let x = c.lon + geom::lon_delta(c.lon, q.lon);
            b = [b[0].min(x), b[1].min(q.lat), b[2].max(x), b[3].max(q.lat)];
        }
    }
    let pad = (b[3] - b[1]).max(b[2] - b[0]) * 0.05;
    Some([b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad])
}

/// Draws a plan's items: plots, street casings, street fills, buildings.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint(cache: &mut Cache, plan: &UrbanPlan, radius: f64, painter: &egui::Painter, vg: &ViewGeom, mpp: f64, year: Option<i32>, alpha: f32, selected: Option<UrbanRef>) {
    cache.update(plan, radius);
    if cache.order.is_empty() {
        return;
    }
    let shown = cache.visible(view_box(vg));
    let screen = |ll: &LonLat| vg.to_screen(*ll);
    let wraps = |a: Pos2, b: Pos2| (a.x - b.x).abs() > vg.rect.width() * 0.5;
    let fade = |c: Color32| if alpha < 1.0 { c.gamma_multiply(alpha) } else { c };
    let mut plots = egui::Mesh::default();
    let mut houses = egui::Mesh::default();
    let mut outlines: Vec<Shape> = Vec::new();
    let mut casings: Vec<Shape> = Vec::new();
    let mut fills: Vec<Shape> = Vec::new();
    let mut hairlines: Vec<Shape> = Vec::new();
    let mut picked: Option<Vec<Pos2>> = None;
    for k in shown {
        let r = cache.order[k as usize];
        let it = &cache.items[&r];
        if !map_core::symbol::in_years(it.years.0, it.years.1, year) {
            continue;
        }
        let px = it.size / mpp;
        match it.street {
            Some(class) => {
                let pts: Vec<Option<Pos2>> = it.pts.iter().map(screen).collect();
                // pieces of the line that are on screen and do not wrap
                let mut pieces: Vec<Vec<Pos2>> = vec![vec![]];
                for (i, p) in pts.iter().enumerate() {
                    match p {
                        Some(p) if i > 0 && pts[i - 1].is_some_and(|q| !wraps(q, *p)) => pieces.last_mut().unwrap().push(*p),
                        Some(p) => pieces.push(vec![*p]),
                        None => pieces.push(vec![]),
                    }
                }
                for piece in pieces.into_iter().filter(|p| p.len() >= 2) {
                    if Some(r) == selected {
                        picked = Some(piece.clone());
                    }
                    if px < 0.8 {
                        // too narrow to show its width: the larger ones as hairlines
                        if class <= StreetClass::Street && mpp < HAIRLINE_M_PER_PX {
                            // fading out towards the far end
                            let k = (1.0 - mpp / HAIRLINE_M_PER_PX).clamp(0.2, 0.9) as f32;
                            hairlines.push(Shape::line(piece, Stroke::new(1.0, fade(it.edge.gamma_multiply(k)))));
                        }
                        continue;
                    }
                    let w = px as f32;
                    if w > 2.5 {
                        casings.push(Shape::line(piece.clone(), Stroke::new(w + 1.6, fade(it.edge))));
                    }
                    fills.push(Shape::line(piece, Stroke::new(w, fade(it.fill))));
                }
            }
            None => {
                let building = matches!(r, UrbanRef::Building(_));
                if px < if building { 2.0 } else { 1.2 } && Some(r) != selected {
                    continue;
                }
                let pts: Vec<Option<Pos2>> = it.pts.iter().map(screen).collect();
                if pts.iter().any(|p| p.is_none()) {
                    continue;
                }
                let pts: Vec<Pos2> = pts.into_iter().map(|p| p.unwrap()).collect();
                let outer = &pts[..it.rings.get(1).copied().unwrap_or(pts.len())];
                if outer.windows(2).any(|w| wraps(w[0], w[1])) {
                    continue;
                }
                let mesh = if building { &mut houses } else { &mut plots };
                let base = mesh.vertices.len() as u32;
                let fill = fade(it.fill);
                for p in &pts {
                    mesh.colored_vertex(*p, fill);
                }
                mesh.indices.extend(it.tris.iter().map(|i| base + i));
                if Some(r) == selected {
                    let mut ring = outer.to_vec();
                    ring.push(outer[0]);
                    picked = Some(ring);
                } else if building && px > 10.0 {
                    let mut ring = outer.to_vec();
                    ring.push(outer[0]);
                    outlines.push(Shape::line(ring, Stroke::new(1.0, fade(it.edge))));
                }
            }
        }
    }
    painter.add(Shape::mesh(plots));
    painter.extend(hairlines);
    painter.extend(casings);
    painter.extend(fills);
    painter.add(Shape::mesh(houses));
    painter.extend(outlines);
    if let Some(ring) = picked {
        painter.add(Shape::line(ring, Stroke::new(2.5, Color32::from_rgb(230, 80, 20))));
    }
}

impl App {
    /// The plan and a fill's preview, under the other drawn features.
    pub fn draw_urban(&self, painter: &egui::Painter, vg: &ViewGeom) {
        let plan = self.doc.urban();
        if plan.is_empty() && self.urban.preview.is_none() {
            return;
        }
        let r = self.doc.radius();
        let mpp = vg.metres_per_px(r);
        if mpp > FAR_M_PER_PX && self.urban.preview.is_none() {
            return;
        }
        let selected = (self.tool == Tool::Urban).then_some(self.urban.selected).flatten();
        if mpp <= FAR_M_PER_PX {
            paint(&mut self.urban.cache.borrow_mut(), plan, r, painter, vg, mpp, self.doc.year, 1.0, selected);
        }
        if let Some(p) = self.urban.preview.as_ref().filter(|p| p.context == self.work_context()) {
            // the preview shows at every zoom it was made at
            paint(&mut p.cache.borrow_mut(), &p.plan, r, painter, vg, mpp.min(FAR_M_PER_PX), None, 0.75, None);
            let ring: Vec<Pos2> = p.ring.iter().chain(p.ring.first()).filter_map(|q| vg.to_screen(*q)).collect();
            painter.add(Shape::dashed_line(&ring, Stroke::new(1.5, Color32::from_rgb(230, 80, 20)), 6.0, 4.0));
        }
    }

    /// A street being drawn, at its width.
    pub fn draw_urban_draft(&self, painter: &egui::Painter, vg: &ViewGeom, hover: Option<LonLat>) {
        if self.tool != Tool::Urban || self.urban.mode != UrbanMode::Street || self.draft.is_empty() {
            return;
        }
        let mpp = vg.metres_per_px(self.doc.radius());
        let w = (self.urban.width / mpp) as f32;
        let mut pts: Vec<Pos2> = self.draft.iter().filter_map(|p| vg.to_screen(*p)).collect();
        if let Some(h) = hover.and_then(|h| vg.to_screen(self.urban_point(vg, h, false, false))) {
            pts.push(h);
        }
        if w >= 1.0 && pts.len() >= 2 {
            let (fill, casing) = self.urban.class.colors();
            painter.add(Shape::line(pts.clone(), Stroke::new(w + 1.6, c32(casing).gamma_multiply(0.6))));
            painter.add(Shape::line(pts, Stroke::new(w, c32(fill).gamma_multiply(0.6))));
        }
    }

    /// The length and direction of the side being drawn, by the cursor.
    pub fn draw_urban_measure(&self, painter: &egui::Painter, vg: &ViewGeom, hover: Option<LonLat>) {
        if self.tool != Tool::Urban || self.urban.mode == UrbanMode::Select {
            return;
        }
        let (Some(last), Some(h)) = (self.draft.last().copied(), hover) else { return };
        let q = self.urban_point(vg, h, painter.ctx().input(|i| i.modifiers.command), painter.ctx().input(|i| i.modifiers.shift));
        let pl = Plane::new(last, self.doc.radius());
        let m = pl.to_m(q);
        let len = m[0].hypot(m[1]);
        let bearing = m[0].atan2(m[1]).to_degrees().rem_euclid(360.0);
        let Some(at) = vg.to_screen(q) else { return };
        let text = if len < 10.0 { format!("{len:.1} m · {bearing:.0}°") } else { format!("{len:.0} m · {bearing:.0}°") };
        painter.text(at + egui::vec2(14.0, -14.0), egui::Align2::LEFT_BOTTOM, text, egui::FontId::proportional(12.0), Color32::from_rgb(120, 40, 10));
    }

    /// Where a point of the city tool goes: onto a corner or street of the
    /// plan nearby; otherwise at a right angle to the last side when close
    /// to one, the side's length rounded to whole metres (tenths very close
    /// in). Ctrl leaves the point as it is; Shift keeps the 15° steps.
    pub fn urban_point(&self, vg: &ViewGeom, p: LonLat, ctrl: bool, shift: bool) -> LonLat {
        if ctrl {
            return p;
        }
        let r = self.doc.radius();
        let mpp = vg.metres_per_px(r);
        if let Some(q) = self.urban_snap(p, mpp * 8.0) {
            return q;
        }
        let Some(&last) = self.draft.last() else { return p };
        let pl = Plane::new(last, r);
        let m = pl.to_m(p);
        let len = m[0].hypot(m[1]);
        if len < 1e-6 {
            return p;
        }
        let mut ang = m[1].atan2(m[0]);
        if shift {
            let step = std::f64::consts::PI / 12.0;
            ang = (ang / step).round() * step;
        } else {
            // the direction to keep square to: the last side, else the streets nearby
            let base = if self.draft.len() >= 2 {
                let a = pl.to_m(self.draft[self.draft.len() - 2]);
                Some((-a[1]).atan2(-a[0]))
            } else {
                self.urban_grid_angle(last)
            };
            if let Some(b) = base {
                let q = std::f64::consts::FRAC_PI_2;
                let k = ((ang - b) / q).round();
                if (ang - b - k * q).abs() < 7f64.to_radians() {
                    ang = b + k * q;
                }
            }
        }
        let step = if mpp < 0.1 { 0.1 } else { 1.0 };
        let len = ((len / step).round() * step).max(step);
        pl.to_ll([len * ang.cos(), len * ang.sin()])
    }

    /// A corner of a footprint or plot, or a point on a street's centre
    /// line, within `tol` metres.
    fn urban_snap(&self, p: LonLat, tol: f64) -> Option<LonLat> {
        let plan = self.doc.urban();
        if plan.is_empty() {
            return None;
        }
        let pl = Plane::new(p, self.doc.radius());
        let near = |q: &LonLat| {
            let m = pl.to_m(*q);
            m[0].hypot(m[1])
        };
        let year = self.doc.year;
        let corners = plan.buildings.values().filter(|b| map_core::symbol::in_years(b.from, b.until, year)).flat_map(|b| b.ring.iter())
            .chain(plan.plots.values().filter(|x| map_core::symbol::in_years(x.from, x.until, year)).flat_map(|x| x.ring.iter()))
            .chain(plan.streets.values().filter(|s| map_core::symbol::in_years(s.from, s.until, year)).flat_map(|s| s.pts.iter()));
        if let Some(c) = corners.filter(|q| near(q) <= tol).min_by(|a, b| near(a).total_cmp(&near(b))) {
            return Some(*c);
        }
        // the nearest point on a centre line
        let mut best: Option<(f64, [f64; 2])> = None;
        for s in plan.streets.values().filter(|s| map_core::symbol::in_years(s.from, s.until, year)) {
            for w in s.pts.windows(2) {
                let (a, b) = (pl.to_m(w[0]), pl.to_m(w[1]));
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let l2 = dx * dx + dy * dy;
                let t = if l2 > 0.0 { ((-a[0] * dx - a[1] * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let q = [a[0] + dx * t, a[1] + dy * t];
                let d = q[0].hypot(q[1]);
                if d <= tol && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, q));
                }
            }
        }
        best.map(|(_, q)| pl.to_ll(q))
    }

    /// The main direction of the streets within 300 m (radians), if any.
    fn urban_grid_angle(&self, at: LonLat) -> Option<f64> {
        let pl = Plane::new(at, self.doc.radius());
        let (mut c, mut s) = (0.0, 0.0);
        for st in self.doc.urban().streets.values() {
            for w in st.pts.windows(2) {
                let (a, b) = (pl.to_m(w[0]), pl.to_m(w[1]));
                if a[0].hypot(a[1]) > 300.0 && b[0].hypot(b[1]) > 300.0 {
                    continue;
                }
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let (l, phi) = (dx.hypot(dy), dy.atan2(dx));
                c += l * (4.0 * phi).cos();
                s += l * (4.0 * phi).sin();
            }
        }
        (c.hypot(s) > 20.0).then(|| s.atan2(c) / 4.0)
    }

    /// Input for the city tool (drawing goes through the shared draft).
    pub fn urban_input(&mut self, resp: &egui::Response, vg: &ViewGeom, p: LonLat) {
        if self.urban.mode != UrbanMode::Select {
            return self.draft_input(resp, vg, p);
        }
        let mpp = vg.metres_per_px(self.doc.radius());
        if resp.clicked() {
            self.urban.selected = self.doc.urban().hit(p, self.doc.radius(), mpp * 6.0, self.doc.year);
        }
        let delete = resp.ctx.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace));
        if delete {
            self.delete_urban();
        }
    }

    pub fn delete_urban(&mut self) {
        let Some(r) = self.urban.selected else { return };
        if self.edit("删除城市要素", |d| {
            let year = d.year;
            if d.urban_mut().retire(r, year) { Ok(()) } else { Err("要素不存在".to_string()) }
        }).is_some() {
            self.urban.selected = None;
        }
    }

    /// A drawn street, footprint, plot or fill outline is finished.
    pub fn finish_urban(&mut self, pts: Vec<LonLat>) {
        let r = self.doc.radius();
        let year = self.doc.year;
        match self.urban.mode {
            UrbanMode::Street if pts.len() >= 2 => {
                let s = Street { width: self.urban.width, from: year, ..Street::new(pts, self.urban.class) };
                if let Some(id) = self.edit("绘制街道", |d| Ok(d.urban_mut().add_street(s))) {
                    self.urban.selected = Some(UrbanRef::Street(id));
                }
            }
            UrbanMode::Building if pts.len() >= 3 => {
                let ring = if self.urban.rect && pts.len() == 3 {
                    rectangle(&pts, r)
                } else if self.urban.square {
                    urban::square_up(&pts, r)
                } else {
                    pts
                };
                let b = Building { from: year, ..Building::new(ring, self.urban.levels, self.urban.usage) };
                if let Some(id) = self.edit("绘制建筑", |d| Ok(d.urban_mut().add_building(b))) {
                    self.urban.selected = Some(UrbanRef::Building(id));
                }
            }
            UrbanMode::Plot if pts.len() >= 3 => {
                let p = Plot { from: year, ..Plot::new(pts, self.urban.plot) };
                if let Some(id) = self.edit("绘制地块", |d| Ok(d.urban_mut().add_plot(p))) {
                    self.urban.selected = Some(UrbanRef::Plot(id));
                }
            }
            UrbanMode::Fill if pts.len() >= 3 => self.preview_town(pts),
            _ => {}
        }
    }

    /// Lays a town out in `ring` in the background, to show it when it
    /// comes back (not yet applied). A newer outline replaces one still
    /// being laid out.
    pub fn preview_town(&mut self, ring: Vec<LonLat>) {
        let mut spec = self.urban.spec;
        spec.seed = seed_of(&ring) ^ self.urban.spec.seed;
        spec.limit = self.fill_limit();
        let mut existing = self.doc.urban().clone();
        let (radius, replace, year) = (self.doc.radius(), self.urban.replace, self.doc.year);
        let outline = ring.clone();
        let (tx, made) = std::sync::mpsc::channel();
        crate::perf_ui::spawn("街区生成预览", move || {
            let t = std::time::Instant::now();
            if replace {
                existing.clear_inside(&outline, radius, true, year);
            }
            let out = urban::fill(&outline, radius, &spec, Some(&existing)).map(|fill| {
                let mut plan = UrbanPlan::default();
                for s in &fill.streets {
                    plan.add_street(s.clone());
                }
                for p in &fill.plots {
                    plan.add_plot(p.clone());
                }
                for b in &fill.buildings {
                    plan.add_building(b.clone());
                }
                (fill, plan, t.elapsed().as_millis())
            });
            let _ = tx.send(out);
        });
        self.urban.preview = None;
        self.urban.job = Some(TownJob { ring, context: self.work_context(), replace, made });
    }

    /// Takes in a town laid out in the background: shown when it is still
    /// for this map, board, year and layer, else laid out again. Called
    /// every frame.
    pub fn poll_town(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.urban.job else { return };
        let made = match job.made.try_recv() {
            Ok(made) => made,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(crate::i18n::tr("预览生成意外中止").to_string()),
        };
        let Some(job) = self.urban.job.take() else { return };
        if job.context != self.work_context() {
            self.preview_town(job.ring);
            return;
        }
        match made {
            Ok((fill, plan, ms)) => {
                let st = fill.stats;
                self.set_status(crate::trf!("预览：{} 条街道、{} 个街区、{} 栋建筑，约 {} 人、{} 个岗位（{} ms）。在选项栏中应用或放弃", st.streets, st.blocks, st.buildings, st.people.round(), st.jobs.round(), ms), false);
                self.urban.preview = Some(Preview { ring: job.ring, fill, plan: Arc::new(plan), cache: RefCell::default(), context: job.context, replace: job.replace });
            }
            Err(e) => self.set_status(crate::trf!("圈选生成：{e}"), true),
        }
    }

    pub fn apply_preview(&mut self) {
        // laid out for another map, year, layer or board: laid out again and
        // shown first
        if self.urban.preview.as_ref().is_some_and(|p| p.context != self.work_context()) {
            let ring = self.urban.preview.take().map(|p| p.ring).unwrap_or_default();
            self.preview_town(ring);
            self.set_status(crate::i18n::tr("地图、年份、分区层或画板已改变：已按现在的状态重新预览，确认后再应用"), true);
            return;
        }
        if self.urban.job.is_some() {
            self.set_status(crate::i18n::tr("预览仍在按新的设置生成，完成后再应用"), true);
            return;
        }
        let Some(p) = self.urban.preview.take() else { return };
        // as laid out: taking away what is inside first if the preview did
        let (ring, replace, r) = (p.ring.clone(), p.replace, self.doc.radius());
        let n = p.fill.len();
        let people = p.fill.stats.people;
        if self.edit("圈选生成街区", |d| {
            if replace {
                let year = d.year;
                d.urban_mut().clear_inside(&ring, r, true, year);
            }
            d.apply_fill(p.fill);
            Ok(())
        }).is_some() {
            self.set_status(crate::trf!("已生成 {n} 个城市要素，约 {} 人（Ctrl+Z 撤销）", people.round()), false);
        }
    }

    /// A street board for a city: the land, water and plan within 3 km
    /// copied onto a new geographic board linked under the city, opened
    /// at the city with the city tool in hand.
    pub fn new_street_board(&mut self, city: map_core::EntityId, at: LonLat, name: &str) {
        use map_core::world_book::{Link, Node, WorldBook};
        let board = match urban::street_board(&self.doc, at, name, 3.0) {
            Ok(b) => b,
            Err(e) => return self.set_status(crate::trf!("新建街区画板失败：{e}"), true),
        };
        let from = Node::Entity(WorldBook::current(&self.doc), city.0);
        let Some(id) = self.edit("新建街区画板", move |doc| {
            WorldBook::register_anchor(doc, from);
            let book = WorldBook::edit(doc);
            let id = book.add_map(board);
            book.add_link(Link::new(from, Node::Map(id), true))?;
            Ok(id)
        }) else { return };
        if let Err(e) = self.enter_book_map(id, None, true) {
            return self.set_status(e, true);
        }
        self.apply_home_view();
        self.tool = Tool::Urban;
        self.urban.mode = UrbanMode::Fill;
        self.set_status(crate::trf!("已进入 {name} 的街区画板：圈出范围生成街区，或画街道与建筑（返回上层回到大地图）"), false);
    }

    /// The most a fill may make here: less on a world's main map.
    pub(crate) fn fill_limit(&self) -> usize {
        let sub_board = self.doc.book.as_ref().is_some_and(|b| b.current != map_core::world_book::ROOT);
        if sub_board { urban::MAX_FILL_ITEMS } else { urban::MAIN_MAP_FILL_ITEMS }
    }

    /// The tool's options, in the options bar.
    pub fn urban_options(&mut self, ui: &mut egui::Ui) {
        for m in UrbanMode::ALL {
            if ui.selectable_label(self.urban.mode == m, crate::i18n::tr(m.name())).clicked() && self.urban.mode != m {
                self.urban.mode = m;
                self.clear_draft();
            }
        }
        ui.separator();
        let u = &mut self.urban;
        match u.mode {
            UrbanMode::Street => {
                egui::ComboBox::from_id_salt("street-class").selected_text(crate::i18n::tr(u.class.name())).width(70.0).show_ui(ui, |ui| {
                    for c in StreetClass::ALL {
                        if ui.selectable_value(&mut u.class, c, crate::i18n::tr(c.name())).clicked() {
                            u.width = c.width();
                        }
                    }
                });
                ui.add(egui::DragValue::new(&mut u.width).range(1.0..=200.0).speed(0.2).suffix(" m")).on_hover_text(crate::i18n::tr("街道宽度（两侧建筑线之间）"));
            }
            UrbanMode::Building => {
                ui.add(egui::DragValue::new(&mut u.levels).range(1..=200).prefix(crate::i18n::tr("层数 ")));
                egui::ComboBox::from_id_salt("building-use").selected_text(crate::i18n::tr(u.usage.name())).width(80.0).show_ui(ui, |ui| {
                    for x in Use::ALL {
                        ui.selectable_value(&mut u.usage, x, crate::i18n::tr(x.name()));
                    }
                });
                ui.checkbox(&mut u.square, crate::i18n::tr("直角")).on_hover_text(crate::i18n::tr("画好的轮廓按主方向整理成直角"));
                ui.checkbox(&mut u.rect, crate::i18n::tr("三点矩形")).on_hover_text(crate::i18n::tr("前两点定一边，第三点定进深"));
            }
            UrbanMode::Plot => {
                egui::ComboBox::from_id_salt("plot-kind").selected_text(crate::i18n::tr(u.plot.name())).width(70.0).show_ui(ui, |ui| {
                    for k in PlotKind::ALL {
                        ui.selectable_value(&mut u.plot, k, crate::i18n::tr(k.name()));
                    }
                });
            }
            UrbanMode::Fill => {
                ui.menu_button(crate::i18n::tr("生成设置…"), |ui| fill_settings(ui, &mut u.spec, &mut u.replace));
                if self.urban.preview.is_some() {
                    if ui.button(RichText::new(crate::i18n::tr("应用")).strong()).clicked() {
                        self.apply_preview();
                    }
                    if ui.button(crate::i18n::tr("放弃")).clicked() {
                        self.urban.preview = None;
                    }
                }
                if self.urban.job.is_some() {
                    ui.spinner();
                    ui.label(crate::i18n::tr("正在生成预览…"));
                    if ui.button(crate::i18n::tr("放弃")).clicked() {
                        self.urban.job = None;
                    }
                }
            }
            UrbanMode::Select => {
                if let Some(r) = self.urban.selected {
                    self.urban_selected_ui(ui, r);
                }
            }
        }
        ui.separator();
    }

    /// The selected item's settings.
    fn urban_selected_ui(&mut self, ui: &mut egui::Ui, r: UrbanRef) {
        let plan = self.doc.urban().clone();
        if !plan.contains(r) {
            self.urban.selected = None;
            return;
        }
        let radius = self.doc.radius();
        let mut changed: Option<UrbanPlan> = None;
        let mut edit = |f: &mut dyn FnMut(&mut UrbanPlan)| {
            let mut p = changed.take().unwrap_or_else(|| plan.clone());
            f(&mut p);
            changed = Some(p);
        };
        match r {
            UrbanRef::Street(id) => {
                let mut s = plan.streets[&id].clone();
                let before = s.clone();
                ui.add(egui::TextEdit::singleline(&mut s.name).hint_text(crate::i18n::tr("街名")).desired_width(90.0));
                egui::ComboBox::from_id_salt("sel-street-class").selected_text(crate::i18n::tr(s.class.name())).width(70.0).show_ui(ui, |ui| {
                    for c in StreetClass::ALL {
                        ui.selectable_value(&mut s.class, c, crate::i18n::tr(c.name()));
                    }
                });
                ui.add(egui::DragValue::new(&mut s.width).range(1.0..=200.0).speed(0.2).suffix(" m"));
                let pl = Plane::around(&s.pts, radius);
                let len: f64 = s.pts.windows(2).map(|w| {
                    let (a, b) = (pl.to_m(w[0]), pl.to_m(w[1]));
                    (a[0] - b[0]).hypot(a[1] - b[1])
                }).sum();
                ui.weak(format!("{len:.0} m"));
                if s != before {
                    edit(&mut |p| { p.streets.insert(id, s.clone()); });
                }
            }
            UrbanRef::Building(id) => {
                let mut b = plan.buildings[&id].clone();
                let before = b.clone();
                ui.add(egui::TextEdit::singleline(&mut b.name).hint_text(crate::i18n::tr("名称")).desired_width(90.0));
                ui.add(egui::DragValue::new(&mut b.levels).range(1..=200).prefix(crate::i18n::tr("层数 ")));
                egui::ComboBox::from_id_salt("sel-building-use").selected_text(crate::i18n::tr(b.usage.name())).width(80.0).show_ui(ui, |ui| {
                    for x in Use::ALL {
                        ui.selectable_value(&mut b.usage, x, crate::i18n::tr(x.name()));
                    }
                });
                let pl = Plane::around(&b.ring, radius);
                let m: Vec<[f64; 2]> = b.ring.iter().map(|p| pl.to_m(*p)).collect();
                let area = geom::signed_area(&m).abs();
                ui.weak(crate::trf!("占地 {} m²，建筑面积 {} m²", area.round(), (area * f64::from(b.levels)).round()));
                if b != before {
                    edit(&mut |p| { p.buildings.insert(id, b.clone()); });
                }
            }
            UrbanRef::Plot(id) => {
                let mut q = plan.plots[&id].clone();
                let before = q.clone();
                ui.add(egui::TextEdit::singleline(&mut q.name).hint_text(crate::i18n::tr("名称")).desired_width(90.0));
                egui::ComboBox::from_id_salt("sel-plot-kind").selected_text(crate::i18n::tr(q.kind.name())).width(70.0).show_ui(ui, |ui| {
                    for k in PlotKind::ALL {
                        ui.selectable_value(&mut q.kind, k, crate::i18n::tr(k.name()));
                    }
                });
                if q != before {
                    edit(&mut |p| { p.plots.insert(id, q.clone()); });
                }
            }
        }
        if let Some(p) = changed {
            self.edit("修改城市要素", |d| {
                d.urban = Some(Arc::new(p));
                Ok(())
            });
        }
        if ui.button(crate::i18n::tr("删除")).on_hover_text("Delete").clicked() {
            self.delete_urban();
        }
    }
}

/// A seed from an outline's points (the same outline lays out the same town).
fn seed_of(pts: &[LonLat]) -> u64 {
    pts.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, p| {
        let h = (h ^ p.lon.to_bits()).wrapping_mul(0x100_0000_01b3);
        (h ^ p.lat.to_bits()).wrapping_mul(0x100_0000_01b3)
    })
}

/// A rectangle from three clicks: the first two give one side, the third
/// how deep it goes.
fn rectangle(pts: &[LonLat], radius: f64) -> Vec<LonLat> {
    let pl = Plane::new(pts[0], radius);
    let (a, b, c) = (pl.to_m(pts[0]), pl.to_m(pts[1]), pl.to_m(pts[2]));
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = dx.hypot(dy).max(1e-9);
    let n = [-dy / l, dx / l];
    let depth = (c[0] - b[0]) * n[0] + (c[1] - b[1]) * n[1];
    [a, b, [b[0] + n[0] * depth, b[1] + n[1] * depth], [a[0] + n[0] * depth, a[1] + n[1] * depth]].iter().map(|q| pl.to_ll(*q)).collect()
}

/// The fill's settings.
pub(crate) fn fill_settings(ui: &mut egui::Ui, spec: &mut FillSpec, replace: &mut bool) {
    use crate::i18n::tr;
    egui::Grid::new("fill-spec").num_columns(2).show(ui, |ui| {
        ui.label(tr("细节"));
        egui::ComboBox::from_id_salt("fill-detail").selected_text(tr(spec.detail.name())).show_ui(ui, |ui| {
            for d in Detail::ALL {
                ui.selectable_value(&mut spec.detail, d, tr(d.name()));
            }
        });
        ui.end_row();
        ui.label(tr("街区长、宽"));
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut spec.block[0]).range(30.0..=1000.0).suffix(" m"));
            ui.add(egui::DragValue::new(&mut spec.block[1]).range(30.0..=1000.0).suffix(" m"));
        });
        ui.end_row();
        ui.label(tr("大道间隔"));
        ui.add(egui::DragValue::new(&mut spec.avenue_every).range(0..=20)).on_hover_text(tr("每隔几条街一条大道，0 为没有"));
        ui.end_row();
        ui.label(tr("街道弯曲"));
        ui.add(egui::Slider::new(&mut spec.organic, 0.0..=1.0)).on_hover_text(tr("0 为规整的网格，越大越像自然形成的老城"));
        ui.end_row();
        ui.label(tr("地块面宽、进深"));
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut spec.lot[0]).range(4.0..=200.0).suffix(" m"));
            ui.add(egui::DragValue::new(&mut spec.lot[1]).range(4.0..=200.0).suffix(" m"));
        });
        ui.end_row();
        ui.label(tr("建筑退让"));
        ui.add(egui::DragValue::new(&mut spec.setback).range(0.0..=30.0).speed(0.1).suffix(" m"));
        ui.end_row();
        ui.label(tr("中心、边缘层数"));
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut spec.levels[0]).range(1..=200));
            ui.add(egui::DragValue::new(&mut spec.levels[1]).range(1..=200));
        });
        ui.end_row();
        ui.label(tr("公园比例"));
        ui.add(egui::Slider::new(&mut spec.parks, 0.0..=0.5));
        ui.end_row();
        ui.label(tr("方向"));
        ui.horizontal(|ui| {
            let mut auto = spec.angle.is_none();
            if ui.checkbox(&mut auto, tr("自动")).on_hover_text(tr("沿已有街道，或沿圈选范围的长边")).changed() {
                spec.angle = if auto { None } else { Some(0.0) };
            }
            if let Some(a) = &mut spec.angle {
                ui.add(egui::DragValue::new(a).range(-90.0..=90.0).suffix("°"));
            }
        });
        ui.end_row();
        ui.label(tr("随机种子"));
        ui.add(egui::DragValue::new(&mut spec.seed));
        ui.end_row();
    });
    ui.checkbox(replace, tr("替换范围内已有的地块与建筑")).on_hover_text(tr("已有的街道保留，新网格沿它们的方向"));
}
