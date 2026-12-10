//! Whether a world holds together: rules of thumb from geography,
//! demography and economics checked against the map and its figures. A
//! finding says what was found, what is usual on Earth and why; none is an
//! error, since a world may be strange on purpose, and each can be read as
//! a question for the story (where does this desert city get its water?).
//!
//! The rules are fixed and explainable; no learned model is involved (see
//! `docs/RL_EVALUATION.md` on when one would be worth it).

use crate::climate::{self, koppen, Field, Period};
use crate::doc::{Document, EntityId, EntityKind, POLITICAL};
use crate::topo::FaceKind;
use crate::LonLat;
use serde::Serialize;
use std::collections::HashMap;

/// How much a finding matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Severity {
    /// Unusual on Earth, worth a sentence in the story.
    Note,
    /// Hard to believe without a reason.
    Doubt,
    /// The figures contradict each other or the map.
    Conflict,
}

impl Severity {
    pub fn key(self) -> &'static str {
        match self {
            Severity::Note => "note",
            Severity::Doubt => "doubt",
            Severity::Conflict => "conflict",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Severity::Note => "提示",
            Severity::Doubt => "存疑",
            Severity::Conflict => "矛盾",
        }
    }
}

/// What a finding is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum Topic {
    Place,
    People,
    Economy,
    Climate,
}

