//! The higher-level edits and the geography a model plans them with: each
//! does one whole thing on the draft from a year, and the world opened is
//! never touched; what a request may ask for is bounded.

use map_api::Session;
use serde_json::{json, Value};

fn call(s: &mut Session, name: &str, args: Value) -> Value {
    let (text, err) = map_api::mcp::call(s, name, &args);
    assert!(!err, "{name}: {text}");
    serde_json::from_str(&text).unwrap()
}

fn fails(s: &mut Session, name: &str, args: Value) -> String {
    let (text, err) = map_api::mcp::call(s, name, &args);
    assert!(err, "{name} should fail: {text}");
    text
}

fn world() -> Session {
    Session::new(map_core::testworld::history_world(&Default::default()).0, "测试世界")
}

/// Two neighbours in 1800, the first with the most land.
fn pair(s: &mut Session) -> (u64, u64) {
    let list = call(s, "entities_list", json!({"kind": "country", "year": 1800}));
    let a = list["result"]["items"][0]["id"].as_u64().unwrap();
    let n = call(s, "entity_neighbours", json!({"id": a, "year": 1800}));
    let b = n["result"]["neighbours"][0]["id"].as_u64().expect("a neighbour");
    (a, b)
}

#[test]
fn neighbours_outlines_and_adjacency_agree() {
    let mut s = world();
    let (a, b) = pair(&mut s);
    let n = call(&mut s, "entity_neighbours", json!({"id": a, "year": 1800}))["result"].clone();
    assert!(n["perimeter_km"].as_f64().unwrap() > 0.0);
    let shares: f64 = n["neighbours"].as_array().unwrap().iter().map(|x| x["share"].as_f64().unwrap()).sum();
    assert!(shares <= 1.001, "{shares}");
    // the same border seen from the other side
    let back = call(&mut s, "entity_neighbours", json!({"id": b, "year": 1800}))["result"].clone();
    let there = back["neighbours"].as_array().unwrap().iter().find(|x| x["id"] == a).expect("a is b's neighbour too");
    assert!((there["border_km"].as_f64().unwrap() - n["neighbours"][0]["border_km"].as_f64().unwrap()).abs() <= 1.0);
    let adj = call(&mut s, "world_adjacency", json!({"year": 1800}))["result"].clone();
    assert!(adj["pairs"].as_array().unwrap().iter().any(|p| (p["a"] == a && p["b"] == b) || (p["a"] == b && p["b"] == a)));
    let o = call(&mut s, "entity_outline", json!({"id": a, "year": 1800, "max_points": 60}))["result"].clone();
    let points: usize = o["outlines"].as_array().unwrap().iter().map(|x| x["outline"].as_array().unwrap().len()).sum();
    assert!((4..=60).contains(&points), "{points}");
    assert!(o["inside_point"].is_array());
}

#[test]
fn an_annexation_and_a_secession_from_a_year() {
    let mut s = world();
    let original = s.original().clone();
    let (a, b) = pair(&mut s);
    let area = |s: &mut Session, id: u64, year: i32| call(s, "entity_get", json!({"id": id, "year": year}))["result"]["in_context_year"]["area_km2"].as_f64().unwrap_or(0.0);
    let (a0, b0) = (area(&mut s, a, 1800), area(&mut s, b, 1800));
    assert!(a0 > 0.0 && b0 > 0.0);
    call(&mut s, "edit_annex", json!({"from": a, "to": b, "year": 1800}));
    // from 1800 the taker holds both, the taken has ended; before, nothing changed
    assert!((area(&mut s, b, 1800) - (a0 + b0)).abs() < 1.0 + 1e-3 * (a0 + b0));
    let gone = call(&mut s, "entity_get", json!({"id": a, "year": 1800}))["result"]["in_context_year"].clone();
    assert_ne!(gone["presence"], "exists");
    assert!((area(&mut s, a, 1799) - area(&mut Session::new(original.clone(), "o"), a, 1799)).abs() < 1.0);
    // part of it breaks away again
    let mid = {
        let o = call(&mut s, "entity_outline", json!({"id": b, "year": 1850}))["result"].clone();
        o["inside_point"][0].as_f64().unwrap()
    };
    let r = call(&mut s, "edit_secede", json!({"from": b, "name": "东岸共和国", "east_of": mid, "year": 1850, "color": "#2a6f97"}));
    let new = r["result"]["result"]["entity"].as_u64().unwrap();
    assert!(r["result"]["result"]["moved_km2"].as_f64().unwrap() > 0.0);
    let got = call(&mut s, "entity_get", json!({"id": new, "year": 1850}))["result"]["in_context_year"].clone();
    assert_eq!(got["presence"], "exists");
    let before = call(&mut s, "entity_get", json!({"id": new, "year": 1849}))["result"]["in_context_year"].clone();
    assert_ne!(before["presence"], "exists");
    assert_eq!(s.original(), &original, "the world opened is untouched");
}

