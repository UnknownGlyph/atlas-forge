//! Scale-dependent visibility for the two editing views.
use crate::app::App;
use crate::label_fade::{share_inside, Name};
use crate::view::{Tool, ViewGeom, ViewKind};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use map_core::{Document, EntityId, EntityKind, FaceId, LonLat, BACKGROUND};
use std::collections::HashMap;
use std::sync::Arc;

/// How much of the administrative ranks shows at a view's scale.
#[derive(Clone, Copy)]
pub(crate) struct Detail {
    /// The zoom against the whole map fitting the view (infinite: all shows).
    scale: f64,
    /// Where each rank begins to show.
    from: [f64; 4],
}

impl Detail {
    /// Where the ranks begin to show in a map without units to go by.
    const FROM: [f64; 4] = [1.6, 3.2, 5.5, 9.2];
    /// The size a rank's typical unit has on screen where its borders begin
    /// to show (px).
    const UNIT_PX: [f64; 4] = [24.0, 34.0, 40.0, 44.0];
    /// A rank is fully there this much further in (most of a zoom level).
    const RAMP: f64 = 0.6;

    #[cfg(test)]
    fn at(scale: f64) -> Self {
        Self { scale, from: Self::FROM }
    }

    /// `units`: the typical size of each rank's units (degrees; 0: none).
    fn in_view(view: &ViewGeom, enabled: bool, units: [f64; 4]) -> Self {
        if !enabled {
            return Self { scale: f64::INFINITY, from: Self::FROM };
        }
        let size = view.rect.size();
        let scale = match view.kind {
            ViewKind::Flat => {
                let bounds = view.cam.proj.bounds();
                let fitted = (f64::from(size.x) / (bounds[2] - bounds[0]))
                    .min(f64::from(size.y) / (bounds[3] - bounds[1]))
                    * 0.95;
                view.cam.zoom / fitted
            }
            ViewKind::Globe => {
                (map_render::camera::GlobeCamera::default().dist - 1.0) / (view.globe.dist - 1.0)
            }
        };
        Self { scale, from: Self::thresholds(units, view.px_per_deg() / scale.max(1e-9)) }
    }

    /// Where each rank comes in on a map whose whole fits at `fitted` px a
    /// degree: where its units are large enough to tell apart, whatever part
    /// of the map they take up, each rank well after the one above it.
    fn thresholds(units: [f64; 4], fitted: f64) -> [f64; 4] {
        let mut from = Self::FROM;
        let mut above = 0.0;
        for rank in 0..4 {
            if units[rank] > 0.0 {
                let own = Self::UNIT_PX[rank] / (units[rank] * fitted).max(1e-9);
                from[rank] = own.clamp(Self::FROM[rank] * 0.5, Self::FROM[rank] * 8.0);
            }
            from[rank] = from[rank].max(above * 1.45);
            above = from[rank];
        }
        from
    }

    pub fn visible(self, rank: usize) -> bool {
        self.opacity(rank) >= 0.5
    }

    pub fn opacity(self, rank: usize) -> f32 {
        if rank == 0 {
            return 1.0;
        }
        ((self.scale / self.from[(rank - 1).min(3)] - 1.0) / Self::RAMP).clamp(0.0, 1.0) as f32
    }

    /// How far a rank is past where it came in: 0 there, 1 four times closer.
    pub fn depth(self, rank: usize) -> f32 {
        if !self.scale.is_finite() {
            return 0.5;
        }
        let from = if rank == 0 { 1.0 } else { self.from[(rank - 1).min(3)] };
        ((self.scale / from).max(1.0).ln() / 4.0f64.ln()).min(1.0) as f32
    }

    /// How large a name of a rank is, against its size: it comes in a little
    /// smaller and grows as the map is zoomed in past where it began to show.
    pub fn growth(self, rank: usize) -> f32 {
        if rank == 0 || !self.scale.is_finite() {
            return 1.0;
        }
        0.92 + 0.2 * self.depth(rank)
    }

    /// Whether names follow the scale at all.
    pub fn graded(self) -> bool {
        self.scale.is_finite()
    }

