//! City plans through the interface: streets with widths in metres,
//! buildings, plots, a town laid out inside an outline (with the residents
//! it houses written to a city inside it), and the plan's figures.

use crate::{guard, ApiError, Context, Session};
use map_core::doc::{Document, EntityKind, FieldKind, Value as FieldValue};
use map_core::geom::{self, LonLat};
use map_core::urban::{self, Building, Detail, FillSpec, Plane, Plot, PlotKind, Street, StreetClass, Use};
use serde_json::{json, Value};

fn street_class(args: &Value) -> Result<StreetClass, ApiError> {
    Ok(match args.get("class").and_then(Value::as_str).unwrap_or("street") {
        "avenue" => StreetClass::Avenue,
        "street" => StreetClass::Street,
        "lane" => StreetClass::Lane,
        "path" => StreetClass::Path,
        k => return Err(ApiError::BadRequest(format!("class“{k}”应为 avenue、street、lane 或 path"))),
    })
}

fn usage(args: &Value) -> Result<Use, ApiError> {
    Ok(match args.get("use").and_then(Value::as_str).unwrap_or("housing") {
        "housing" => Use::Housing,
        "shops" => Use::Shops,
        "works" => Use::Works,
        "public" => Use::Public,
        "temple" => Use::Temple,
        "fort" => Use::Fort,
        k => return Err(ApiError::BadRequest(format!("use“{k}”应为 housing、shops、works、public、temple 或 fort"))),
    })
}

fn plot_kind(args: &Value) -> Result<PlotKind, ApiError> {
    Ok(match args.get("kind").and_then(Value::as_str).unwrap_or("park") {
        "block" => PlotKind::Block,
        "park" => PlotKind::Park,
        "square" => PlotKind::Square,
        "water" => PlotKind::Water,
        "field" => PlotKind::Field,
        "cemetery" => PlotKind::Cemetery,
        "yard" => PlotKind::Yard,
        "town" => PlotKind::Town,
        k => return Err(ApiError::BadRequest(format!("kind“{k}”应为 block、park、square、water、field、cemetery、yard 或 town"))),
    })
}

fn num(args: &Value, k: &str, lo: f64, hi: f64) -> Result<Option<f64>, ApiError> {
    match args.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().filter(|x| x.is_finite() && (lo..=hi).contains(x)).map(Some).ok_or_else(|| ApiError::BadRequest(format!("{k} 应为 {lo}–{hi} 之间的数"))),
    }
}

fn pair(args: &Value, k: &str, lo: f64, hi: f64) -> Result<Option<[f64; 2]>, ApiError> {
    match args.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(a)) if a.len() == 2 => {
            let v: Vec<f64> = a.iter().filter_map(Value::as_f64).filter(|x| x.is_finite() && (lo..=hi).contains(x)).collect();
            if v.len() == 2 { Ok(Some([v[0], v[1]])) } else { Err(ApiError::BadRequest(format!("{k} 的两个数应在 {lo}–{hi} 之间"))) }
        }
        _ => Err(ApiError::BadRequest(format!("{k} 应为两个数的数组"))),
    }
}

/// A fill's settings from a request (defaults for what is not given).
pub(crate) fn fill_spec(args: &Value) -> Result<FillSpec, ApiError> {
    let mut spec = FillSpec::default();
    if let Some(b) = pair(args, "block", 30.0, 1000.0)? {
        spec.block = b;
    }
    if let Some(l) = pair(args, "lot", 4.0, 200.0)? {
        spec.lot = l;
    }
    if let Some(l) = pair(args, "levels", 1.0, 200.0)? {
        spec.levels = [l[0].round() as u8, l[1].round() as u8];
    }
    if let Some(x) = num(args, "avenue_every", 0.0, 20.0)? {
        spec.avenue_every = x as u32;
    }
    if let Some(x) = num(args, "organic", 0.0, 1.0)? {
        spec.organic = x;
    }
    if let Some(x) = num(args, "setback", 0.0, 30.0)? {
        spec.setback = x;
    }
    if let Some(x) = num(args, "parks", 0.0, 0.5)? {
        spec.parks = x;
    }
    spec.angle = num(args, "angle", -180.0, 180.0)?;
    spec.detail = match args.get("detail").and_then(Value::as_str).unwrap_or("buildings") {
        "streets" => Detail::Streets,
        "blocks" => Detail::Blocks,
        "buildings" => Detail::Buildings,
        k => return Err(ApiError::BadRequest(format!("detail“{k}”应为 streets、blocks 或 buildings"))),
    };
    if let Some(s) = args.get("seed").and_then(Value::as_u64) {
        spec.seed = s;
    }
    Ok(spec)
}

