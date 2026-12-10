//! Higher-level ("semantic") work for a model or a script: what a person
//! would ask for in one sentence, done as one checked edit of the draft
//! ("from 1805 Y annexes X", "a campaign with these stages and battles",
//! "a new world of 30 countries"), and the geography a model needs to plan
//! such edits (a unit's neighbours and coast, its outline).
//!
//! The edits keep to the rules of [`crate::edits`]: they change the draft
//! only, from the request's year, and a result whose topology does not hold
//! is refused. The limits on what a request may ask for are in
//! [`crate::guard`].

use crate::guard;
use crate::queries::find_entity;
use crate::{ApiError, ApiResult, Context, Session};
use map_core::deco::Deco;
use map_core::doc::{Dash, Document, EntityId, EntityKind, LineFeature, LineId, RouteStyle};
use map_core::geom::{self, LonLat};
use map_core::symbol::{MapSymbol, NamePlace, SymbolKind};
use map_core::topo::{FaceKind, BACKGROUND};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

/// An entity named by an argument: an id, a name, or {id|code|name}.
fn entity(d: &Document, args: &Value, k: &str) -> Result<EntityId, ApiError> {
    match args.get(k) {
        Some(Value::Number(n)) => find_entity(d, &json!({"id": n})),
        Some(Value::String(s)) => match s.trim().parse::<u64>() {
            Ok(n) if d.entities.contains_key(&EntityId(n)) => Ok(EntityId(n)),
            _ => find_entity(d, &json!({"name": s.trim()})),
        },
        Some(v @ Value::Object(_)) => find_entity(d, v),
        _ => Err(ApiError::BadRequest(format!("缺少参数 {k}（实体 id、名称或 {{id|code|name}}）"))),
    }
}

fn colour(s: &str) -> Result<[u8; 4], ApiError> {
    let h = s.trim().trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6 || h.len() == 8).ok_or_else(|| ApiError::BadRequest(format!("颜色“{s}”应为 #rrggbb 或 #rrggbbaa")))?;
    Ok(if h.len() == 6 { [(v >> 16) as u8, (v >> 8) as u8, v as u8, 255] } else { [(v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8] })
}

fn colour_arg(args: &Value, k: &str) -> Result<Option<[u8; 4]>, ApiError> {
    args.get(k).and_then(Value::as_str).map(colour).transpose()
}

fn f64_arg(args: &Value, k: &str) -> Option<f64> {
    args.get(k).and_then(Value::as_f64).filter(|x| x.is_finite())
}

fn place(args: &Value) -> Result<LonLat, ApiError> {
    match (f64_arg(args, "lon"), f64_arg(args, "lat")) {
        (Some(lon), Some(lat)) => guard::lonlat(lon, lat),
        _ => Err(ApiError::BadRequest("需要 lon 与 lat".into())),
    }
}

fn symbol_kind(s: &str) -> Result<SymbolKind, ApiError> {
    Ok(match s {
        "peak" => SymbolKind::Peak,
        "volcano" => SymbolKind::Volcano,
        "pass" => SymbolKind::Pass,
        "battle" => SymbolKind::Battle,
        "camp" => SymbolKind::Camp,
        "fort" => SymbolKind::Fort,
        "capital" => SymbolKind::Capital,
        "port" => SymbolKind::Port,
        "lighthouse" => SymbolKind::Lighthouse,
        "temple" => SymbolKind::Temple,
        "mine" => SymbolKind::Mine,
        "site" => SymbolKind::Site,
        "glyph" => SymbolKind::Glyph,
        k => return Err(ApiError::BadRequest(format!("符号种类“{k}”不存在；可选 {}", SYMBOL_KINDS.join("、")))),
    })
}

pub(crate) const SYMBOL_KINDS: [&str; 13] = ["peak", "volcano", "pass", "battle", "camp", "fort", "capital", "port", "lighthouse", "temple", "mine", "site", "glyph"];

fn name_place(args: &Value) -> Result<NamePlace, ApiError> {
    Ok(match args.get("name_place").and_then(Value::as_str).unwrap_or("right") {
        "right" => NamePlace::Right,
        "left" => NamePlace::Left,
        "above" => NamePlace::Above,
        "below" => NamePlace::Below,
        k => return Err(ApiError::BadRequest(format!("name_place“{k}”应为 right、left、above 或 below"))),
    })
}

