//! Sketching: one brush for the whole map. A stroke is read for what it
//! most likely means from where it lies, the way one reads a sketch on
//! paper: a loop in the sea is an island, a loop from a country's coast out
//! into the sea grows that country, a loop on land is a country, a part of
//! one, a town or a lake; a line from land to water is a river, a line
//! across a country is a border that splits it, a line between two cities a
//! road; a dot on land is a city. [`read`] gives the readings best first,
//! with why; [`make`] makes one of them on a copy of the map, naming what
//! it creates. The desktop applies the best at once and offers the others
//! (see `map_app::sketch_ui`); scripts and AI call `edit.sketch`.
//!
//! The rules are plain and explainable, no learned model (see
//! `docs/RL_EVALUATION.md`).

use crate::doc::{Document, EntityId, EntityKind, LineFeature, LineId};
use crate::geom::{self, LonLat, P2};
use crate::lasso::{self, Kind};
use crate::names::{self, NameKind, NameStyle};
use crate::overlay::{self, DrawIntent};
use crate::topo::FaceKind;
use geo::{Area, BooleanOps};
use std::collections::HashSet;

/// What was drawn: a dot, an open line or a closed loop (first point not
/// repeated).
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Point(LonLat),
    Line(Vec<LonLat>),
    Loop(Vec<LonLat>),
}

impl Mark {
    pub fn points(&self) -> &[LonLat] {
        match self {
            Mark::Point(p) => std::slice::from_ref(p),
            Mark::Line(v) | Mark::Loop(v) => v,
        }
    }
}

/// What a mark can be made into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Intent {
    /// New land where there is water (the loop's land stays as it is).
    Land,
    /// A main island and smaller ones in the water.
    Islands,
    /// The water and unclaimed land in the loop join this country.
    Coast(EntityId),
    /// The land in the loop becomes a new country (water stays water).
    Country,
    /// The country's land in the loop becomes a new region under it.
    Province(EntityId),
    /// The land in the loop becomes water.
    Lake,
    /// Streets, blocks and buildings.
    Town,
    /// Towns placed where the land is good, joined by roads.
    Settlements,
    /// Woodland, or mountains on high ground.
    Forest,
    River,
    /// The country's land on the smaller side of the line becomes a new
    /// country.
    Border(EntityId),
    /// A road (a sea lane on water) along the line.
    Road,
    City,
}

impl Intent {
    /// A stable key, for scripts.
    pub fn key(self) -> &'static str {
        match self {
            Intent::Land => "land",
            Intent::Islands => "islands",
            Intent::Coast(_) => "coast",
            Intent::Country => "country",
            Intent::Province(_) => "province",
            Intent::Lake => "lake",
            Intent::Town => "town",
            Intent::Settlements => "settlements",
            Intent::Forest => "forest",
            Intent::River => "river",
            Intent::Border(_) => "border",
            Intent::Road => "road",
            Intent::City => "city",
        }
    }

    /// What it makes, in a few words (Chinese), with the country it is
    /// about.
    pub fn label(self, doc: &Document) -> String {
        let name = |e: EntityId| doc.entities.get(&e).map_or_else(String::new, |x| x.name.clone());
        match self {
            Intent::Land => "陆地".into(),
            Intent::Islands => "群岛".into(),
            Intent::Coast(x) => format!("扩大“{}”", name(x)),
            Intent::Country => "新国家".into(),
            Intent::Province(x) => format!("“{}”的新地区", name(x)),
            Intent::Lake => "湖泊".into(),
            Intent::Town => "城镇街区".into(),
            Intent::Settlements => "聚落与道路".into(),
            Intent::Forest => "林地或山地".into(),
            Intent::River => "河流".into(),
            Intent::Border(x) => format!("从“{}”分出新国家", name(x)),
            Intent::Road => "道路".into(),
            Intent::City => "城市".into(),
        }
    }
}

/// Why a mark was read as it was: where it lies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// A loop mostly on water.
    MostlySea,
    /// A loop over a coast.
    OverCoast,
    /// A loop around a small patch of land (a town's size).
    SmallPatch,
    /// A loop around land no one holds.
    Unclaimed,
    /// A loop inside one country.
    Within(EntityId),
    /// A loop over several countries' land.
    SeveralOwners,
    /// A dot on land.
    Dot,
    /// A line from one city to another.
    BetweenCities,
    /// A line from a city back to it.
    CityAndBack,
    /// A line across a country, from outside it to outside it.
    Across(EntityId),
    /// A line from land to water.
    LandToWater,
    /// A line on the water.
    OnWater,
    /// A line on land.
    OnLand,
}