fn stats_json(st: &urban::UrbanStats) -> Value {
    json!({
        "streets": st.streets, "street_km": (st.street_m / 100.0).round() / 10.0, "blocks": st.blocks, "open_spaces": st.open,
        "buildings": st.buildings, "footprint_m2": st.footprint_m2.round(), "floor_m2": st.floor_m2.round(),
        "residents": st.people.round(), "jobs": st.jobs.round(),
        "assumptions": {"floor_m2_per_resident": urban::FLOOR_PER_PERSON, "floor_m2_per_job": urban::FLOOR_PER_JOB}
    })
}

/// The cities whose point lies inside `ring` and exist in the draft's year.
fn cities_inside(d: &Document, ring: &[LonLat]) -> Vec<map_core::EntityId> {
    let pl = Plane::around(ring, d.radius());
    let outline: Vec<[f64; 2]> = ring.iter().map(|p| pl.to_m(*p)).collect();
    d.entities.iter().filter(|(id, e)| e.kind == EntityKind::City && d.exists_in(**id, d.year)).filter_map(|(id, e)| {
        let p = e.pos?;
        geom::point_in_poly(pl.to_m(p), &outline).then_some(*id)
    }).collect()
}

/// Writes a town's residents to a city's `population` field (made when
/// missing), unless it already has a value in that year; returns what was
/// done and the value there was.
pub(crate) fn record_people(d: &mut Document, city: map_core::EntityId, people: f64, year: Option<i32>) -> Value {
    let field = match d.field_by_key("population") {
        Some(f) => f,
        None => match d.add_field("population", "人口", FieldKind::Number, None) {
            Ok(f) => f,
            Err(e) => return json!({"written": false, "reason": e}),
        },
    };
    let had = d.raw_value(city, field).and_then(|v| v.as_num());
    match had {
        Some(v) => json!({"written": false, "city": city.0, "recorded": v, "ratio": if v > 0.0 { (people / v * 100.0).round() / 100.0 } else { 0.0 }}),
        None => {
            d.set_value(city, field, year, Some(FieldValue::Num(people.round())));
            json!({"written": true, "city": city.0, "population": people.round()})
        }
    }
}