    pub fn owner(self, doc: &Document, leaf: EntityId) -> EntityId {
        let lineage: Vec<_> = doc.ancestors(leaf).collect();
        let rank = lineage.len().saturating_sub(1);
        if rank == 0 || self.visible(rank.min(3)) {
            return leaf;
        }
        let visible = (1..=rank)
            .rev()
            .find(|depth| self.visible((*depth).min(3)))
            .unwrap_or(0);
        lineage[rank - visible]
    }
}

struct Region {
    id: EntityId,
    at: LonLat,
    rank: usize,
    size: f64,
}

#[derive(Default)]
pub(crate) struct DetailCache {
    source: Option<Document>,
    regions: Vec<Region>,
    /// What each seat is the seat of: the highest rank, and its area.
    capitals: HashMap<EntityId, (usize, f64)>,
    /// The typical size of each rank's units (degrees; 0: none).
    units: [f64; 4],
    pub areas: Arc<HashMap<EntityId, f64>>,
}

impl DetailCache {
    pub fn update(&mut self, doc: &Document) {
        if self.source.as_ref().is_some_and(|old| {
            old.owner.ptr_eq(&doc.owner)
                && old.entities.ptr_eq(&doc.entities)
                && old.topo.faces.ptr_eq(&doc.topo.faces)
                && old.year == doc.year
                && old.active_layer == doc.active_layer
                && old.radius() == doc.radius()
                && (!doc.active_is_shares() || old.layers.ptr_eq(&doc.layers))
        }) {
            return;
        }
        self.capitals.clear();
        let mut areas = doc.areas_by_entity();
        if !doc.active_is_shares() {
            let direct: Vec<_> = areas.iter().map(|(&id, &area)| (id, area)).collect();
            for (id, area) in direct {
                for parent in doc.ancestors(id).skip(1) {
                    *areas.entry(parent).or_default() += area;
                }
            }
        }
        self.areas = Arc::new(areas);
        for (id, e) in doc.entities.iter().filter(|(_, e)| {
            e.kind == EntityKind::Country && e.layer == doc.active_layer && e.exists_in(doc.year)
        }) {
            if let Some(city) = e.capital {
                let rank = doc.ancestors(*id).count().saturating_sub(1).min(3);
                let seat = (rank, self.areas.get(id).copied().unwrap_or(0.0));
                self.capitals
                    .entry(city)
                    .and_modify(|r| {
                        if seat.0 < r.0 {
                            *r = seat;
                        }
                    })
                    .or_insert(seat);
            }
        }
        let mut largest = HashMap::<EntityId, (FaceId, f64)>::new();
        let mut ancestry = HashMap::<EntityId, Vec<EntityId>>::new();
        for (face, owner) in doc.owner.iter() {
            if *face == BACKGROUND {
                continue;
            }
            let units = ancestry.entry(*owner).or_insert_with(|| {
                doc.ancestors(*owner)
                    .filter(|id| doc.entities.get(id).is_some_and(|e| e.parent.is_some()))
                    .collect()
            });
            if units.is_empty() {
                continue;
            }
            let Some(f) = doc.topo.faces.get(face) else {
                continue;
            };
            let bbox = f.bbox;
            let extent = (bbox[2] - bbox[0])
                * (bbox[3] - bbox[1])
                * ((bbox[3] + bbox[1]) * 0.5).to_radians().cos().max(0.05);
            for unit in units {
                let entry = largest.entry(*unit).or_insert((*face, extent));
                if extent > entry.1 {
                    *entry = (*face, extent);
                }
            }
        }
        self.regions = largest
            .into_iter()
            .filter_map(|(id, (face, size))| {
                let (outer, holes) = doc.topo.face_planar(face);
                let ([lon, lat], _) = map_core::geom::interior_point(&outer, &holes)?;
                Some(Region {
                    id,
                    at: LonLat::new(map_core::geom::wrap_lon(lon), lat),
                    rank: doc.ancestors(id).count().saturating_sub(1).min(3),
                    size,
                })
            })
            .collect();
        self.regions.sort_by(|a, b| {
            a.rank
                .cmp(&b.rank)
                .then(b.size.total_cmp(&a.size))
                .then(a.id.cmp(&b.id))
        });
        for rank in 1..=4 {
            let mut sizes: Vec<f64> = self.regions.iter().filter(|r| r.rank == rank).map(|r| r.size.sqrt()).collect();
            sizes.sort_by(f64::total_cmp);
            self.units[rank - 1] = sizes.get(sizes.len() / 2).copied().unwrap_or(0.0);
        }
        self.source = Some(doc.clone());
    }