/// A route's look from the arguments, over `base`: colour, width, dash,
/// arrow, broad (a filled arrow whose width shows strength), deco (teeth
/// for a front line, ticks for a railway, peaks, trees), flip.
pub(crate) fn route_style(args: &Value, base: RouteStyle) -> Result<RouteStyle, ApiError> {
    let mut s = base;
    if let Some(c) = colour_arg(args, "color")? {
        s.color = c;
    }
    if let Some(w) = f64_arg(args, "width") {
        s.width = w.clamp(0.3, 80.0) as f32;
    }
    if let Some(d) = args.get("dash").and_then(Value::as_str) {
        s.dash = match d {
            "solid" => Dash::Solid,
            "dashed" => Dash::Dashed,
            "dotted" => Dash::Dotted,
            k => return Err(ApiError::BadRequest(format!("dash“{k}”应为 solid、dashed 或 dotted"))),
        };
    }
    if let Some(a) = args.get("arrow").and_then(Value::as_bool) {
        s.arrow = a;
    }
    if let Some(b) = args.get("broad").and_then(Value::as_bool) {
        s.broad = b;
        if b {
            s.dash = Dash::Solid;
        }
    }
    if let Some(d) = args.get("deco").and_then(Value::as_str) {
        s.deco = match d {
            "none" => Deco::None,
            "teeth" => Deco::Teeth,
            "ticks" => Deco::Ticks,
            "peaks" => Deco::Peaks,
            "trees" => Deco::Trees,
            k => return Err(ApiError::BadRequest(format!("deco“{k}”应为 none、teeth、ticks、peaks 或 trees"))),
        };
    }
    if let Some(f) = args.get("flip").and_then(Value::as_bool) {
        s.deco_flip = f;
    }
    Ok(s)
}

fn add_line(d: &mut Document, name: &str, pts: Vec<LonLat>, route: Option<RouteStyle>, legend: &str, show_name: bool) -> LineId {
    let id = LineId(d.topo.alloc());
    d.rivers.insert(id, LineFeature { name: name.into(), pts, route, legend: legend.into(), show_name, hidden: false });
    id
}

/// The units directly under `e`.
fn children(d: &Document, e: EntityId) -> Vec<EntityId> {
    d.entities.iter().filter(|(_, x)| x.parent == Some(e)).map(|(id, _)| *id).collect()
}