/// The edits on a city plan; `None` for any other operation.
pub(crate) fn edit(d: &mut Document, op: &str, args: &Value, ctx: &Context) -> Result<Option<(Value, String)>, ApiError> {
    let when = ctx.year.map_or("所有年份".to_string(), |y| format!("{y} 年起"));
    let r = d.radius();
    Ok(Some(match op {
        "edit.add_street" => {
            let pts = guard::points(args, "points")?;
            if pts.len() < 2 {
                return Err(ApiError::BadRequest("街道至少需要两个点".into()));
            }
            let class = street_class(args)?;
            let width = num(args, "width", 1.0, 200.0)?.unwrap_or(class.width());
            let name = guard::optional_text(args, "name", guard::NAME)?;
            let s = Street { name: name.clone(), width, from: ctx.year, ..Street::new(pts, class) };
            let id = d.urban_mut().add_street(s);
            (json!({"street": id, "width_m": width}), format!("{when}，街道“{name}”（宽 {width} m）"))
        }
        "edit.add_building" => {
            let ring = guard::points(args, "polygon")?;
            if ring.len() < 3 {
                return Err(ApiError::BadRequest("建筑轮廓至少需要三个点".into()));
            }
            let square = args.get("square").and_then(Value::as_bool).unwrap_or(true);
            let ring = if square { urban::square_up(&ring, r) } else { ring };
            let levels = num(args, "levels", 1.0, 200.0)?.unwrap_or(2.0).round() as u8;
            let name = guard::optional_text(args, "name", guard::NAME)?;
            let b = Building { name: name.clone(), from: ctx.year, ..Building::new(ring, levels, usage(args)?) };
            let id = d.urban_mut().add_building(b);
            (json!({"building": id, "levels": levels}), format!("{when}，建筑“{name}”（{levels} 层）"))
        }
        "edit.add_plot" => {
            let ring = guard::points(args, "polygon")?;
            if ring.len() < 3 {
                return Err(ApiError::BadRequest("地块轮廓至少需要三个点".into()));
            }
            let kind = plot_kind(args)?;
            let name = guard::optional_text(args, "name", guard::NAME)?;
            let id = d.urban_mut().add_plot(Plot { name: name.clone(), from: ctx.year, ..Plot::new(ring, kind) });
            (json!({"plot": id}), format!("{when}，{}“{name}”", kind.name()))
        }
        "edit.fill_town" => {
            let ring = guard::points(args, "polygon")?;
            let spec = fill_spec(args)?;
            let replace = args.get("replace").and_then(Value::as_bool).unwrap_or(true);
            let mut existing = d.urban().clone();
            if replace {
                existing.clear_inside(&ring, r, true);
            }
            let fill = urban::fill(&ring, r, &spec, Some(&existing)).map_err(ApiError::BadRequest)?;
            let st = fill.stats;
            let removed = if replace { d.urban_mut().clear_inside(&ring, r, true) } else { 0 };
            d.apply_fill(fill);
            // the residents, as the population of the one city inside
            let cities = cities_inside(d, &ring);
            let population = match cities.as_slice() {
                [c] if spec.detail == Detail::Buildings => record_people(d, *c, st.people, ctx.year),
                [] => json!({"written": false, "reason": "范围内没有城市"}),
                _ if spec.detail != Detail::Buildings => json!({"written": false, "reason": "没有生成建筑"}),
                many => json!({"written": false, "reason": format!("范围内有 {} 个城市", many.len())}),
            };
            (json!({"stats": stats_json(&st), "removed": removed, "population": population}),
                format!("{when}，生成街区：{} 条街道、{} 个街区、{} 栋建筑，约 {:.0} 人", st.streets, st.blocks, st.buildings, st.people))
        }
        "edit.remove_urban" => {
            let ring = guard::points(args, "polygon")?;
            let keep = args.get("keep_streets").and_then(Value::as_bool).unwrap_or(false);
            let n = d.urban_mut().clear_inside(&ring, r, keep);
            (json!({"removed": n}), format!("移除 {n} 个城市要素"))
        }
        _ => return Ok(None),
    }))
}

/// `urban.stats`: the figures of the plan in the request's year, or of the
/// part inside `polygon`.
pub(crate) fn stats(s: &Session, args: &Value, ctx: &Context) -> crate::ApiResult {
    let d = s.doc();
    let r = d.radius();
    let plan = match args.get("polygon") {
        Some(_) => {
            let ring = guard::points(args, "polygon")?;
            let mut inside = d.urban().clone();
            let mut outside = inside.clone();
            outside.clear_inside(&ring, r, false);
            // what is inside: everything less what is left outside
            for id in outside.streets.keys() {
                inside.streets.remove(id);
            }
            for id in outside.plots.keys() {
                inside.plots.remove(id);
            }
            for id in outside.buildings.keys() {
                inside.buildings.remove(id);
            }
            inside
        }
        None => d.urban().clone(),
    };
    Ok(json!({"year": ctx.year, "stats": stats_json(&plan.stats(r, ctx.year)), "items": plan.len()}))
}