    pub fn city_rank(&self, city: EntityId) -> usize {
        self.capitals.get(&city).map_or(3, |seat| seat.0)
    }

    fn seat_area(&self, city: EntityId) -> f64 {
        self.capitals.get(&city).map_or(0.0, |seat| seat.1)
    }
}

/// A place's name without what kind of place it is, when that leaves a name.
fn stem(name: &str) -> &str {
    for kind in ["地区", "自治州", "自治县", "市", "府", "郡", "县", "州", "区", "道", "领", "町", "城", "盟"] {
        if let Some(s) = name.strip_suffix(kind).filter(|s| s.chars().count() >= 2) {
            return s;
        }
    }
    name
}

/// Whether something on the map at `strength` is there to be seen, as 1 or
/// 0: at rest it is there or it is not, with no ghosts in between (the way
/// there takes a moment, see `label_fade`); one already there stays longer.
fn settled(strength: f32, shown: bool) -> f32 {
    if strength >= if shown { 0.3 } else { 0.55 } { 1.0 } else { 0.0 }
}

/// The name of a drawn feature, to be put on the map once the countries'
/// names have their places.
pub(crate) struct FeatureName {
    pub name: Name,
    pub text: Arc<egui::Galley>,
    pub scale: f32,
    /// Where its top left may be, the best first.
    pub places: Vec<Pos2>,
    pub ink: Color32,
    pub halo: Color32,
    /// How strongly its layer is drawn.
    pub opacity: f32,
    pub wanted: bool,
    /// Drawn where it is whatever is there.
    pub held: bool,
}

/// A city as one view shows it.
pub(crate) struct CityMark {
    pub id: EntityId,
    pub rank: usize,
    pub at: Pos2,
    /// How strongly it is drawn.
    pub opacity: f32,
    /// It has its place (and is not on its way out).
    pub stays: bool,
}

impl CityMark {
    /// Its symbol's radius (px), as large as its rank.
    pub fn radius(&self) -> f32 {
        [5.0, 4.0, 3.2, 2.6][self.rank.min(3)]
    }

    pub fn rect(&self) -> Rect {
        Rect::from_center_size(self.at, Vec2::splat(self.radius() * 2.0 + 2.0))
    }
}

impl App {
    pub(crate) fn map_detail(&self, vg: &ViewGeom) -> Detail {
        Detail::in_view(vg, self.prefs.progressive_detail && self.doc.paper.is_none(), self.detail_cache.units)
    }

    pub(crate) fn city_shown(&self, id: EntityId, detail: Detail) -> bool {
        self.doc.style.show_cities
            && (self.tool == Tool::City
                || self.selected == Some(id)
                || detail.visible(self.detail_cache.city_rank(id)))
    }

    /// How strongly a city's dot and name show: a capital always, the
    /// rest from where their unit's rank comes in.
    pub(crate) fn city_opacity(&self, id: EntityId, detail: Detail) -> f32 {
        if !self.doc.style.show_cities {
            return 0.0;
        }
        if self.tool == Tool::City || self.selected == Some(id) {
            return 1.0;
        }
        detail.opacity(self.detail_cache.city_rank(id))
    }

    /// How strongly a plain route shows (arrows, broad arrows, what is being
    /// edited or selected, and rivers always; the rest from the second rank).
    pub(crate) fn line_opacity(&self, id: map_core::doc::LineId, line: &map_core::doc::LineFeature, detail: Detail) -> f32 {
        if line.route.is_none_or(|s| s.arrow || s.broad)
            || matches!(self.tool, Tool::River | Tool::Pen)
            || self.selected_river == Some(id)
            || self.picked.contains(&map_core::features::FeatureRef::Route(id))
        {
            1.0
        } else {
            detail.opacity(2)
        }
    }