impl Why {
    /// In a few words (Chinese).
    pub fn text(self, doc: &Document) -> String {
        let name = |e: EntityId| doc.entities.get(&e).map_or_else(String::new, |x| x.name.clone());
        match self {
            Why::MostlySea => "大部分在水面上".into(),
            Why::OverCoast => "跨过海岸".into(),
            Why::SmallPatch => "陆地上的一小片".into(),
            Why::Unclaimed => "圈住了无主的陆地".into(),
            Why::Within(x) => format!("在“{}”境内", name(x)),
            Why::SeveralOwners => "圈住了几国的土地".into(),
            Why::Dot => "在陆地上点了一下".into(),
            Why::BetweenCities => "连起两座城市".into(),
            Why::CityAndBack => "从一座城市出发又回到它".into(),
            Why::Across(x) => format!("横穿“{}”", name(x)),
            Why::LandToWater => "从陆地画到水边".into(),
            Why::OnWater => "画在水面上".into(),
            Why::OnLand => "画在陆地上".into(),
        }
    }
}

/// How a mark is read: what it could be, the most likely first, and why
/// the first.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub choices: Vec<Intent>,
    pub why: Why,
}

/// What [`make`] made.
#[derive(Clone, Debug)]
pub struct Made {
    pub doc: Document,
    pub intent: Intent,
    /// One line on what changed (Chinese).
    pub summary: String,
    /// The name given to what was made (empty when nothing was named).
    pub name: String,
    /// The area it made or moved, km² (0 for lines and cities).
    pub km2: f64,
    /// The country, region or city made, to select.
    pub entity: Option<EntityId>,
    /// The river or road made.
    pub line: Option<LineId>,
}

/// What lies at a point: land or water, and whose.
fn at(doc: &Document, p: LonLat) -> (bool, Option<EntityId>) {
    let f = doc.topo.face_at(p);
    let land = doc.topo.faces.get(&f).is_some_and(|x| x.kind == FaceKind::Land);
    (land, if land { doc.owner.get(&f).copied() } else { None })
}

/// Reads `mark`. `near` is how close (degrees) a line's end must come to
/// a city to start or end there.
pub fn read(doc: &Document, mark: &Mark, near: f64) -> Result<Reading, String> {
    match mark {
        Mark::Point(p) => {
            if at(doc, *p).0 {
                Ok(Reading { choices: vec![Intent::City], why: Why::Dot })
            } else {
                Err("水面上放不了城市：在水面上画一个圈，就是一座岛".into())
            }
        }
        Mark::Loop(ring) => read_loop(doc, ring),
        Mark::Line(pts) => read_line(doc, pts, near),
    }
}

fn read_loop(doc: &Document, ring: &[LonLat]) -> Result<Reading, String> {
    if ring.len() < 3 {
        return Err("圈至少需要 3 个点".into());
    }
    let sv = lasso::survey(doc, ring)?;
    let top = sv.owners.first().copied();
    let mut c = Vec::new();
    let why;
    if sv.land < 0.2 {
        why = Why::MostlySea;
        c.extend([Intent::Land, Intent::Islands]);
        if let Some(x) = sv.owners.iter().find_map(|(o, _)| *o) {
            c.push(Intent::Coast(x));
        }
    } else if sv.land < 0.75 {
        why = Why::OverCoast;
        match top {
            Some((Some(x), share)) if share >= 0.5 => c.extend([Intent::Coast(x), Intent::Land]),
            _ => c.push(Intent::Land),
        }
        c.extend([Intent::Country, Intent::Lake]);
    } else {
        let small = sv.suggestions.first() == Some(&Kind::Town);
        let unowned = matches!(top, Some((None, share)) if share >= 0.6);
        let within = match top {
            Some((Some(x), share)) if share >= 0.85 => Some(x),
            _ => None,
        };
        if small {
            why = Why::SmallPatch;
            c.push(Intent::Town);
        } else if unowned {
            why = Why::Unclaimed;
        } else if let Some(x) = within {
            why = Why::Within(x);
        } else {
            why = Why::SeveralOwners;
        }
        match within {
            Some(x) if !unowned => c.extend([Intent::Province(x), Intent::Country]),
            _ => c.push(Intent::Country),
        }
        c.extend([Intent::Lake, Intent::Forest]);
        if !small {
            c.push(Intent::Settlements);
        }
    }
    Ok(Reading { choices: c, why })
}