/// Do one semantic edit on `d` (already set to the request's year and
/// layer): the answer and the line for the draft's log, or `None` when
/// `op` is not one of these.
pub(crate) fn edit(d: &mut Document, op: &str, args: &Value, ctx: &Context) -> Result<Option<(Value, String)>, ApiError> {
    let when = ctx.year.map_or("所有年份".to_string(), |y| format!("{y} 年起"));
    Ok(Some(match op {
        // a whole country taken by another: its provinces become the
        // taker's, its own land the taker's, and it ends (unless asked not to)
        "edit.annex" => {
            let (from, to) = (entity(d, args, "from")?, entity(d, args, "to")?);
            if from == to || d.top_ancestor(to) == from {
                return Err(ApiError::BadRequest("不能并入自己或自己的下级".into()));
            }
            let mut moved = 0usize;
            for child in children(d, from) {
                d.record_parent(child, Some(to)).map_err(ApiError::Failed)?;
                moved += 1;
            }
            let own: Vec<_> = d.faces_of(from);
            for f in &own {
                if d.topo.faces.get(f).is_some_and(|x| x.kind == FaceKind::Land) {
                    d.assign(*f, Some(to)).map_err(ApiError::Failed)?;
                }
            }
            let ends = args.get("end_from").and_then(Value::as_bool).unwrap_or(true);
            if ends {
                if let Some(y) = ctx.year {
                    let founded = d.entities[&from].founded;
                    if founded.is_none_or(|f| f < y) {
                        d.set_lifespan(from, founded, Some(y - 1)).map_err(ApiError::Failed)?;
                    }
                }
            }
            let names = (d.entities[&from].name.clone(), d.entities[&to].name.clone());
            (json!({"from": from.0, "to": to.0, "units_moved": moved, "faces_moved": own.len(), "from_ended": ends && ctx.year.is_some()}),
             format!("{when}，{} 并入 {}", names.0, names.1))
        }
        // part of a country breaks away as a new one: by its provinces, or
        // by an area as in edit.transfer
        "edit.secede" => {
            let from = entity(d, args, "from")?;
            let name = guard::name(args, "name")?;
            let new = d.add_entity(EntityKind::Country, &name);
            if let Some(c) = colour_arg(args, "color")? {
                d.entities.get_mut(&new).unwrap().color = c;
            }
            let mut km2 = 0.0;
            if let Some(units) = args.get("units").and_then(Value::as_array) {
                for u in units {
                    let u = entity(d, &json!({"u": u}), "u")?;
                    if d.entities[&u].parent != Some(from) {
                        return Err(ApiError::BadRequest(format!("{} 不是 {} 的下级", d.entities[&u].name, d.entities[&from].name)));
                    }
                    d.record_parent(u, Some(new)).map_err(ApiError::Failed)?;
                }
            } else {
                let ring = crate::edits::area(d, from, args)?;
                km2 = d.transfer_land(from, new, &ring).map_err(ApiError::Failed)?;
            }
            if let Some(y) = ctx.year {
                d.set_lifespan(new, Some(y), None).map_err(ApiError::Failed)?;
            }
            (json!({"entity": new.0, "name": name, "moved_km2": km2.round()}), format!("{when}，{name} 从 {} 独立", d.entities[&from].name))
        }
        "edit.set_capital" => {
            let e = entity(d, args, "entity")?;
            let city = if args.get("city").is_some() {
                let c = entity(d, args, "city")?;
                if d.entities[&c].kind != EntityKind::City {
                    return Err(ApiError::BadRequest("city 须为城市".into()));
                }
                c
            } else {
                let name = guard::name(args, "name")?;
                d.add_city(place(args)?, &name)
            };
            d.entities.get_mut(&e).unwrap().capital = Some(city);
            (json!({"entity": e.0, "capital": city.0}), format!("{} 的首都设为 {}", d.entities[&e].name, d.entities[&city].name))
        }
        "edit.add_symbol" => {
            let kind = symbol_kind(args.get("kind").and_then(Value::as_str).unwrap_or("site"))?;
            let mut s = MapSymbol::new(kind, place(args)?);
            s.name = guard::optional_text(args, "name", guard::NAME)?;
            s.legend = guard::optional_text(args, "legend", guard::NAME)?;
            s.name_place = name_place(args)?;
            if let Some(size) = f64_arg(args, "size") {
                s.size = size.clamp(2.0, 40.0) as f32;
            }
            if let Some(c) = colour_arg(args, "color")? {
                s.color = c;
            }
            if kind == SymbolKind::Glyph {
                s.glyph = guard::optional_text(args, "glyph", 4)?.chars().next().map_or("◆".into(), String::from);
            }
            // (shown from the request's year on, when one is given and asked)
            if args.get("from_year_only").and_then(Value::as_bool) == Some(true) {
                s.from = ctx.year;
            }
            let id = LineId(d.topo.alloc());
            let name = s.name.clone();
            d.symbols.insert(id, s);
            (json!({"symbol": id.0}), format!("符号“{name}”"))
        }
        // a campaign: each stage an arrow as wide as the force that moved
        // (Minard's way), each battle a mark and an event on the timeline
        "edit.campaign" => {
            let name = guard::name(args, "name")?;
            let stages = args.get("stages").and_then(Value::as_array).filter(|s| !s.is_empty()).ok_or_else(|| ApiError::BadRequest("stages 须为非空数组：[{points, strength}]".into()))?;
            if stages.len() > 200 {
                return Err(ApiError::BadRequest("一次最多 200 段".into()));
            }
            let base = RouteStyle { color: [196, 150, 96, 225], width: 12.0, dash: Dash::Solid, arrow: true, broad: true, hollow: false, deco: Deco::None, deco_flip: false };
            let style = route_style(args, base)?;
            let widest = f64_arg(args, "max_width").unwrap_or(28.0).clamp(4.0, 80.0);
            let strongest = stages.iter().filter_map(|s| f64_arg(s, "strength")).fold(0.0f64, f64::max);
            let mut lines = Vec::new();
            for (k, stage) in stages.iter().enumerate() {
                let pts = guard::points(stage, "points")?;
                if pts.len() < 2 {
                    return Err(ApiError::BadRequest(format!("第 {} 段至少需要两个点", k + 1)));
                }
                let mut st = route_style(stage, style)?;
                if let Some(force) = f64_arg(stage, "strength").filter(|_| strongest > 0.0) {
                    st.width = (3.0 + (widest - 3.0) * (force / strongest).clamp(0.0, 1.0)) as f32;
                }
                let label = guard::optional_text(stage, "name", guard::NAME)?;
                lines.push(add_line(d, &label, pts, Some(st), &name, false).0);
            }
            let mut marks = Vec::new();
            let mut events = Vec::new();
            for b in args.get("battles").and_then(Value::as_array).into_iter().flatten().take(200) {
                let title = guard::name(b, "name")?;
                let mut s = MapSymbol::new(SymbolKind::Battle, place(b)?);
                s.name = title.clone();
                s.legend = "战役".into();
                s.name_place = name_place(b)?;
                s.size = 8.0;
                let id = LineId(d.topo.alloc());
                d.symbols.insert(id, s);
                marks.push(id.0);
                if let Some(year) = b.get("year").and_then(Value::as_i64).map(|y| y as i32).or(ctx.year) {
                    let ev = d.add_event(&title, year, None);
                    let note = guard::optional_text(b, "note", guard::NOTE)?;
                    if !note.is_empty() {
                        if let Some(mut e) = d.event(ev).cloned() {
                            e.note = note;
                            d.update_event(e).map_err(ApiError::Failed)?;
                        }
                    }
                    events.push(ev);
                }
            }
            (json!({"routes": lines, "battles": marks, "events": events}), format!("战役“{name}”：{} 段行军、{} 场战斗", lines.len(), marks.len()))
        }
        "edit.auto_colour" => {
            let n = d.apply_auto_colours(&map_core::colouring::palette());
            (json!({"recoloured": n}), format!("自动配色：{n} 个单位换了颜色"))
        }
        "edit.set_theme" => {
            use map_core::theme::{ClassMethod, ThemeMode};
            let mode = args.get("mode").and_then(Value::as_str).unwrap_or("choropleth");
            match mode {
                "political" => d.theme.mode = ThemeMode::Political,
                "choropleth" => {
                    let key = guard::name(args, "field")?;
                    if key != map_core::doc::AREA_KEY && d.field_by_key(&key).is_none() {
                        return Err(ApiError::NotFound(format!("字段“{key}”不存在")));
                    }
                    d.theme.mode = ThemeMode::Choropleth;
                    d.theme.field_key = key;
                    d.theme.classes = args.get("classes").and_then(Value::as_u64).unwrap_or(5).clamp(2, 12) as u32;
                    d.theme.method = match args.get("method").and_then(Value::as_str).unwrap_or("quantile") {
                        "quantile" => ClassMethod::Quantile,
                        "equal" => ClassMethod::EqualInterval,
                        k => return Err(ApiError::BadRequest(format!("method“{k}”应为 quantile 或 equal"))),
                    };
                }
                k => return Err(ApiError::BadRequest(format!("mode“{k}”应为 political 或 choropleth"))),
            }
            (json!({"mode": mode}), format!("专题设置：{mode}"))
        }
        // a new world in an empty draft (the wizard's world)
        "edit.generate_world" => {
            if d.topo.faces.keys().any(|f| *f != BACKGROUND) || !d.entities.is_empty() {
                return Err(ApiError::BadRequest("只能在空白世界中生成新世界".into()));
            }
            let int = |k: &str, lo: u64, hi: u64, def: u64| args.get(k).and_then(Value::as_u64).unwrap_or(def).clamp(lo, hi) as usize;
            let style = match args.get("style").and_then(Value::as_str).unwrap_or("huaxia") {
                "huaxia" => map_core::names::NameStyle::Huaxia,
                "western" => map_core::names::NameStyle::Western,
                "nordic" => map_core::names::NameStyle::Nordic,
                "desert" => map_core::names::NameStyle::Desert,
                "eastern" => map_core::names::NameStyle::Eastern,
                "latin" => map_core::names::NameStyle::Latin,
                k => return Err(ApiError::BadRequest(format!("style“{k}”应为 huaxia、western、nordic、desert、eastern 或 latin"))),
            };
            let spec = map_core::worldgen::WorldSpec {
                name: guard::optional_text(args, "name", guard::NAME)?.trim().to_string().chars().take(guard::NAME).collect::<String>().if_empty("新世界"),
                radius_km: d.radius(),
                seed: args.get("seed").and_then(Value::as_u64).unwrap_or(1),
                land: f64_arg(args, "land").unwrap_or(0.32).clamp(0.1, 0.7),
                continents: int("continents", 1, 8, 3),
                roughness: f64_arg(args, "roughness").unwrap_or(0.5).clamp(0.0, 1.0),
                countries: int("countries", 0, 400, 24),
                style,
                rivers: int("rivers", 0, 200, 12),
                capitals: args.get("capitals").and_then(Value::as_bool).unwrap_or(true),
                history: None,
                erosion: f64_arg(args, "erosion").unwrap_or(0.75).clamp(0.0, 1.0),
            };
            let (world, rep) = map_core::worldgen::generate(&spec).map_err(ApiError::Failed)?;
            *d = world;
            (json!({"countries": rep.countries, "rivers": rep.rivers, "cities": rep.cities, "land": rep.land, "landmasses": rep.landmasses}),
             format!("生成新世界：{} 个国家、{} 条河流", rep.countries, rep.rivers))
        }
        "edit.delete" => {
            let e = entity(d, args, "entity")?;
            let x = &d.entities[&e];
            let has_land = !d.faces_of(e).is_empty() || !children(d, e).is_empty();
            if has_land && args.get("force").and_then(Value::as_bool) != Some(true) {
                return Err(ApiError::BadRequest(format!("{} 还有领土或下级；确认删除请加 force: true", x.name)));
            }
            let name = x.name.clone();
            d.delete_entity(e);
            (json!({"deleted": e.0}), format!("删除 {name}"))
        }
        _ => return Ok(None),
    }))
}