    pub(crate) fn line_shown(
        &self,
        id: map_core::doc::LineId,
        line: &map_core::doc::LineFeature,
        detail: Detail,
    ) -> bool {
        line.route.is_none_or(|s| s.arrow || s.broad)
            || matches!(self.tool, Tool::River | Tool::Pen)
            || self.selected_river == Some(id)
            || self
                .picked
                .contains(&map_core::features::FeatureRef::Route(id))
            || detail.visible(2)
    }

    /// The cities of a view, the important first, each with its own place:
    /// one too near a more important one waits until there is room.
    pub(crate) fn city_marks(&self, vg: &ViewGeom, detail: Detail) -> Vec<CityMark> {
        if !self.doc.style.show_cities {
            return vec![];
        }
        let view = vg.kind.index();
        let fades = &mut *self.label_fades.borrow_mut();
        let near = vg.rect.expand(12.0);
        let mut cities: Vec<(CityMark, bool, f64, bool)> = self.doc.entities.iter().filter_map(|(id, e)| {
            let (EntityKind::City, Some(p)) = (e.kind, e.pos) else { return None };
            if !e.exists_in(self.doc.year) {
                return None;
            }
            let shown = fades.visible(view, Name::Dot(*id));
            let opacity = if detail.graded() { settled(self.city_opacity(*id, detail), fades.shown(view, Name::Dot(*id))) } else { 1.0 };
            if opacity <= 0.01 && !shown {
                return None;
            }
            let at = vg.to_screen(p).filter(|s| near.contains(*s))?;
            let held = self.selected == Some(*id) || self.tool == Tool::City;
            let mark = CityMark { id: *id, rank: self.detail_cache.city_rank(*id), at, opacity, stays: true };
            Some((mark, fades.shown(view, Name::Dot(*id)), self.detail_cache.seat_area(*id), held))
        }).collect();
        cities.sort_by(|(a, shown_a, area_a, held_a), (b, shown_b, area_b, held_b)| {
            held_b.cmp(held_a).then(a.rank.cmp(&b.rank)).then(shown_b.cmp(shown_a)).then(area_b.total_cmp(area_a)).then(a.id.cmp(&b.id))
        });
        let mut room = crate::label_boxes::LabelBoxes::default();
        let graded = detail.graded();
        cities.into_iter().filter_map(|(mut mark, shown, _, held)| {
            // (one already there needs a little less room than a new one)
            let own = mark.rect().expand(if shown { 2.0 } else { 4.0 });
            mark.stays = held || !graded || !room.intersects(own);
            if mark.stays {
                room.push(mark.rect());
            }
            mark.opacity = fades.offer(view, Name::Dot(mark.id), if mark.stays { mark.opacity } else { 0.0 }, false);
            (mark.opacity > 0.01).then_some(mark)
        }).collect()
    }

    /// The cities' symbols: a ringed star for a country's capital, a double
    /// ring for a province's seat, then a full and an open dot.
    pub(crate) fn draw_city_marks(&self, painter: &egui::Painter, marks: &[CityMark]) {
        for mark in marks.iter().rev() {
            let ink = Color32::from_gray(38).gamma_multiply(mark.opacity);
            let paper = Color32::WHITE.gamma_multiply(mark.opacity);
            let r = mark.radius() * (0.7 + 0.3 * mark.opacity);
            match mark.rank {
                0 => {
                    painter.circle(mark.at, r + 1.6, paper, Stroke::new(1.3, ink));
                    let red = Color32::from_rgb(196, 43, 38).gamma_multiply(mark.opacity);
                    let point = |i: usize| {
                        let (a, k) = (i as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2, if i % 2 == 0 { 1.0 } else { 0.42 });
                        mark.at + Vec2::angled(a) * r * k
                    };
                    let mut star = egui::Mesh::default();
                    star.colored_vertex(mark.at, red);
                    for i in 0..10 {
                        star.colored_vertex(point(i), red);
                    }
                    for i in 0..10u32 {
                        star.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
                    }
                    painter.add(egui::Shape::mesh(star));
                }
                1 => {
                    painter.circle(mark.at, r, paper, Stroke::new(1.3, ink));
                    painter.circle_filled(mark.at, r * 0.45, ink);
                }
                2 => {
                    painter.circle(mark.at, r * 0.85, ink, Stroke::new(1.0, paper));
                }
                _ => {
                    painter.circle(mark.at, r * 0.8, paper, Stroke::new(1.1, ink));
                }
            }
        }
    }