impl Topic {
    pub fn key(self) -> &'static str {
        match self {
            Topic::Place => "place",
            Topic::People => "people",
            Topic::Economy => "economy",
            Topic::Climate => "climate",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Topic::Place => "位置",
            Topic::People => "人口",
            Topic::Economy => "经济",
            Topic::Climate => "气候",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    pub severity: Severity,
    pub topic: Topic,
    /// A short stable key for the rule, e.g. `city_in_water`.
    pub rule: &'static str,
    /// The country or city it is about.
    pub subject: Option<EntityId>,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub countries: usize,
    pub cities: usize,
    /// Countries and cities with a population figure.
    pub populated: usize,
    /// Countries with an economic output figure.
    pub with_gdp: usize,
    /// Whether a climate was there to check against.
    pub climate: bool,
}

impl Report {
    /// One line: how many findings of each kind.
    pub fn summary(&self) -> String {
        let count = |s: Severity| self.findings.iter().filter(|f| f.severity == s).count();
        if self.findings.is_empty() {
            return format!("检查了 {} 个国家、{} 座城市，没有发现问题", self.countries, self.cities);
        }
        format!(
            "检查了 {} 个国家、{} 座城市：矛盾 {}，存疑 {}，提示 {}",
            self.countries,
            self.cities,
            count(Severity::Conflict),
            count(Severity::Doubt),
            count(Severity::Note)
        )
    }
}

/// Field keys read as population and as economic output (the first found).
pub const POPULATION_KEYS: [&str; 3] = ["population", "pop", "人口"];
pub const GDP_KEYS: [&str; 2] = ["gdp", "GDP"];

/// Denser than any country of more than 5000 km² on Earth (Bangladesh, the
/// densest large one, has about 1300 people a km²; UN World Population
/// Prospects).
const DENSEST: f64 = 1500.0;
/// City size distributions: the exponent q of rank–size, size ∝ rank^−q,
/// lies between about 0.7 and 1.5 for most countries (Zipf 1949; Soo 2005).
const RANK_SIZE: (f64, f64) = (0.6, 1.6);
/// Output per person beyond this factor of the world's median is rare
/// (on Earth the richest and poorest countries lie within about twenty
/// times the median either way).
const OUTPUT_SPREAD: f64 = 40.0;

/// Checks `doc` in its selected year. States are those of the political
/// layer, whichever layer is being worked on: the units of a culture or
/// religion layer are not states, and the rules here (capitals, output per
/// person) are about states.
pub fn check(doc: &Document) -> Report {
    let mut r = Report::default();
    let year = doc.year;
    let areas = doc.areas_by_entity();
    let number = |e: EntityId, keys: &[&str]| -> Option<f64> { keys.iter().find_map(|k| doc.num_value(e, k, &areas)) };
    let alive = |kind: EntityKind| -> Vec<EntityId> {
        // the political layer's countries; cities wherever they are
        let mut v: Vec<EntityId> = doc
            .entities
            .iter()
            .filter(|(_, x)| x.kind == kind && x.exists_in(year) && (kind == EntityKind::City || x.layer == POLITICAL))
            .map(|(id, _)| *id)
            .collect();
        v.sort();
        v
    };
    let countries = alive(EntityKind::Country);
    let cities = alive(EntityKind::City);
    r.countries = countries.len();
    r.cities = cities.len();
    let name = |e: EntityId| doc.entities.get(&e).map_or_else(String::new, |x| x.name.clone());
    let country_of = |e: EntityId| doc.ancestors(e).find(|a| doc.entities.get(a).is_some_and(|x| x.kind == EntityKind::Country));
    // what is at a place: land or water, and whose
    let at = |p: LonLat| -> (bool, Option<EntityId>) {
        let f = doc.topo.face_at(p);
        let land = doc.topo.faces.get(&f).is_some_and(|x| x.kind == FaceKind::Land);
        (land, doc.owner_at_in(POLITICAL, f, year).and_then(country_of))
    };
    let mut found: Vec<Finding> = Vec::new();
    let mut push = |severity, topic, rule, subject, text: String| found.push(Finding { severity, topic, rule, subject, text });

    // places
    let mut city_country: HashMap<EntityId, Option<EntityId>> = HashMap::new();
    for &c in &cities {
        let Some(p) = doc.entities[&c].pos else { continue };
        let (land, owner) = at(p);
        city_country.insert(c, owner);
        if !land {
            push(Severity::Conflict, Topic::Place, "city_in_water", Some(c), format!("城市“{}”在水面上", name(c)));
            continue;
        }
        if let Some(home) = country_of(c).filter(|h| Some(*h) != owner) {
            push(
                Severity::Doubt,
                Topic::Place,
                "city_outside_country",
                Some(c),
                format!("城市“{}”属于“{}”，却在{}的土地上", name(c), name(home), owner.map_or("无主".to_string(), |o| format!("“{}”", name(o)))),
            );
        }
    }
    for &e in &countries {
        let x = &doc.entities[&e];
        let inside: Vec<EntityId> = cities.iter().copied().filter(|c| city_country.get(c) == Some(&Some(e))).collect();
        match x.capital {
            Some(cap) if doc.entities.get(&cap).is_some_and(|c| c.exists_in(year)) => {
                if city_country.get(&cap).is_some_and(|o| *o != Some(e)) {
                    push(Severity::Doubt, Topic::Place, "capital_outside", Some(e), format!("“{}”的首都“{}”不在本国土地上（流亡政府或飞地时如此）", x.name, name(cap)));
                }
            }
            _ if !inside.is_empty() => {
                push(Severity::Note, Topic::Place, "no_capital", Some(e), format!("“{}”有 {} 座城市，但没有指定首都", x.name, inside.len()));
            }
            _ => {}
        }
    }

    // people
    let mut per_head: Vec<(EntityId, f64)> = Vec::new();
    for &e in countries.iter().chain(&cities) {
        for (keys, what) in [(&POPULATION_KEYS[..], "人口"), (&GDP_KEYS[..], "经济总量")] {
            if number(e, keys).is_some_and(|v| v < 0.0) {
                push(Severity::Conflict, Topic::People, "negative", Some(e), format!("“{}”的{what}是负数", name(e)));
            }
        }
    }
    r.populated = countries.iter().chain(&cities).filter(|e| number(**e, &POPULATION_KEYS).is_some()).count();
    for &e in &countries {
        let x = &doc.entities[&e];
        let area = areas.get(&e).copied().unwrap_or(0.0);
        let people = number(e, &POPULATION_KEYS).filter(|p| *p > 0.0);
        let mut sizes: Vec<f64> = cities.iter().filter(|c| city_country.get(c) == Some(&Some(e))).filter_map(|c| number(*c, &POPULATION_KEYS)).filter(|p| *p > 0.0).collect();
        sizes.sort_by(|a, b| b.total_cmp(a));
        let in_cities: f64 = sizes.iter().sum();
        if let Some(people) = people {
            if in_cities > people * 1.0001 {
                push(Severity::Conflict, Topic::People, "cities_exceed_country", Some(e), format!("“{}”的城市共有 {} 人，多于全国人口 {}", x.name, round(in_cities), round(people)));
            } else if in_cities > 0.9 * people && area > 1000.0 {
                push(Severity::Doubt, Topic::People, "urban_share", Some(e), format!("“{}”九成以上的人住在已记录的城市里（{:.0}%）；城邦以外，城市化最高的国家也有一些乡村人口", x.name, 100.0 * in_cities / people));
            }
            if area > 5000.0 && people / area > DENSEST {
                push(Severity::Doubt, Topic::People, "density", Some(e), format!("“{}”每平方千米 {:.0} 人，地球上面积超过 5000 km² 的国家最稠密的约 1300 人", x.name, people / area));
            }
            if let Some(gdp) = number(e, &GDP_KEYS).filter(|g| *g > 0.0) {
                per_head.push((e, gdp / people));
            }
        }
        if sizes.len() >= 6 {
            let q = rank_size(&sizes);
            if q < RANK_SIZE.0 || q > RANK_SIZE.1 {
                let shape = if q < RANK_SIZE.0 { "城市大小过于接近" } else { "最大的城市远超其余" };
                push(
                    Severity::Note,
                    Topic::People,
                    "rank_size",
                    Some(e),
                    format!("“{}”{shape}：位序—规模指数 {q:.2}，各国实测多在 0.7–1.5（第二大城市约为最大的一半，即指数 1）", x.name),
                );
            }
        }
    }

    // economy: output per person against the rest of the world (the unit
    // of the figures does not matter)
    r.with_gdp = countries.iter().filter(|e| number(**e, &GDP_KEYS).is_some()).count();
    if per_head.len() >= 4 {
        let mut v: Vec<f64> = per_head.iter().map(|p| p.1).collect();
        v.sort_by(f64::total_cmp);
        let median = v[v.len() / 2];
        for (e, x) in &per_head {
            let ratio = x / median;
            if !(1.0 / OUTPUT_SPREAD..=OUTPUT_SPREAD).contains(&ratio) {
                let (more, factor) = if ratio > 1.0 { ("高", ratio) } else { ("低", 1.0 / ratio) };
                push(Severity::Note, Topic::Economy, "output_per_head", Some(*e), format!("“{}”的人均经济总量比各国中位数{more} {factor:.0} 倍；地球上最富与最穷的国家离中位数都在二十倍左右以内", name(*e)));
            }
        }
    }

    // climate: where people live against what the land allows
    if let Some(s) = doc.climate.as_ref().and_then(|c| c.shown()) {
        r.climate = true;
        let class = |p: LonLat| koppen::CODES[s.value(climate::index(p), Field::Koppen, Period::Annual).round().clamp(0.0, 29.0) as usize];
        for &c in &cities {
            let (Some(p), Some(people)) = (doc.entities[&c].pos, number(c, &POPULATION_KEYS)) else { continue };
            let code = class(p);
            if code.starts_with('E') && people >= 100_000.0 {
                push(Severity::Doubt, Topic::Climate, "polar_city", Some(c), format!("城市“{}”有 {} 人，气候为 {code}（极地）；地球上这样的城市只有寥寥几座，靠矿产或港口维持", name(c), round(people)));
            } else if code.starts_with("BW") && people >= 1_000_000.0 {
                push(Severity::Note, Topic::Climate, "desert_city", Some(c), format!("城市“{}”有 {} 人，气候为 {code}（沙漠）；这样的大城市要靠大河、地下水或远处引水，可以写明水从哪里来", name(c), round(people)));
            }
        }
        // a country mostly ice cap and tundra, yet densely peopled
        let mut cells: HashMap<EntityId, (f64, f64)> = HashMap::new();
        for i in 0..climate::W * climate::H {
            let c = climate::center(i);
            let (land, Some(owner)) = at(c) else { continue };
            if !land {
                continue;
            }
            let w = c.lat.to_radians().cos();
            let e = cells.entry(owner).or_default();
            e.0 += w;
            if class(c).starts_with('E') {
                e.1 += w;
            }
        }
        for (&e, &(all, polar)) in &cells {
            let area = areas.get(&e).copied().unwrap_or(0.0);
            let Some(people) = number(e, &POPULATION_KEYS) else { continue };
            if all > 0.0 && polar / all > 0.5 && area > 0.0 && people / area > 20.0 {
                push(Severity::Doubt, Topic::Climate, "polar_density", Some(e), format!("“{}”过半国土是苔原或冰原，却每平方千米 {:.0} 人；地球上这样的地方每平方千米不到 1 人", name(e), people / area));
            }
        }
    }
    found.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.subject.cmp(&b.subject)).then(a.rule.cmp(b.rule)));
    r.findings = found;
    r
}