trait IfEmpty {
    fn if_empty(self, other: &str) -> String;
}

impl IfEmpty for String {
    fn if_empty(self, other: &str) -> String {
        if self.is_empty() { other.to_string() } else { self }
    }
}

/// The points of an edge, end to end.
fn edge_line(d: &Document, e: &map_core::topo::Edge) -> Vec<LonLat> {
    let mut v = Vec::with_capacity(e.pts.len() + 2);
    v.extend(d.topo.nodes.get(&e.a).map(|n| n.pos));
    v.extend(e.pts.iter().copied());
    v.extend(d.topo.nodes.get(&e.b).map(|n| n.pos));
    v
}

fn length_km(d: &Document, pts: &[LonLat]) -> f64 {
    pts.windows(2).map(|w| geom::geo_dist_deg(w[0], w[1])).sum::<f64>().to_radians() * d.radius()
}

/// A unit's neighbours in the request's year and layer, with the length of
/// border shared with each, and its coast: what a model needs to know which
/// way a unit can grow, or where a war would be fought.
pub fn neighbours(s: &Session, args: &Value, ctx: &Context) -> ApiResult {
    let d = s.view(ctx);
    let e = find_entity(&d, args)?;
    let level = |o: EntityId| -> EntityId {
        // a neighbour at the unit's own level: the ancestor of the owner
        // that sits beside it in the hierarchy
        let depth = d.ancestors(e).count();
        let chain: Vec<EntityId> = d.ancestors(o).collect();
        chain.iter().rev().nth(depth.saturating_sub(1)).copied().unwrap_or(o)
    };
    let mine: HashSet<_> = d.faces_of_tree(e).into_iter().collect();
    if mine.is_empty() {
        return Ok(json!({"entity": e.0, "name": d.entities[&e].name, "land": false, "neighbours": [], "coast_km": 0}));
    }
    let mut shared: BTreeMap<EntityId, f64> = BTreeMap::new();
    let (mut coast, mut unclaimed) = (0.0, 0.0);
    for edge in d.topo.edges.values() {
        let (l, r) = (mine.contains(&edge.left), mine.contains(&edge.right));
        if l == r {
            continue;
        }
        let other = if l { edge.right } else { edge.left };
        let km = length_km(&d, &edge_line(&d, edge));
        let water = other == BACKGROUND && d.background_kind() == FaceKind::Water || d.topo.faces.get(&other).is_some_and(|f| f.kind == FaceKind::Water);
        match d.owner.get(&other) {
            _ if water => coast += km,
            Some(o) => *shared.entry(level(*o)).or_default() += km,
            None => unclaimed += km,
        }
    }
    let mut list: Vec<(EntityId, f64)> = shared.into_iter().filter(|(o, _)| *o != e).collect();
    list.sort_by(|a, b| b.1.total_cmp(&a.1));
    let total: f64 = list.iter().map(|x| x.1).sum::<f64>() + coast + unclaimed;
    Ok(json!({
        "entity": e.0,
        "name": d.entities[&e].name,
        "land": true,
        "neighbours": list.iter().map(|(o, km)| json!({"id": o.0, "name": d.entities.get(o).map(|x| x.name.clone()), "border_km": km.round(), "share": ((km / total.max(1e-9)) * 1000.0).round() / 1000.0})).collect::<Vec<_>>(),
        "coast_km": coast.round(),
        "unclaimed_border_km": unclaimed.round(),
        "perimeter_km": total.round(),
    }))
}