#[test]
fn a_campaign_with_arrows_as_wide_as_the_force_and_battles_on_the_timeline() {
    let mut s = Session::new(map_core::sample::demo_world(), "示例世界");
    let r = call(&mut s, "edit_campaign", json!({
        "name": "东征", "year": 1200, "max_width": 30,
        "stages": [
            {"points": [[0, 0], [5, 1], [10, 0]], "strength": 400},
            {"points": [[10, 0], [15, 2]], "strength": 100}
        ],
        "battles": [{"name": "河口之战", "lon": 10, "lat": 0, "note": "决定性的一战"}]
    }))["result"]["result"].clone();
    assert_eq!(r["routes"].as_array().unwrap().len(), 2);
    let routes: Vec<_> = s.doc().rivers.values().filter(|l| l.legend == "东征").collect();
    let widths: Vec<f32> = routes.iter().map(|l| l.route.unwrap().width).collect();
    assert!(widths.contains(&30.0), "{widths:?}");
    assert!(widths.iter().any(|w| *w < 10.0), "a quarter of the force, a narrow arrow: {widths:?}");
    assert!(routes.iter().all(|l| l.route.unwrap().broad));
    assert!(s.doc().symbols.values().any(|m| m.name == "河口之战" && m.kind == map_core::symbol::SymbolKind::Battle));
    assert!(s.doc().events.iter().any(|e| e.name == "河口之战" && e.year == 1200 && e.note == "决定性的一战"));
    // a front line with teeth, and a symbol
    call(&mut s, "edit_add_route", json!({"points": [[0, 5], [3, 6]], "deco": "teeth", "color": "#aa2026", "dash": "solid", "flip": true}));
    assert!(s.doc().rivers.values().any(|l| l.route.is_some_and(|r| r.deco == map_core::deco::Deco::Teeth && r.deco_flip)));
    call(&mut s, "edit_add_symbol", json!({"kind": "fort", "lon": 2, "lat": 3, "name": "北堡"}));
    assert!(s.doc().symbols.values().any(|m| m.name == "北堡"));
}

#[test]
fn a_new_world_only_in_a_blank_one() {
    let mut s = Session::from_arg("--blank").unwrap();
    let r = call(&mut s, "edit_generate_world", json!({"seed": 7, "countries": 12, "rivers": 4, "style": "western"}))["result"]["result"].clone();
    assert!(r["countries"].as_u64().unwrap() >= 6);
    assert!(s.doc().countries().len() >= 6);
    fails(&mut s, "edit_generate_world", json!({"seed": 8}));
    call(&mut s, "edit_auto_colour", json!({}));
    let c = s.doc().countries()[0];
    let name = s.doc().entities[&c].name.clone();
    call(&mut s, "edit_set_capital", json!({"entity": c.0, "name": "新都", "lon": 1.0, "lat": 1.0}));
    assert!(s.doc().entities[&c].capital.is_some());
    call(&mut s, "edit_set_theme", json!({"mode": "political"}));
    fails(&mut s, "edit_delete", json!({"entity": name}));
    call(&mut s, "edit_delete", json!({"entity": c.0, "force": true}));
    assert!(!s.doc().entities.contains_key(&c));
}

#[test]
fn what_a_request_may_ask_is_bounded() {
    let mut s = Session::new(map_core::sample::demo_world(), "示例世界");
    fails(&mut s, "edit_add_river", json!({"points": [[0, 0], [1e308, 0]]}));
    fails(&mut s, "edit_add_river", json!({"points": [[0, 0], [0, 95]]}));
    let many: Vec<Value> = (0..100_001).map(|i| json!([f64::from(i % 90), 0.0])).collect();
    fails(&mut s, "edit_add_route", json!({"points": many}));
    fails(&mut s, "edit_rename", json!({"entity": 1, "name": "名".repeat(500)}));
    fails(&mut s, "edit_add_symbol", json!({"kind": "dragon", "lon": 0, "lat": 0}));
    // files: only inside the server's folder, never over files it did not write
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let mut s = Session::new(map_core::sample::demo_world(), "示例世界").with_outputs(map_api::guard::Outputs::Within(dir.path().into()));
    call(&mut s, "edit_add_label", json!({"text": "北海", "lon": 0, "lat": 10}));
    call(&mut s, "draft_save", json!({"path": "draft.atlas"}));
    assert!(dir.path().join("draft.atlas").exists());
    call(&mut s, "draft_save", json!({"path": "draft.atlas"}));
    fails(&mut s, "draft_save", json!({"path": other.path().join("x.atlas").display().to_string()}));
    fails(&mut s, "draft_save", json!({"path": "../x.atlas"}));
    std::fs::write(dir.path().join("theirs.atlas"), b"keep").unwrap();
    fails(&mut s, "draft_save", json!({"path": "theirs.atlas"}));
    assert_eq!(std::fs::read(dir.path().join("theirs.atlas")).unwrap(), b"keep");
    let (text, err) = map_api::mcp::call(&mut s, "preview_render", &json!({"path": other.path().join("p.png").display().to_string()}));
    assert!(err, "{text}");
}