    /// The names of the cities of some ranks, on whichever side of the symbol
    /// there is room.
    pub(crate) fn draw_city_names(&self, painter: &egui::Painter, vg: &ViewGeom, marks: &[CityMark], ranks: std::ops::RangeInclusive<usize>, detail: Detail, taken: &mut crate::label_boxes::LabelBoxes) {
        let view = vg.kind.index();
        let fades = &mut *self.label_fades.borrow_mut();
        let label = self.doc.style.label;
        let halo = map_core::doc::halo_for(label);
        let ink = if halo == [255, 255, 255, 255] { Color32::from_gray(25) } else { Color32::from_rgb(label[0], label[1], label[2]) };
        // (names keep off every symbol, not their own)
        let mut symbols = crate::label_boxes::LabelBoxes::default();
        symbols.extend(marks.iter().filter(|m| m.stays).map(CityMark::rect));
        for mark in marks.iter().filter(|m| ranks.contains(&m.rank)) {
            let Some(entity) = self.doc.entities.get(&mark.id) else { continue };
            let tier = if mark.rank == 0 { map_core::label_type::Tier::Capital } else { map_core::label_type::Tier::City };
            let design = self.doc.style.label_type(tier);
            let size = design.size * detail.growth(mark.rank) * [1.0, 1.12, 1.0, 0.94][mark.rank.min(3)];
            let (text, k) = laid_text(painter, &entity.name, size, self.font_family(design.font, design.bold), 0.0);
            let extent = text.size() * k;
            let gap = mark.radius() + 3.0;
            let places = [
                Vec2::new(gap, -extent.y * 0.5),
                Vec2::new(-gap - extent.x, -extent.y * 0.5),
                Vec2::new(-extent.x * 0.5, -gap - extent.y),
                Vec2::new(-extent.x * 0.5, gap),
            ];
            let name = Name::City(mark.id);
            let mut order: Vec<usize> = (0..places.len()).collect();
            if let Some(way) = fades.way(view, name).map(usize::from).filter(|w| *w < places.len()) {
                order.retain(|w| *w != way);
                order.insert(0, way);
            }
            let clear = order.iter().copied().find(|w| {
                let area = Rect::from_min_size(mark.at + places[*w], extent).expand(1.0);
                !taken.intersects(area) && !symbols.intersects(area.shrink(1.5))
            });
            let way = clear.unwrap_or(order[0]);
            let area = Rect::from_min_size(mark.at + places[way], extent).expand(1.0);
            let wanted = mark.stays && clear.is_some();
            let alpha = fades.offer(view, name, if wanted { mark.opacity } else { 0.0 }, false);
            if wanted {
                fades.set_way(view, name, way as u8);
                taken.push(area);
            }
            if alpha > 0.01 {
                let shade = Color32::from_rgba_unmultiplied(halo[0], halo[1], halo[2], 190).gamma_multiply(alpha);
                paint_text(painter, area.min + Vec2::splat(1.0), &text, k, ink.gamma_multiply(alpha), shade);
            }
        }
        if fades.moving() {
            painter.ctx().request_repaint();
        }
    }