fn read_line(doc: &Document, pts: &[LonLat], near: f64) -> Result<Reading, String> {
    if pts.len() < 2 {
        return Err("线至少需要两个点".into());
    }
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let (ends_land, ends_owner) = ((at(doc, a).0, at(doc, b).0), (at(doc, a).1, at(doc, b).1));
    let cities = (doc.city_at(a, near), doc.city_at(b, near));
    // the country the line runs over most: a border when it runs across
    // it from outside to outside, over a fifth of its length at least
    let n = 24;
    let samples = along(pts, n);
    let mut over: Vec<Option<EntityId>> = samples.iter().map(|p| at(doc, *p).1).collect();
    over.retain(|o| o.is_some());
    let mut counts: Vec<(EntityId, usize)> = Vec::new();
    for o in over.iter().flatten() {
        match counts.iter_mut().find(|(e, _)| e == o) {
            Some(c) => c.1 += 1,
            None => counts.push((*o, 1)),
        }
    }
    counts.sort_by_key(|c| std::cmp::Reverse(c.1));
    let across = counts.first().filter(|(_, k)| *k * 5 >= n).map(|(x, _)| *x).filter(|x| ends_owner.0 != Some(*x) && ends_owner.1 != Some(*x));
    let mut c = Vec::new();
    let why;
    if let (Some(p), Some(q)) = cities {
        if p != q {
            why = Why::BetweenCities;
            c.push(Intent::Road);
        } else {
            why = Why::CityAndBack;
        }
    } else if ends_land.0 != ends_land.1 {
        why = Why::LandToWater;
        c.push(Intent::River);
    } else if let Some(x) = across {
        why = Why::Across(x);
        c.push(Intent::Border(x));
    } else if !ends_land.0 {
        why = Why::OnWater;
        c.push(Intent::Road);
    } else {
        why = Why::OnLand;
        c.push(Intent::River);
    }
    for more in [Intent::River, Intent::Road] {
        if !c.contains(&more) {
            c.push(more);
        }
    }
    if let Some(x) = across.filter(|x| !c.contains(&Intent::Border(*x))) {
        c.push(Intent::Border(x));
    }
    Ok(Reading { choices: c, why })
}

/// `n` points evenly spaced along a line (by its length in the plane).
fn along(pts: &[LonLat], n: usize) -> Vec<LonLat> {
    let path = geom::unwrap_path(pts, None);
    let lens: Vec<f64> = path.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).collect();
    let total: f64 = lens.iter().sum();
    if total <= 0.0 {
        return vec![pts[0]; n];
    }
    (0..n)
        .map(|k| {
            let mut want = total * (k as f64 + 0.5) / n as f64;
            let mut i = 0;
            while i + 1 < lens.len() && want > lens[i] {
                want -= lens[i];
                i += 1;
            }
            let t = if lens[i] > 0.0 { (want / lens[i]).clamp(0.0, 1.0) } else { 0.0 };
            let (a, b) = (path[i], path[i + 1]);
            LonLat::new(geom::wrap_lon(a[0] + (b[0] - a[0]) * t), a[1] + (b[1] - a[1]) * t)
        })
        .collect()
}

/// A seed from the points: the same stroke, the same names and detail.
pub fn seed_of(pts: &[LonLat]) -> u64 {
    pts.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, p| (h ^ p.lon.to_bits()).wrapping_mul(0x100_0000_01b3).rotate_left(17) ^ p.lat.to_bits())
}

/// A new name of `kind` in the style that suits the place (that of `near`,
/// when it has one), not used yet.
fn new_name(doc: &Document, kind: NameKind, near: Option<EntityId>, seed: u64) -> String {
    let style = near.and_then(|e| doc.name_style_for(e)).unwrap_or(NameStyle::Huaxia);
    let taken: HashSet<String> = doc.entities.values().map(|e| e.name.clone()).chain(doc.rivers.values().map(|r| r.name.clone())).collect();
    names::unique(style, kind, 1, seed, &taken).pop().unwrap_or_else(|| kind.name().to_string())
}