/// The rank–size exponent q of sizes sorted largest first: the least-squares
/// slope of ln(size) on ln(rank), negated.
fn rank_size(sizes: &[f64]) -> f64 {
    let pts: Vec<(f64, f64)> = sizes.iter().enumerate().map(|(k, s)| ((k as f64 + 1.0).ln(), s.ln())).collect();
    let n = pts.len() as f64;
    let (mx, my) = (pts.iter().map(|p| p.0).sum::<f64>() / n, pts.iter().map(|p| p.1).sum::<f64>() / n);
    let sxy: f64 = pts.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    let sxx: f64 = pts.iter().map(|p| (p.0 - mx).powi(2)).sum();
    -sxy / sxx.max(1e-12)
}

fn round(x: f64) -> String {
    if x >= 1e6 {
        format!("{:.1} 百万", x / 1e6)
    } else {
        format!("{:.0}", x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::FieldKind;
    use crate::worldgen::{generate, WorldSpec};

    fn world() -> Document {
        generate(&WorldSpec { seed: 5, countries: 4, rivers: 4, ..WorldSpec::default() }).unwrap().0
    }

    fn set(d: &mut Document, e: EntityId, key: &str, v: f64) {
        let f = d.field_by_key(key).unwrap_or_else(|| d.add_field(key, key, FieldKind::Number, None).unwrap());
        d.set_value(e, f, None, Some(crate::doc::Value::Num(v)));
    }

    #[test]
    fn the_rank_size_exponent_of_zipf_cities_is_one() {
        let zipf: Vec<f64> = (1..=20).map(|k| 1e6 / k as f64).collect();
        assert!((rank_size(&zipf) - 1.0).abs() < 1e-9, "{}", rank_size(&zipf));
        let even: Vec<f64> = (1..=20).map(|k| 1e6 - 1e4 * k as f64).collect();
        assert!(rank_size(&even) < 0.2);
    }

    #[test]
    fn a_generated_world_with_sound_figures_has_no_conflicts() {
        let mut d = world();
        let countries: Vec<EntityId> = d.entities.iter().filter(|(_, x)| x.kind == EntityKind::Country).map(|(id, _)| *id).collect();
        let areas = d.areas_by_entity();
        for &e in &countries {
            let people = areas[&e] * 60.0;
            set(&mut d, e, "population", people);
            set(&mut d, e, "gdp", people * 8000.0);
        }
        let r = check(&d);
        println!("{}", r.summary());
        for f in &r.findings {
            println!("  {:?} {} {}", f.severity, f.rule, f.text);
        }
        assert_eq!(r.countries, countries.len());
        assert!(r.findings.iter().all(|f| f.severity != Severity::Conflict));
        assert!(r.findings.iter().all(|f| f.rule != "density" && f.rule != "output_per_head"));
    }

    #[test]
    fn contradictions_and_outliers_are_found() {
        let mut d = world();
        let mut countries: Vec<EntityId> = d.entities.iter().filter(|(_, x)| x.kind == EntityKind::Country).map(|(id, _)| *id).collect();
        countries.sort();
        let areas = d.areas_by_entity();
        // a city in the sea
        let city = d.add_entity(EntityKind::City, "海上城");
        let sea = (0..360).map(|k| LonLat::new(-180.0 + k as f64, 0.0)).find(|p| d.topo.faces.get(&d.topo.face_at(*p)).is_some_and(|f| f.kind == FaceKind::Water)).unwrap();
        d.entities.get_mut(&city).unwrap().pos = Some(sea);
        // a country denser than any on Earth, one far richer than the rest,
        // and a negative figure
        for (k, &e) in countries.iter().enumerate() {
            let people = areas[&e] * if k == 0 { 5000.0 } else { 50.0 };
            set(&mut d, e, "population", people);
            set(&mut d, e, "gdp", people * if k == 1 { 1e6 } else { 5000.0 });
        }
        set(&mut d, city, "population", -5.0);
        let r = check(&d);
        let has = |rule: &str, e: EntityId| r.findings.iter().any(|f| f.rule == rule && f.subject == Some(e));
        assert!(has("city_in_water", city));
        assert!(has("negative", city));
        assert!(has("density", countries[0]));
        assert!(has("output_per_head", countries[1]));
        assert_eq!(r.findings[0].severity, Severity::Conflict, "the worst first");
    }

    #[test]
    fn big_cities_in_the_polar_cold_are_doubted_once_there_is_a_climate() {
        use crate::climate::{sample, Project, Scenario};
        let mut d = world();
        // a large island in the far north with a city of a million on it
        let square: Vec<LonLat> = [(-40.0, 72.0), (0.0, 72.0), (0.0, 80.0), (-40.0, 80.0)].iter().map(|p| LonLat::new(p.0, p.1)).collect();
        d = crate::overlay::apply(&d, &square, crate::overlay::DrawIntent::AddLand).unwrap().0;
        let far = LonLat::new(-20.0, 76.0);
        assert!(d.topo.faces.get(&d.topo.face_at(far)).is_some_and(|f| f.kind == FaceKind::Land));
        let city = d.add_entity(EntityKind::City, "冻土城");
        d.entities.get_mut(&city).unwrap().pos = Some(far);
        set(&mut d, city, "population", 1e6);
        assert!(check(&d).findings.iter().all(|f| f.topic != Topic::Climate), "no climate yet");
        let mut project = Project::default();
        let ground = sample(&d, &project.surface_edits, project.background);
        project.current = Some(std::sync::Arc::new(Scenario::new(project.settings.clone(), d.year, project.region, &ground).unwrap()));
        d.climate = Some(std::sync::Arc::new(project));
        let r = check(&d);
        assert!(r.climate);
        let class = d.climate.as_ref().unwrap().shown().unwrap().value(climate::index(far), Field::Koppen, Period::Annual) as usize;
        assert!(koppen::CODES[class].starts_with('E'), "the far north came out {}", koppen::CODES[class]);
        assert!(r.findings.iter().any(|f| f.rule == "polar_city" && f.subject == Some(city)), "{:?}", r.findings);
    }

    #[test]
    fn cities_cannot_hold_more_people_than_their_country() {
        let mut d = world();
        let e = *d.entities.iter().find(|(_, x)| x.kind == EntityKind::Country).unwrap().0;
        let cap = d.entities[&e].capital.expect("a capital");
        set(&mut d, e, "population", 1000.0);
        set(&mut d, cap, "population", 5000.0);
        let r = check(&d);
        assert!(r.findings.iter().any(|f| f.rule == "cities_exceed_country" && f.subject == Some(e)), "{:?}", r.findings);
    }
}