#[test]
fn outlines_are_natural_unless_asked_straight() {
    let mut s = Session::new(map_core::Document::new("新世界", 6371.0), "空白世界");
    call(&mut s, "edit_draw_land", json!({"polygon": [[0, 0], [20, 0], [20, 15], [0, 15]]}));
    let coast: Vec<_> = s.doc().topo.edges.values().cloned().collect();
    assert!(!coast.is_empty() && coast.iter().all(|e| e.smooth));
    assert!(coast.iter().map(|e| e.pts.len()).sum::<usize>() > 100, "detail below the shape given");
    call(&mut s, "edit_draw_land", json!({"polygon": [[40, 0], [50, 0], [50, 10], [40, 10]], "outline": "straight"}));
    assert!(s.doc().topo.edges.values().any(|e| !e.smooth && e.pts.len() < 8));
    fails(&mut s, "edit_draw_land", json!({"polygon": [[60, 0], [70, 0], [70, 10]], "outline": "wavy"}));
    call(&mut s, "edit_add_river", json!({"points": [[5, 5], [12, 8]], "name": "甲河"}));
    let (id, river) = s.doc().rivers.iter().next().map(|(id, r)| (*id, r.clone())).unwrap();
    assert!(s.doc().curves.contains_key(&id) && river.pts.len() > 20, "{}", river.pts.len());
}

#[test]
fn a_town_is_laid_out_in_an_outline_with_its_residents() {
    let mut s = Session::new(map_core::Document::new("新世界", 6371.0), "空白世界");
    call(&mut s, "edit_draw_land", json!({"polygon": [[0, 0], [1, 0], [1, 1], [0, 1]], "outline": "straight"}));
    call(&mut s, "edit_create", json!({"kind": "city", "name": "甲城", "lon": 0.5, "lat": 0.5}));
    // an old avenue the grid should follow, and a park
    call(&mut s, "edit_add_street", json!({"points": [[0.49, 0.49], [0.51, 0.505]], "class": "avenue", "name": "旧大道"}));
    call(&mut s, "edit_add_building", json!({"polygon": [[0.5101, 0.5101], [0.5103, 0.5101], [0.51031, 0.5102], [0.5101, 0.5102]], "levels": 3, "use": "temple"}));
    fails(&mut s, "edit_add_street", json!({"points": [[0.4, 0.4], [0.41, 0.41]], "class": "highway"}));
    // about 1.1 km across, around the city
    let r = call(&mut s, "edit_fill_town", json!({"polygon": [[0.495, 0.495], [0.505, 0.495], [0.505, 0.505], [0.495, 0.505]], "seed": 7}));
    let st = &r["result"]["result"]["stats"];
    assert!(st["buildings"].as_u64().unwrap() > 300 && st["residents"].as_f64().unwrap() > 1000.0, "{st}");
    assert_eq!(r["result"]["result"]["population"]["written"], true, "{r}");
    let d = s.doc();
    let city = d.entities.iter().find(|(_, e)| e.name == "甲城").map(|(id, _)| *id).unwrap();
    let f = d.field_by_key("population").unwrap();
    assert_eq!(d.raw_value(city, f).and_then(|v| v.as_num()), st["residents"].as_f64());
    // the old avenue stays; the temple outside the outline too
    assert!(d.urban().streets.values().any(|x| x.name == "旧大道"));
    assert!(d.urban().buildings.values().any(|b| b.usage == map_core::urban::Use::Temple));
    // a second fill only compares with the recorded number
    let again = call(&mut s, "edit_fill_town", json!({"polygon": [[0.495, 0.495], [0.505, 0.495], [0.505, 0.505], [0.495, 0.505]], "seed": 8, "levels": [8, 3]}));
    assert_eq!(again["result"]["result"]["population"]["written"], false);
    assert!(again["result"]["result"]["population"]["ratio"].as_f64().unwrap() > 1.0);
    let q = call(&mut s, "urban_stats", json!({"polygon": [[0.499, 0.499], [0.501, 0.499], [0.501, 0.501], [0.499, 0.501]]}));
    assert!(q["result"]["stats"]["buildings"].as_u64().unwrap() > 0);
    // too large an outline for buildings is refused
    fails(&mut s, "edit_fill_town", json!({"polygon": [[0, 0], [1, 0], [1, 1], [0, 1]]}));
    call(&mut s, "edit_remove_urban", json!({"polygon": [[0.4, 0.4], [0.6, 0.4], [0.6, 0.6], [0.4, 0.6]]}));
    assert!(s.doc().urban().is_empty());
}