/// A colour of the palette no neighbour of `e` has.
fn colour_apart(doc: &mut Document, e: EntityId) {
    let palette = crate::colouring::palette();
    let next = doc.country_neighbours().get(&e).cloned().unwrap_or_default();
    let used: Vec<[u8; 4]> = next.iter().filter_map(|n| doc.entities.get(n)).map(|x| x.color).collect();
    let start = (e.0 as usize * 7) % palette.len().max(1);
    if let Some(c) = (0..palette.len()).map(|k| palette[(start + k) % palette.len()]).find(|c| !used.contains(c)) {
        doc.entities.get_mut(&e).unwrap().color = c;
    }
}

/// The land of `doc` inside `ring` that no one holds, as pieces (outline
/// and holes).
fn unowned_land(doc: &Document, ring: &[LonLat]) -> Vec<(Vec<LonLat>, Vec<Vec<LonLat>>)> {
    let mut a: Vec<P2> = geom::ring_to_planar(&ring.iter().map(|p| p.normalized()).collect::<Vec<_>>());
    if geom::signed_area(&a) < 0.0 {
        a.reverse();
    }
    let ab = geom::bbox(&a);
    let ls = |r: &[P2]| geo::LineString::from(r.iter().map(|p| (p[0], p[1])).collect::<Vec<_>>());
    let mut out = Vec::new();
    for (f, face) in doc.topo.faces.iter() {
        if face.kind != FaceKind::Land || doc.owner.contains_key(f) {
            continue;
        }
        let (outer, holes) = doc.topo.face_planar(*f);
        if outer.len() < 3 {
            continue;
        }
        let fb = geom::bbox(&outer);
        let shift = (((fb[0] + fb[2]) - (ab[0] + ab[2])) * 0.5 / 360.0).round() * 360.0;
        let moved: Vec<P2> = a.iter().map(|q| [q[0] + shift, q[1]]).collect();
        let mb = geom::bbox(&moved);
        if mb[2] < fb[0] || mb[0] > fb[2] || mb[3] < fb[1] || mb[1] > fb[3] {
            continue;
        }
        let land = geo::Polygon::new(ls(&outer), holes.iter().map(|h| ls(h)).collect());
        for poly in land.intersection(&geo::Polygon::new(ls(&moved), vec![])).0 {
            let ring = |l: &geo::LineString<f64>| -> Vec<LonLat> {
                let mut v: Vec<LonLat> = l.coords().map(|c| LonLat::new(c.x, c.y)).collect();
                v.dedup();
                if v.len() > 1 && v.first() == v.last() {
                    v.pop();
                }
                v
            };
            let o = ring(poly.exterior());
            if o.len() >= 3 && poly.unsigned_area() > 1e-9 {
                out.push((o, poly.interiors().iter().map(ring).filter(|h| h.len() >= 3).collect()));
            }
        }
    }
    out
}

/// The land inside `ring` goes to `to`: from every country holding some,
/// and the unclaimed land. Water stays water. Returns whether any did.
fn claim_land(doc: &mut Document, ring: &[LonLat], to: EntityId) -> Result<bool, String> {
    let sv = lasso::survey(doc, ring)?;
    let mut any = false;
    for (owner, _) in &sv.owners {
        match owner {
            Some(x) if *x != to => any |= doc.transfer_land(*x, to, ring).is_ok(),
            Some(_) => {}
            None => {
                for (outer, holes) in unowned_land(doc, ring) {
                    *doc = overlay::apply_with_holes(doc, &outer, &holes, DrawIntent::Take(to))?.0;
                    any = true;
                }
            }
        }
    }
    Ok(any)
}

/// The side of `line` (left or right, as drawn) as a polygon reaching
/// `reach` degrees away from it.
fn side(line: &[LonLat], reach: f64, left: bool) -> Vec<LonLat> {
    let path = geom::unwrap_path(line, None);
    let (a, b) = (path[0], path[path.len() - 1]);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt().max(1e-9);
    let (nx, ny) = if left { (-dy / len, dx / len) } else { (dy / len, -dx / len) };
    let mut out: Vec<P2> = path.clone();
    out.push([b[0] + nx * reach, (b[1] + ny * reach).clamp(-89.0, 89.0)]);
    out.push([a[0] + nx * reach, (a[1] + ny * reach).clamp(-89.0, 89.0)]);
    out.iter().map(|p| LonLat::new(geom::wrap_lon(p[0]), p[1])).collect()
}