/// A unit's land as simplified outlines (largest piece first), so a model
/// can see its shape and give areas for transfers that fit it.
pub fn outline(s: &Session, args: &Value, ctx: &Context) -> ApiResult {
    let d = s.view(ctx);
    let e = find_entity(&d, args)?;
    let budget = args.get("max_points").and_then(Value::as_u64).unwrap_or(160).clamp(8, 2000) as usize;
    let tree: HashSet<_> = d.faces_of_tree(e).into_iter().filter(|f| d.topo.faces.contains_key(f)).collect();
    let mut pieces = d.dissolve_faces(&tree);
    let r = d.radius();
    let area = |p: &map_core::doc::PlanarPolygon| geom::spherical_area(&p.outer, r).abs();
    pieces.sort_by(|a, b| area(b).total_cmp(&area(a)));
    let total: f64 = pieces.iter().map(area).sum();
    let mut out = Vec::new();
    let mut left = budget;
    for p in pieces.iter().take(24) {
        if left < 4 {
            break;
        }
        let share = area(p) / total.max(1e-9);
        let want = ((budget as f64 * share).round() as usize).clamp(4, left);
        // a tolerance found by halving until the outline fits its share
        let span = { let b = geom::bbox(&p.outer); (b[2] - b[0]).max(b[3] - b[1]) };
        let mut eps = span / 4.0;
        let mut keep = map_core::trace::simplify(&p.outer, eps);
        while keep.len() < want.min(p.outer.len()) && eps > span * 1e-5 {
            eps *= 0.5;
            let next = map_core::trace::simplify(&p.outer, eps);
            if next.len() > want {
                break;
            }
            keep = next;
        }
        left = left.saturating_sub(keep.len());
        let ring: Vec<Value> = keep.iter().map(|&i| json!([(p.outer[i][0] * 1000.0).round() / 1000.0, (p.outer[i][1] * 1000.0).round() / 1000.0])).collect();
        out.push(json!({"area_km2": area(p).round(), "outline": ring, "holes": p.holes.len()}));
    }
    let anchor = d.label_anchor(e).map(|(p, _)| json!([(p.lon * 1000.0).round() / 1000.0, (p.lat * 1000.0).round() / 1000.0]));
    Ok(json!({"entity": e.0, "name": d.entities[&e].name, "area_km2": total.round(), "pieces": pieces.len(), "outlines": out, "inside_point": anchor}))
}

/// The neighbours of every unit at once: the map's adjacency, for planning.
pub fn adjacency(s: &Session, ctx: &Context) -> ApiResult {
    let d = s.view(ctx);
    let tops: HashMap<_, _> = d.owner.iter().map(|(f, o)| (*f, d.top_ancestor(*o))).collect();
    let mut pairs: BTreeMap<(u64, u64), f64> = BTreeMap::new();
    for edge in d.topo.edges.values() {
        if let (Some(a), Some(b)) = (tops.get(&edge.left), tops.get(&edge.right)) {
            if a != b {
                let key = (a.0.min(b.0), a.0.max(b.0));
                *pairs.entry(key).or_default() += length_km(&d, &edge_line(&d, edge));
            }
        }
    }
    let name = |id: u64| d.entities.get(&EntityId(id)).map(|x| x.name.clone());
    Ok(json!({"pairs": pairs.iter().take(5000).map(|((a, b), km)| json!({"a": a, "a_name": name(*a), "b": b, "b_name": name(*b), "border_km": km.round()})).collect::<Vec<_>>(), "count": pairs.len()}))
}