#[test]
fn removing_city_items_in_a_year_keeps_the_years_before() {
    let mut s = Session::new(map_core::Document::new("新世界", 6371.0), "空白世界");
    call(&mut s, "edit_draw_land", json!({"polygon": [[0, 0], [1, 0], [1, 1], [0, 1]], "outline": "straight"}));
    let house = json!([[0.5101, 0.5101], [0.5103, 0.5101], [0.5103, 0.5102], [0.5101, 0.5102]]);
    call(&mut s, "edit_add_building", json!({"polygon": house, "year": 1700}));
    call(&mut s, "edit_add_building", json!({"polygon": [[0.5201, 0.5101], [0.5203, 0.5101], [0.5203, 0.5102], [0.5201, 0.5102]], "year": 1850}));
    let count = |s: &mut Session, year: i32| call(s, "urban_stats", json!({"year": year}))["result"]["stats"]["buildings"].as_u64().unwrap();
    assert_eq!((count(&mut s, 1750), count(&mut s, 1800), count(&mut s, 1900)), (1, 1, 2));
    // taken away in 1800: the house stands until 1799, the one planned for 1850 is gone
    let r = call(&mut s, "edit_remove_urban", json!({"polygon": [[0.4, 0.4], [0.6, 0.4], [0.6, 0.6], [0.4, 0.6]], "year": 1800}));
    assert_eq!(r["result"]["result"]["removed"], 2, "{r}");
    assert_eq!((count(&mut s, 1750), count(&mut s, 1800), count(&mut s, 1900)), (1, 0, 0));
    // a new town laid over it in 1800: the house still stands in 1750
    call(&mut s, "edit_fill_town", json!({"polygon": [[0.505, 0.505], [0.515, 0.505], [0.515, 0.515], [0.505, 0.515]], "seed": 3, "year": 1800}));
    assert_eq!(count(&mut s, 1750), 1);
    assert!(count(&mut s, 1800) > 50);
    // and so after saving and reading back
    let back = map_io::project::from_bytes(&map_io::project::to_bytes(s.doc()).unwrap()).unwrap();
    let years = |y: i32| back.urban().buildings.values().filter(|b| map_core::symbol::in_years(b.from, b.until, Some(y))).count();
    assert_eq!(years(1750), 1);
    assert_eq!(years(1800) as u64, count(&mut s, 1800));
}

#[test]
fn a_circled_area_is_recognised_and_filled_with_its_figures() {
    let mut s = Session::new(map_core::Document::new("新世界", 6371.0), "空白世界");
    call(&mut s, "edit_draw_land", json!({"polygon": [[0, 0], [4, 0], [4, 4], [0, 4]], "outline": "straight"}));
    // in the sea: islands first
    let q = call(&mut s, "area_survey", json!({"polygon": [[6, 0], [9, 0], [9, 3], [6, 3]]}));
    assert_eq!(q["result"]["suggestions"][0], "islands", "{q}");
    assert!(q["result"]["land_share"].as_f64().unwrap() < 0.01);
    let r = call(&mut s, "edit_fill_area", json!({"polygon": [[6, 0], [9, 0], [9, 3], [6, 3]], "seed": 3}));
    assert_eq!(r["result"]["result"]["kind"], "islands");
    assert!(r["result"]["result"]["land_added_km2"].as_f64().unwrap() > 1000.0, "{r}");
    // on the land: settlements with people and roads, the figures in the population field
    let r = call(&mut s, "edit_fill_area", json!({"polygon": [[0.5, 0.5], [3.5, 0.5], [3.5, 3.5], [0.5, 3.5]], "spacing_km": 60, "seed": 5}));
    let res = &r["result"]["result"];
    assert_eq!(res["kind"], "settlements");
    let cities = res["cities"].as_array().unwrap();
    assert!(cities.len() >= 5 && res["roads"].as_u64().unwrap() >= cities.len() as u64 - 1, "{res}");
    let d = s.doc();
    let f = d.field_by_key("population").unwrap();
    for c in cities {
        let id = map_core::EntityId(c["id"].as_u64().unwrap());
        assert_eq!(d.raw_value(id, f).and_then(|v| v.as_num()), c["population"].as_f64());
    }
    // a kind that does not fit is refused, and the draft is unchanged by it
    let n = d.entities.len();
    fails(&mut s, "edit_fill_area", json!({"polygon": [[6.2, 3.5], [6.4, 3.5], [6.4, 3.7], [6.2, 3.7]], "kind": "lake"}));
    fails(&mut s, "edit_fill_area", json!({"polygon": [[0, 0], [1, 0], [1, 1], [0, 1]], "kind": "volcano"}));
    assert_eq!(s.doc().entities.len(), n);
}