/// How much of `e`'s land (planar degrees², for comparing) lies in `ring`.
fn land_in(doc: &Document, e: EntityId, ring: &[LonLat]) -> f64 {
    let a = geom::unwrap_path(ring, None);
    let ls = |r: &[P2]| geo::LineString::from(r.iter().map(|p| (p[0], p[1])).collect::<Vec<_>>());
    doc.dissolve(e)
        .iter()
        .map(|p| {
            let pb = geom::bbox(&p.outer);
            let ab = geom::bbox(&a);
            let shift = (((pb[0] + pb[2]) - (ab[0] + ab[2])) * 0.5 / 360.0).round() * 360.0;
            let moved = geo::Polygon::new(ls(&a.iter().map(|q| [q[0] + shift, q[1]]).collect::<Vec<_>>()), vec![]);
            let land = geo::Polygon::new(ls(&p.outer), p.holes.iter().map(|h| ls(h)).collect());
            land.intersection(&moved).unsigned_area()
        })
        .sum()
}

/// Makes `intent` of `mark` on a copy of `doc`.
pub fn make(doc: &Document, mark: &Mark, intent: Intent) -> Result<Made, String> {
    let pts = mark.points();
    let seed = seed_of(pts);
    let mut d = doc.clone();
    let made = |d: Document, summary: String, name: String, km2: f64, entity: Option<EntityId>, line: Option<LineId>| Made { doc: d, intent, summary, name, km2, entity, line };
    let ring = || -> Result<&[LonLat], String> {
        match mark {
            Mark::Loop(r) if r.len() >= 3 => Ok(r),
            _ => Err("这需要一个闭合的圈".into()),
        }
    };
    let line = || -> Result<&[LonLat], String> {
        match mark {
            Mark::Line(v) if v.len() >= 2 => Ok(v),
            _ => Err("这需要一条线".into()),
        }
    };
    // coasts and lake shores: fractal detail below the shape drawn
    let natural = |d: &Document, ring: &[LonLat], how: DrawIntent| -> Result<(Document, overlay::OverlayReport), String> {
        let detailed = crate::smooth::natural(ring, true, 0.18, seed);
        overlay::apply_smooth(d, &detailed, &[], how, &detailed).or_else(|_| overlay::apply_smooth(d, ring, &[], how, ring))
    };
    let founded = |d: &mut Document, e: EntityId| {
        if let Some(y) = doc.year {
            let _ = d.set_lifespan(e, Some(y), None);
        }
    };
    match intent {
        Intent::Land => {
            let (next, rep) = natural(&d, ring()?, DrawIntent::AddLand)?;
            if rep.added_km2 <= 0.0 {
                return Err("圈里没有水面可以变成陆地".into());
            }
            Ok(made(next, format!("新陆地 {:.0} km²", rep.added_km2), String::new(), rep.added_km2, None, None))
        }
        Intent::Coast(x) => {
            let (next, rep) = natural(&d, ring()?, DrawIntent::Expand(x))?;
            let km2 = rep.added_km2 + rep.taken.iter().map(|t| t.1).sum::<f64>();
            Ok(made(next, format!("“{}”扩大 {km2:.0} km²", doc.entities[&x].name), doc.entities[&x].name.clone(), km2, Some(x), None))
        }
        Intent::Lake => {
            let (next, rep) = natural(&d, ring()?, DrawIntent::CarveWater)?;
            if rep.carved_km2 <= 0.0 {
                return Err("圈里没有陆地可以挖成湖".into());
            }
            Ok(made(next, format!("湖泊 {:.0} km²", rep.carved_km2), String::new(), rep.carved_km2, None, None))
        }
        Intent::Country => {
            let r = ring()?;
            let near = lasso::survey(doc, r)?.owners.iter().find_map(|(o, _)| *o);
            let name = new_name(doc, NameKind::Country, near, seed);
            let e = d.add_entity(EntityKind::Country, &name);
            // a country of the land inside: its outline follows the stroke
            if !claim_land(&mut d, r, e)? {
                return Err("圈里没有陆地".into());
            }
            colour_apart(&mut d, e);
            if near.is_some() {
                founded(&mut d, e);
            }
            let km2 = d.areas_by_entity().get(&e).copied().unwrap_or(0.0);
            Ok(made(d, format!("新国家“{name}” {km2:.0} km²"), name, km2, Some(e), None))
        }
        Intent::Province(x) => {
            let r = ring()?;
            let n = doc.entities.values().filter(|e| e.parent == Some(x)).count();
            let name = new_name(doc, NameKind::Region, Some(x), seed.wrapping_add(n as u64));
            let e = d.add_subdivision(x, &name)?;
            let (next, _) = overlay::apply_smooth(&d, r, &[], DrawIntent::Subdivide { parent: x, child: e }, r)?;
            d = next;
            let km2 = d.areas_by_entity().get(&e).copied().unwrap_or(0.0);
            if km2 <= 0.0 {
                return Err(format!("圈里没有“{}”直接管辖的土地", doc.entities[&x].name));
            }
            founded(&mut d, e);
            Ok(made(d, format!("“{}”的新地区“{name}” {km2:.0} km²", doc.entities[&x].name), name, km2, Some(e), None))
        }
        Intent::Islands | Intent::Town | Intent::Settlements | Intent::Forest => {
            let kind = match intent {
                Intent::Islands => Kind::Islands,
                Intent::Town => Kind::Town,
                Intent::Settlements => Kind::Settlements,
                _ => Kind::Wilds,
            };
            let out = lasso::generate(doc, ring()?, &lasso::Spec { kind, seed, ..lasso::Spec::default() })?;
            let entity = out.report.cities.iter().find(|c| c.new).map(|c| c.id);
            let name = entity.and_then(|c| out.doc.entities.get(&c)).map_or_else(String::new, |c| c.name.clone());
            Ok(made(out.doc, out.report.summary(), name, 0.0, entity, None))
        }
        Intent::River => {
            let mut pts = line()?.to_vec();
            // from the land to the water
            if !at(doc, pts[0]).0 && at(doc, pts[pts.len() - 1]).0 {
                pts.reverse();
            }
            let source = at(doc, pts[0]).1;
            let name = new_name(doc, NameKind::River, source, seed);
            let pts = crate::smooth::natural(&pts, false, 0.15, seed);
            let id = LineId(d.topo.alloc());
            let many = pts.len();
            d.rivers.insert(id, LineFeature { name: name.clone(), pts, route: None, legend: String::new(), show_name: false, hidden: false });
            if (3..=4000).contains(&many) {
                d.curve_from_points(id, true)?;
            }
            Ok(made(d, format!("河流“{name}”"), name, 0.0, None, Some(id)))
        }
        Intent::Road => {
            let mut pts = line()?.to_vec();
            // its ends on the cities they reach
            let reach = geom::geo_dist_deg(pts[0], pts[pts.len() - 1]) * 0.1;
            let ends = (doc.city_at(pts[0], reach), doc.city_at(pts[pts.len() - 1], reach));
            let pos = |c: Option<EntityId>| c.and_then(|c| doc.entities.get(&c)).and_then(|x| x.pos);
            if let Some(p) = pos(ends.0) {
                pts[0] = p;
            }
            if let Some(p) = pos(ends.1) {
                let last = pts.len() - 1;
                pts[last] = p;
            }
            let name = match (ends.0, ends.1) {
                (Some(a), Some(b)) => format!("{}—{}", doc.entities[&a].name, doc.entities[&b].name),
                _ => "道路".to_string(),
            };
            let id = LineId(d.topo.alloc());
            let many = pts.len();
            d.rivers.insert(id, LineFeature { name: name.clone(), pts, route: Some(crate::roads::road_style()), legend: String::new(), show_name: false, hidden: false });
            if (3..=4000).contains(&many) {
                d.curve_from_points(id, true)?;
            }
            Ok(made(d, format!("道路“{name}”"), name, 0.0, None, Some(id)))
        }
        Intent::Border(x) => {
            let l = line()?;
            let b = doc.dissolve(x).iter().map(|p| geom::bbox(&p.outer)).fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |m, b| [m[0].min(b[0]), m[1].min(b[1]), m[2].max(b[2]), m[3].max(b[3])]);
            if !b[0].is_finite() {
                return Err("这个国家在这一年没有领土".into());
            }
            let reach = ((b[2] - b[0]).hypot(b[3] - b[1]) * 1.5).clamp(1e-3, 60.0);
            // the smaller side goes
            let sides = [side(l, reach, true), side(l, reach, false)];
            let shares = [land_in(doc, x, &sides[0]), land_in(doc, x, &sides[1])];
            let pick = if shares[0] > 0.0 && (shares[0] <= shares[1] || shares[1] <= 0.0) { 0 } else { 1 };
            if shares[pick] <= 0.0 {
                return Err(format!("这条线没有把“{}”分开", doc.entities[&x].name));
            }
            let name = new_name(doc, NameKind::Country, Some(x), seed);
            let e = d.add_entity(doc.entities[&x].kind, &name);
            let _ = d.record_parent(e, doc.entities[&x].parent);
            let km2 = d.transfer_land(x, e, &sides[pick])?;
            colour_apart(&mut d, e);
            founded(&mut d, e);
            Ok(made(d, format!("“{name}”从“{}”分出 {km2:.0} km²", doc.entities[&x].name), name, km2, Some(e), None))
        }
        Intent::City => {
            let Mark::Point(p) = mark else { return Err("城市要点在一处".into()) };
            let owner = at(doc, *p).1;
            let name = new_name(doc, NameKind::City, owner, seed);
            let c = d.add_city(*p, &name);
            // a country's first city is its capital
            if let Some(x) = owner.filter(|x| d.entities.get(x).is_some_and(|e| e.kind == EntityKind::Country && e.capital.is_none())) {
                d.entities.get_mut(&x).unwrap().capital = Some(c);
            }
            Ok(made(d, format!("城市“{name}”"), name, 0.0, Some(c), None))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topo::BACKGROUND;

    /// A sea with one square continent (unclaimed) from 0° to 20°.
    fn sea_and_land() -> Document {
        let mut d = Document::default();
        let sq = |x0: f64, y0: f64, x1: f64, y1: f64| vec![LonLat::new(x0, y0), LonLat::new(x1, y0), LonLat::new(x1, y1), LonLat::new(x0, y1)];
        d.add_ring_face(&sq(0.0, 0.0, 20.0, 20.0), FaceKind::Land).unwrap();
        d
    }

    fn circle(x: f64, y: f64, r: f64) -> Vec<LonLat> {
        (0..24).map(|k| {
            let a = k as f64 / 24.0 * std::f64::consts::TAU;
            LonLat::new(x + r * a.cos(), y + r * a.sin())
        }).collect()
    }

    #[test]
    fn a_loop_in_the_sea_is_land_and_on_land_a_country() {
        let d = sea_and_land();
        let sea = Mark::Loop(circle(-20.0, 10.0, 4.0));
        let r = read(&d, &sea, 0.5).unwrap();
        assert_eq!(r.choices[0], Intent::Land, "{r:?}");
        let island = make(&d, &sea, Intent::Land).unwrap();
        assert!(island.doc.topo.faces.values().filter(|f| f.kind == FaceKind::Land).count() > d.topo.faces.values().filter(|f| f.kind == FaceKind::Land).count());
        island.doc.topo.validate().unwrap();
        // a loop on the unclaimed continent: a new country of its land
        let inland = Mark::Loop(circle(10.0, 10.0, 5.0));
        let r = read(&d, &inland, 0.5).unwrap();
        assert_eq!(r.choices[0], Intent::Country, "{r:?}");
        let c = make(&d, &inland, Intent::Country).unwrap();
        let e = c.entity.unwrap();
        assert!(!c.doc.entities[&e].name.is_empty());
        assert!(c.doc.areas_by_entity()[&e] > 0.0);
        c.doc.topo.validate().unwrap();
        // a loop inside that country: a region of it first
        let inner = Mark::Loop(circle(10.0, 10.0, 2.0));
        let r = read(&c.doc, &inner, 0.5).unwrap();
        assert_eq!(r.choices[..2], [Intent::Province(e), Intent::Country], "{r:?}");
        let p = make(&c.doc, &inner, Intent::Province(e)).unwrap();
        assert_eq!(p.doc.entities[&p.entity.unwrap()].parent, Some(e));
        // a lake, too
        let lake = make(&c.doc, &inner, Intent::Lake).unwrap();
        assert!(lake.summary.contains("湖泊"));
    }

    #[test]
    fn a_country_drawn_over_the_coast_takes_only_the_land() {
        let d = sea_and_land();
        // half on the continent, half in the sea
        let over = Mark::Loop(circle(20.0, 10.0, 4.0));
        let r = read(&d, &over, 0.5).unwrap();
        assert_eq!(r.choices[0], Intent::Land, "unclaimed coast: more land first ({r:?})");
        assert!(r.choices.contains(&Intent::Country));
        let sea0 = d.topo.face_area(BACKGROUND, d.radius());
        let c = make(&d, &over, Intent::Country).unwrap();
        let sea1 = c.doc.topo.face_area(BACKGROUND, c.doc.radius());
        assert!((sea1 - sea0).abs() < 1e-6 * sea0, "the sea is untouched: {sea0} → {sea1}");
        // the country's coast reads as growing it
        let e = c.entity.unwrap();
        let r = read(&c.doc, &Mark::Loop(circle(21.0, 10.0, 2.5)), 0.5).unwrap();
        assert_eq!(r.choices[0], Intent::Coast(e), "{r:?}");
    }

    #[test]
    fn lines_are_rivers_borders_and_roads_and_dots_cities() {
        let d = sea_and_land();
        let country = make(&d, &Mark::Loop(vec![LonLat::new(-1.0, -1.0), LonLat::new(21.0, -1.0), LonLat::new(21.0, 21.0), LonLat::new(-1.0, 21.0)]), Intent::Country).unwrap();
        let (d, e) = (country.doc, country.entity.unwrap());
        // from inland to the sea: a river, named
        let river = Mark::Line(vec![LonLat::new(10.0, 10.0), LonLat::new(15.0, 12.0), LonLat::new(25.0, 12.0)]);
        let r = read(&d, &river, 0.3).unwrap();
        assert_eq!(r.choices[0], Intent::River, "{r:?}");
        let m = make(&d, &river, Intent::River).unwrap();
        assert!(!m.doc.rivers[&m.line.unwrap()].name.is_empty());
        // across the country from sea to sea: a border, the smaller side a new country
        let cut = Mark::Line(vec![LonLat::new(15.0, -5.0), LonLat::new(15.0, 25.0)]);
        let r = read(&d, &cut, 0.3).unwrap();
        assert_eq!(r.choices[0], Intent::Border(e), "{r:?}");
        let split = make(&d, &cut, Intent::Border(e)).unwrap();
        let areas = split.doc.areas_by_entity();
        let (old, new) = (areas[&e], areas[&split.entity.unwrap()]);
        assert!(new > 0.0 && new < old, "the smaller side goes: {new} of {old}");
        split.doc.topo.validate().unwrap();
        // dots on land: cities, the first the capital
        let a = make(&d, &Mark::Point(LonLat::new(5.0, 5.0)), Intent::City).unwrap();
        let ca = a.entity.unwrap();
        assert_eq!(a.doc.entities[&e].capital, Some(ca));
        let b = make(&a.doc, &Mark::Point(LonLat::new(12.0, 14.0)), Intent::City).unwrap();
        let cb = b.entity.unwrap();
        assert_eq!(b.doc.entities[&e].capital, Some(ca), "the capital stays");
        assert!(read(&d, &Mark::Point(LonLat::new(-30.0, 5.0)), 0.3).is_err(), "no city on the sea");
        // between the two cities: a road, its ends on them
        let road = Mark::Line(vec![LonLat::new(5.2, 5.1), LonLat::new(9.0, 10.0), LonLat::new(11.9, 13.8)]);
        let r = read(&b.doc, &road, 0.5).unwrap();
        assert_eq!(r.choices[0], Intent::Road, "{r:?}");
        let m = make(&b.doc, &road, Intent::Road).unwrap();
        let line = &m.doc.rivers[&m.line.unwrap()];
        assert!(line.route.is_some());
        assert!(line.name.contains(&b.doc.entities[&ca].name) && line.name.contains(&b.doc.entities[&cb].name));
    }

    #[test]
    fn the_same_stroke_makes_the_same_thing() {
        let d = sea_and_land();
        let m = Mark::Loop(circle(10.0, 10.0, 5.0));
        let (a, b) = (make(&d, &m, Intent::Country).unwrap(), make(&d, &m, Intent::Country).unwrap());
        assert_eq!(a.doc.entities[&a.entity.unwrap()].name, b.doc.entities[&b.entity.unwrap()].name);
        assert_eq!(a.summary, b.summary);
    }
}