    /// The names of the drawn features, where there is room for them.
    pub(crate) fn draw_feature_names(&self, painter: &egui::Painter, vg: &ViewGeom, marks: &[CityMark], names: Vec<FeatureName>, taken: &mut crate::label_boxes::LabelBoxes) {
        let view = vg.kind.index();
        let fades = &mut *self.label_fades.borrow_mut();
        let mut symbols = crate::label_boxes::LabelBoxes::default();
        symbols.extend(marks.iter().filter(|m| m.stays && m.rank <= 1).map(CityMark::rect));
        for f in names {
            let extent = f.text.size() * f.scale;
            let mut order: Vec<usize> = (0..f.places.len()).collect();
            if let Some(way) = fades.way(view, f.name).map(usize::from).filter(|w| *w < f.places.len()) {
                order.retain(|w| *w != way);
                order.insert(0, way);
            }
            let area_at = |w: usize| Rect::from_min_size(f.places[w], extent).expand(1.0);
            // (tested a little inside its margin: a symbol's name is set just
            // beyond the box its own symbol claims, and boxes that only touch
            // count as meeting, which kept every such name off the map)
            let clear = order.iter().copied().find(|w| {
                let area = area_at(*w);
                !taken.intersects(area.shrink(1.5)) && !symbols.intersects(area.shrink(1.5))
            });
            let way = clear.unwrap_or(if f.held { 0 } else { order[0] });
            let wanted = f.wanted && (f.held || clear.is_some());
            let opacity = fades.offer(view, f.name, if wanted { 1.0 } else { 0.0 }, false) * f.opacity;
            if wanted {
                fades.set_way(view, f.name, way as u8);
                taken.push(area_at(way));
            }
            if opacity > 0.01 {
                paint_text(painter, f.places[way], &f.text, f.scale, f.ink.gamma_multiply(opacity), f.halo.gamma_multiply(opacity));
            }
        }
        if fades.moving() {
            painter.ctx().request_repaint();
        }
    }

