//! A circled area through the interface: what it holds and what would suit
//! it (`area.survey`), and a fill of the kind asked for, or the best one,
//! with the figures that go with it (`edit.fill_area`).

use crate::{guard, ApiError, Context, Session};
use map_core::doc::Document;
use map_core::lasso::{self, Kind, Spec, Survey};
use serde_json::{json, Value};

fn kind_arg(args: &Value) -> Result<Option<Kind>, ApiError> {
    match args.get("kind").and_then(Value::as_str) {
        None => Ok(None),
        Some(k) => Kind::from_key(k).map(Some).ok_or_else(|| ApiError::BadRequest(format!("kind“{k}”应为 town、islands、settlements、lake 或 wilds"))),
    }
}

fn num(args: &Value, k: &str, lo: f64, hi: f64) -> Result<Option<f64>, ApiError> {
    match args.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().filter(|x| x.is_finite() && (lo..=hi).contains(x)).map(Some).ok_or_else(|| ApiError::BadRequest(format!("{k} 应为 {lo}–{hi} 之间的数"))),
    }
}

fn survey_json(d: &Document, sv: &Survey) -> Value {
    let name = |id: map_core::EntityId| d.entities.get(&id).map(|e| e.name.clone());
    json!({
        "area_km2": sv.area_km2.round(),
        "land_share": (sv.land * 1000.0).round() / 1000.0,
        "coast": sv.coast,
        "owners": sv.owners.iter().map(|(o, s)| json!({"id": o.map(|x| x.0), "name": o.and_then(name), "share": (s * 1000.0).round() / 1000.0})).collect::<Vec<_>>(),
        "cities": sv.cities.iter().map(|c| json!({"id": c.0, "name": name(*c)})).collect::<Vec<_>>(),
        "rivers": sv.rivers,
        "urban_items": sv.urban,
        "height_m": sv.height.map(|h| json!({"mean": h[0].round(), "max": h[1].round()})),
        "suggestions": sv.suggestions.iter().map(|k| k.key()).collect::<Vec<_>>(),
    })
}

/// `area.survey`: what an outline holds in the request's year and layer.
pub(crate) fn survey(s: &Session, args: &Value, ctx: &Context) -> crate::ApiResult {
    let ring = guard::points(args, "polygon")?;
    let d = s.view(ctx);
    let sv = lasso::survey(&d, &ring).map_err(ApiError::BadRequest)?;
    Ok(survey_json(&d, &sv))
}

/// `edit.fill_area`; `None` for any other operation.
pub(crate) fn edit(d: &mut Document, op: &str, args: &Value, _ctx: &Context) -> Result<Option<(Value, String)>, ApiError> {
    if op != "edit.fill_area" {
        return Ok(None);
    }
    let ring = guard::points(args, "polygon")?;
    let sv = lasso::survey(d, &ring).map_err(ApiError::BadRequest)?;
    let kind = match kind_arg(args)? {
        Some(k) => k,
        None => *sv.suggestions.first().ok_or_else(|| ApiError::BadRequest("这个范围没有合适的生成方式".into()))?,
    };
    let mut spec = Spec { kind, town: crate::urban::fill_spec(args)?, ..Spec::default() };
    if let Some(s) = args.get("seed").and_then(Value::as_u64) {
        spec.seed = s;
    }
    if let Some(x) = num(args, "density", 0.1, 2000.0)? {
        spec.density = x;
    }
    if let Some(x) = num(args, "urban_share", 0.0, 1.0)? {
        spec.urban_share = x;
    }
    if let Some(x) = num(args, "spacing_km", 2.0, 500.0)? {
        spec.spacing_km = x;
    }
    if let Some(x) = args.get("roads").and_then(Value::as_bool) {
        spec.roads = x;
    }
    let out = lasso::generate(d, &ring, &spec).map_err(ApiError::BadRequest)?;
    let rep = &out.report;
    let result = json!({
        "kind": kind.key(),
        "survey": survey_json(d, &sv),
        "land_added_km2": rep.land_added_km2.round(),
        "water_added_km2": rep.water_added_km2.round(),
        "islands": rep.islands,
        "cities": rep.cities.iter().map(|c| json!({"id": c.id.0, "name": c.name, "population": c.population, "new": c.new, "written": c.written, "recorded": c.recorded})).collect::<Vec<_>>(),
        "roads": rep.roads,
        "road_km": rep.road_km.round(),
        "town": rep.town.map(|st| json!({"streets": st.streets, "blocks": st.blocks, "buildings": st.buildings, "floor_m2": st.floor_m2.round(), "residents": st.people.round(), "jobs": st.jobs.round()})),
        "people": rep.people.round(),
        "area_name": rep.area_name,
        "notes": rep.notes,
    });
    let note = format!("圈选生成{}：{}", kind.name(), rep.summary());
    *d = out.doc;
    Ok(Some((result, note)))
}