    /// The names of the units under the countries. Each has its own span of
    /// scales: it comes in when its unit has room for it, grows with the
    /// unit, and goes when the unit is much larger than the view; then the
    /// names inside it are what tells where one is.
    pub(crate) fn draw_region_labels(
        &self,
        painter: &egui::Painter,
        vg: &ViewGeom,
        marks: &[CityMark],
        taken: &mut crate::label_boxes::LabelBoxes,
    ) {
        let detail = self.map_detail(vg);
        if !self.doc.style.show_labels || detail.opacity(1) == 0.0 {
            return;
        }
        let [r, g, b, a] = self.doc.style.label;
        let plain_ink = Color32::from_rgba_unmultiplied(r, g, b, a);
        // provinces are named in the colour of their borders
        let halo = map_core::doc::halo_for(self.doc.style.label)[0];
        let province_ink = if halo == 255 {
            let s = &self.doc.style;
            let mix = |i: usize| ((f32::from(s.label[i]) * 0.5 + f32::from(s.border[i]) * 0.35) as u8).min(150);
            Color32::from_rgba_unmultiplied(mix(0), mix(1), mix(2), a)
        } else {
            plain_ink
        };
        let view = vg.kind.index();
        let fades = &mut *self.label_fades.borrow_mut();
        let seats: HashMap<EntityId, f32> = marks.iter().filter(|m| m.stays).map(|m| (m.id, m.opacity)).collect();
        let mut symbols = crate::label_boxes::LabelBoxes::default();
        symbols.extend(marks.iter().filter(|m| m.stays).map(CityMark::rect));
        let (ppd, across) = (vg.px_per_deg(), vg.rect.width().min(vg.rect.height()));
        // within a rank, what is on the map already keeps its place
        let mut offered: Vec<&Region> = self.detail_cache.regions.iter().filter(|r| detail.opacity(r.rank) > 0.0 || fades.visible(view, Name::Region(r.id))).collect();
        offered.sort_by(|a, b| {
            a.rank
                .cmp(&b.rank)
                .then(fades.shown(view, Name::Region(b.id)).cmp(&fades.shown(view, Name::Region(a.id))))
                .then(b.size.total_cmp(&a.size))
                .then(a.id.cmp(&b.id))
        });
        for region in offered {
            let Some(entity) = self.doc.entities.get(&region.id) else {
                continue;
            };
            if entity.label_hidden || (self.tool == Tool::Label && entity.label.is_some()) {
                continue;
            }
            let Some(at) = vg.to_screen(entity.label.map_or(region.at, |label| label.at)) else {
                continue;
            };
            let name = Name::Region(region.id);
            let tier = map_core::label_type::Tier::administrative(region.rank);
            let style = self.doc.style.label_type(tier);
            let placed = entity.label.map_or(1.0, |p| p.scale).clamp(0.55, 1.8);
            // the unit on screen, against its name at its ordinary size
            let unit = (region.size.sqrt() * ppd) as f32;
            let plain = style.size * placed * map_core::labels::name_em(&entity.name) as f32;
            let room = unit / plain.max(1.0);
            let (grow, spread) = if detail.graded() {
                ((room / 1.8).max(0.05).powf(0.34).clamp(if region.rank == 1 { 1.0 } else { 0.92 }, if region.rank == 1 { 1.9 } else { 1.5 }), ((room - 2.2) * 0.12).clamp(0.0, 0.55))
            } else {
                (1.0, 0.0)
            };
            let come = if detail.graded() { ((room - 0.72) / 0.3).clamp(0.0, 1.0) } else { 1.0 };
            let go = if detail.graded() { 1.0 - ((unit / across.max(1.0) - 1.5) / 1.1).clamp(0.0, 1.0) } else { 1.0 };
            // its seat, where that has its name: the seat says it (a small
            // unit's where only the kind of place differs, 东山地区 and 东山市)
            let said = entity.capital.filter(|c| self.doc.entities.get(c).is_some_and(|c| {
                c.name == entity.name || (region.rank > 1 && room < 4.0 && entity.capital.is_some_and(|c| fades.shown(view, Name::City(c))) && stem(&c.name) == stem(&entity.name))
            })).and_then(|c| seats.get(&c)).copied().unwrap_or(0.0);
            let there = if detail.graded() { settled(detail.opacity(region.rank).min(come), fades.shown(view, name)) } else { 1.0 };
            let target = there * go * (1.0 - said);
            if target <= 0.0 && !fades.visible(view, name) {
                continue;
            }
            let (text, k) = laid_text(painter, &entity.name, style.size * placed * grow, self.font_family(style.font, style.bold), spread);
            let extent = text.size() * k;
            // where it is meant to be, or a little off it, clear of the cities
            let reach = (unit * 0.3).max(extent.y * 1.2);
            let places = [
                Vec2::ZERO,
                Vec2::new(0.0, -(extent.y * 0.5 + 8.0)),
                Vec2::new(0.0, extent.y * 0.5 + 8.0),
                Vec2::new(0.0, -reach.min(extent.y * 1.7)),
                Vec2::new(0.0, reach.min(extent.y * 1.7)),
                Vec2::new(-reach.min(extent.x * 0.7), 0.0),
                Vec2::new(reach.min(extent.x * 0.7), 0.0),
            ];
            let free = if entity.label.is_some() { 1 } else { places.len() };
            let mut order: Vec<usize> = (0..free).collect();
            if let Some(way) = fades.way(view, name).map(usize::from).filter(|w| *w < free) {
                order.retain(|w| *w != way);
                order.insert(0, way);
            }
            let area_at = |w: usize| Rect::from_center_size(at + places[w], extent).expand(2.0);
            let clear = order.iter().copied().find(|w| !taken.intersects(area_at(*w)) && !symbols.intersects(area_at(*w).shrink(2.0)));
            let way = clear.unwrap_or(order[0]);
            let area = area_at(way);
            let wanted = target > 0.0 && clear.is_some() && share_inside(area, vg.rect) >= 0.5;
            // a large name steps back: it is the ground the others stand on
            let quiet = 1.0 - 0.22 * ((grow - 1.0) / 0.6).clamp(0.0, 1.0);
            let opacity = fades.offer(view, name, if wanted { target } else { 0.0 }, false);
            if wanted {
                fades.set_way(view, name, way as u8);
                taken.push(area);
            }
            if opacity < 0.01 {
                continue;
            }
            let ink = if region.rank == 1 && detail.graded() { province_ink } else { plain_ink };
            let shade = Color32::from_rgba_unmultiplied(halo, halo, halo, 180).gamma_multiply(opacity);
            paint_text(painter, area.center() - extent * 0.5, &text, k, ink.gamma_multiply(opacity * quiet), shade);
        }
        if fades.moving() {
            painter.ctx().request_repaint();
        }
    }
}

/// Text laid out at a size from a fixed ladder, and the scale it is drawn
/// at to be `size` (a size that changes every frame would have every glyph
/// rasterised again). `spread`: space between its letters (em).
pub(crate) fn laid_text(painter: &egui::Painter, text: &str, size: f32, family: egui::FontFamily, spread: f32) -> (Arc<egui::Galley>, f32) {
    let ladder = crate::label_ui::quantised(size);
    let mut job = egui::text::LayoutJob::default();
    // (in steps too: the space is part of the layout)
    let space = (spread * 20.0).round() / 20.0 * ladder;
    job.append(text, 0.0, egui::TextFormat { font_id: egui::FontId::new(ladder, family), color: Color32::PLACEHOLDER, extra_letter_spacing: space, ..Default::default() });
    (painter.layout_job(job), size / ladder)
}

/// Laid out text with a halo, its top left at `at`.
fn paint_text(painter: &egui::Painter, at: Pos2, text: &Arc<egui::Galley>, scale: f32, ink: Color32, shade: Color32) {
    let shape = |offset: Vec2, colour: Color32| {
        let mut shape = egui::epaint::TextShape::new(Pos2::ZERO, text.clone(), colour).with_override_text_color(colour);
        shape.transform(egui::emath::TSTransform::from_scaling(scale));
        shape.pos = at + offset;
        shape
    };
    for offset in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
        painter.add(shape(offset, shade));
    }
    painter.add(shape(Vec2::ZERO, ink));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_settled_name_is_there_or_not_and_holds_on() {
        assert_eq!((settled(0.5, false), settled(0.5, true)), (0.0, 1.0));
        assert_eq!((settled(0.6, false), settled(0.2, true)), (1.0, 0.0));
    }

    #[test]
    fn the_kind_of_place_is_not_its_name() {
        assert_eq!(stem("东山地区"), stem("东山市"));
        assert_eq!(stem("永泉府"), "永泉");
        // (a name that would be left with one character keeps its kind)
        assert_eq!(stem("金市"), "金市");
        assert_eq!(stem("Aldmoor"), "Aldmoor");
    }

    #[test]
    fn zoom_reveals_and_selects_successive_jurisdictions() {
        let mut doc = Document::default();
        let country = doc.add_entity(EntityKind::Country, "A");
        let province = doc.add_subdivision(country, "B").unwrap();
        let district = doc.add_subdivision(province, "C").unwrap();
        let town = doc.add_subdivision(district, "D").unwrap();
        for (zoom, expected) in [
            (1.0, country),
            (2.2, province),
            (4.2, district),
            (7.2, town),
            (9.0, town),
        ] {
            assert_eq!(Detail::at(zoom).owner(&doc, town), expected);
        }
        assert_eq!(Detail::at(f64::INFINITY).owner(&doc, town), town);
        assert!(Detail::at(1.9).opacity(1) > 0.0 && !Detail::at(1.9).visible(1));
        // a rank comes in over most of a zoom level, with no step anywhere
        let mut last = 0.0;
        for i in 0..400 {
            let zoom = 1.0 + i as f64 * 0.02;
            let now = Detail::at(zoom).opacity(1);
            assert!(now >= last && now - last < 0.04, "{zoom}: {last} -> {now}");
            last = now;
        }
        assert_eq!(last, 1.0);
        // ranks come in by the size of their units on screen: late where
        // they are small, each after the one above
        let small = Detail::thresholds([2.5, 1.2, 0.8, 0.0], 3.0);
        assert!(small[0] > 3.0 && small.windows(2).all(|w| w[1] >= w[0] * 1.45), "{small:?}");
        assert!(Detail::thresholds([20.0, 0.0, 0.0, 0.0], 3.0)[0] < Detail::FROM[0]);
        assert_eq!(Detail::thresholds([0.0; 4], 3.0), Detail::FROM);
        // its name grows as it comes in, no more than a fifth, and not at once
        let (first, late) = (Detail::at(1.7).growth(1), Detail::at(8.0).growth(1));
        assert!(first < late && late < 1.2 && Detail::at(f64::INFINITY).growth(1) == 1.0);
    }
}
