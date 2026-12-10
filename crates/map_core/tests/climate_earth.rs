//! The climate model on a coarse Earth: the continents drawn as a few dozen
//! points each and the great highlands as blocks, on the model's 3.75°
//! grid, with the standard Earth settings. What comes out is compared with
//! observed figures: the global and zonal mean temperatures, the global
//! precipitation and where it falls, and the share of the land in each
//! Köppen–Geiger group (Peel et al. 2007). The figures are printed
//! (`--nocapture`); the bounds are wide, since the Earth here is coarse
//! and the model a simple one.
//!
//! Known gaps, left as they are: the Indian monsoon does not reach inland
//! (central India comes out a desert), the east coasts of the continents
//! are dry in summer (the eastern United States comes out Mediterranean),
//! and western Europe is too cold in winter, as heat is diffused rather
//! than blown in from the sea.

use map_core::climate::{center, koppen, Field, Ground, Period, Region, Scenario, Settings, Surface, H, W};
use map_core::geom::point_in_poly;

type Poly = &'static [(f64, f64)];

const NORTH_AMERICA: Poly = &[
    (-168., 66.), (-162., 70.), (-140., 70.), (-125., 70.), (-95., 72.), (-80., 73.), (-62., 60.), (-56., 52.), (-66., 45.), (-70., 42.), (-76., 35.), (-81., 31.), (-80., 25.), (-82., 29.), (-90., 30.), (-97., 27.), (-97., 22.), (-92., 18.), (-87., 21.), (-88., 16.), (-83., 15.), (-83., 10.), (-78., 8.), (-80., 8.), (-86., 12.), (-92., 15.), (-105., 20.), (-110., 24.), (-115., 30.), (-118., 34.), (-124., 40.), (-124., 48.), (-130., 55.), (-140., 60.), (-150., 60.), (-158., 57.), (-165., 60.),
];
const HUDSON_BAY: Poly = &[(-95., 58.), (-82., 52.), (-78., 56.), (-78., 63.), (-88., 64.), (-95., 62.)];
const GREENLAND: Poly = &[(-55., 60.), (-43., 60.), (-20., 70.), (-18., 80.), (-35., 83.), (-60., 82.), (-73., 78.), (-56., 74.), (-52., 68.)];
const SOUTH_AMERICA: Poly = &[
    (-80., 9.), (-73., 12.), (-60., 10.), (-50., 0.), (-35., -5.), (-39., -14.), (-41., -22.), (-48., -26.), (-58., -35.), (-62., -40.), (-65., -46.), (-68., -52.), (-72., -53.), (-75., -46.), (-73., -37.), (-71., -28.), (-70., -18.), (-76., -14.), (-81., -6.), (-80., 0.), (-78., 7.),
];
const AFRICA: Poly = &[
    (-17., 21.), (-17., 15.), (-15., 10.), (-8., 4.), (5., 4.), (9., 4.), (9., -1.), (12., -6.), (13., -12.), (12., -17.), (15., -27.), (18., -34.), (26., -34.), (33., -28.), (35., -24.), (40., -15.), (40., -10.), (39., -4.), (43., 2.), (51., 11.), (44., 11.), (43., 12.), (38., 18.), (33., 29.), (30., 31.), (20., 32.), (10., 34.), (10., 37.), (0., 36.), (-6., 36.), (-10., 30.), (-13., 27.),
];
const EURASIA: Poly = &[
    (-10., 36.), (-9., 43.), (-1., 44.), (-4., 48.), (2., 51.), (8., 54.), (8., 57.), (10., 59.), (5., 62.), (15., 69.), (28., 71.), (40., 68.), (60., 70.), (70., 73.), (80., 73.), (100., 78.), (115., 74.), (140., 72.), (160., 70.), (179., 69.), (179., 65.), (170., 60.), (160., 58.), (156., 51.), (150., 59.), (140., 54.), (135., 43.), (129., 35.), (127., 38.), (122., 40.), (122., 31.), (117., 24.), (108., 21.), (106., 10.), (100., 13.), (104., 1.), (98., 8.), (97., 17.), (92., 22.), (88., 22.), (80., 15.), (77., 8.), (73., 20.), (67., 25.), (57., 25.), (56., 27.), (50., 30.), (48., 29.), (52., 24.), (56., 26.), (59., 22.), (52., 16.), (43., 12.), (39., 21.), (35., 28.), (34., 31.), (36., 36.), (27., 37.), (26., 40.), (23., 36.), (19., 40.), (15., 38.), (13., 45.), (8., 44.), (3., 43.), (-1., 37.), (-6., 36.),
];
const BRITAIN: Poly = &[(-5., 50.), (2., 51.), (0., 53.), (-3., 58.), (-6., 58.), (-5., 55.)];
const JAPAN: Poly = &[(130., 31.), (135., 34.), (141., 36.), (142., 40.), (141., 45.), (145., 44.), (140., 41.), (136., 36.), (130., 34.)];
const BORNEO: Poly = &[(109., 1.), (117., 7.), (119., 5.), (116., -4.), (110., -3.)];
const SUMATRA: Poly = &[(95., 5.), (98., 4.), (106., -6.), (104., -6.), (95., 3.)];
const NEW_GUINEA: Poly = &[(131., -1.), (141., -3.), (150., -10.), (141., -9.), (132., -4.)];
const MADAGASCAR: Poly = &[(44., -25.), (47., -25.), (50., -15.), (49., -12.), (44., -17.)];
const AUSTRALIA: Poly = &[
    (114., -22.), (114., -34.), (118., -35.), (130., -32.), (135., -35.), (140., -38.), (150., -38.), (153., -28.), (153., -25.), (146., -19.), (142., -11.), (140., -17.), (136., -12.), (130., -12.), (126., -14.), (122., -18.),
];
const NEW_ZEALAND: Poly = &[(172., -35.), (178., -38.), (174., -41.), (168., -46.), (167., -45.), (172., -41.)];

/// Highlands: west, south, east, north, height (m).
const HIGH: &[(f64, f64, f64, f64, f32)] = &[
    (78., 28., 100., 38., 4500.),   // Tibet
    (-122., 35., -104., 55., 1800.), // the Rockies
    (-108., 18., -98., 28., 1800.),  // the Mexican plateau
    (-75., -40., -65., 5., 3000.),   // the Andes
    (30., -20., 40., 12., 1200.),    // East Africa
    (17., -30., 30., -15., 1100.),   // southern Africa
    (44., 30., 60., 38., 1300.),     // Iran
    (90., 42., 120., 50., 1300.),    // Mongolia
    (5., 44., 15., 48., 1500.),      // the Alps
    (68., 36., 78., 40., 3000.),     // the Pamirs
];

fn inside(p: (f64, f64), poly: Poly) -> bool {
    let ring: Vec<[f64; 2]> = poly.iter().map(|q| [q.0, q.1]).collect();
    point_in_poly([p.0, p.1], &ring)
}

fn earth() -> Vec<Ground> {
    let lands = [NORTH_AMERICA, GREENLAND, SOUTH_AMERICA, AFRICA, EURASIA, BRITAIN, JAPAN, BORNEO, SUMATRA, NEW_GUINEA, MADAGASCAR, AUSTRALIA, NEW_ZEALAND];
    (0..W * H)
        .map(|i| {
            let c = center(i);
            let p = (c.lon, c.lat);
            let antarctica = c.lat < -68.0;
            let land = antarctica || (lands.iter().any(|l| inside(p, l)) && !inside(p, HUDSON_BAY));
            if !land {
                return Ground { surface: Surface::Water, height: 0.0, ..Default::default() };
            }
            if antarctica {
                return Ground { surface: Surface::Ice, height: if c.lat < -75.0 { 3000.0 } else { 1800.0 }, ..Default::default() };
            }
            if inside(p, GREENLAND) {
                return Ground { surface: Surface::Ice, height: 2000.0, ..Default::default() };
            }
            let height = HIGH.iter().find(|h| c.lon >= h.0 && c.lon <= h.2 && c.lat >= h.1 && c.lat <= h.3).map_or(300.0, |h| h.4);
            Ground { surface: Surface::Land, height, ..Default::default() }
        })
        .collect()
}

#[test]
fn the_model_on_a_coarse_earth_comes_near_the_observed_climate() {
    let ground = earth();
    let started = std::time::Instant::now();
    let s = Scenario::new(Settings::default(), None, Region::default(), &ground).expect("a climate");
    println!("the model ran in {} ms", started.elapsed().as_millis());
    let weight = |i: usize| center(i).lat.to_radians().cos();
    let mean = |f: &dyn Fn(usize) -> bool, field: Field| {
        let (mut sum, mut total) = (0.0, 0.0);
        for i in (0..W * H).filter(|i| f(*i)) {
            sum += weight(i) * f64::from(s.value(i, field, Period::Annual));
            total += weight(i);
        }
        sum / total.max(1e-12)
    };
    let all = |_: usize| true;
    let global_t = mean(&all, Field::Temperature);
    let global_p = mean(&all, Field::Rain);
    println!("global mean: {global_t:.1} °C, {global_p:.0} mm a year");
    // zonal means in bands 10° wide
    let band = |lat: f64, field: Field| mean(&|i: usize| (center(i).lat - lat).abs() < 5.0, field);
    for lat in [75., 60., 45., 30., 15., 0., -15., -30., -45., -60., -75.] {
        println!("  {lat:>4}°: {:>6.1} °C {:>6.0} mm", band(lat, Field::Temperature), band(lat, Field::Rain));
    }
    // Köppen–Geiger groups by land area, Antarctica left out as in the
    // shares usually quoted
    let land: Vec<usize> = (0..W * H).filter(|i| ground[*i].surface != Surface::Water && center(*i).lat > -60.0).collect();
    let total: f64 = land.iter().map(|i| weight(*i)).sum();
    let mut groups = [0.0; 5];
    for i in &land {
        let k = s.value(*i, Field::Koppen, Period::Annual) as usize;
        let g = "ABCDE".find(koppen::CODES[k].chars().next().unwrap()).unwrap();
        groups[g] += weight(*i) / total;
    }
    println!("Köppen groups of the land: A {:.0}%, B {:.0}%, C {:.0}%, D {:.0}%, E {:.0}% (Peel et al. 2007: 19, 30, 13, 25, 13)", groups[0] * 100.0, groups[1] * 100.0, groups[2] * 100.0, groups[3] * 100.0, groups[4] * 100.0);

    for (name, lon, lat) in [("Amazon", -62., -3.), ("Congo", 22., 0.), ("Borneo", 114., 1.), ("West Africa", 0., 9.), ("India", 78., 20.), ("Sahara", 10., 24.), ("Europe", 10., 50.), ("Siberia", 110., 62.), ("US East", -85., 37.)] {
        let i = map_core::climate::index(map_core::LonLat::new(lon, lat));
        let t: Vec<i32> = (0..12).map(|m| s.value(i, Field::Temperature, Period::Month(m)) as i32).collect();
        let p: Vec<i32> = (0..12).map(|m| s.value(i, Field::Rain, Period::Month(m)) as i32).collect();
        println!("  {name}: {:?} T {t:?} P {p:?} → {}", ground[i].surface, Field::Koppen.format(s.value(i, Field::Koppen, Period::Annual)));
    }
    // observed: about 14–15 °C and about 1000 mm a year
    assert!((12.0..=17.0).contains(&global_t), "global mean {global_t:.1} °C");
    assert!((750.0..=1400.0).contains(&global_p), "global precipitation {global_p:.0} mm");
    // warm at the equator, cold towards the poles, the north warmer than the south
    let (eq, n60, s60) = (band(0., Field::Temperature), band(60., Field::Temperature), band(-60., Field::Temperature));
    assert!((24.0..=30.0).contains(&eq), "equator {eq:.1} °C");
    assert!(n60 < eq - 15.0 && s60 < eq - 15.0, "60°: {n60:.1}, {s60:.1}");
    assert!(band(75., Field::Temperature) < n60 && band(-75., Field::Temperature) < s60);
    // the rain belt at the equator and drier subtropics
    let (wet, dry) = (band(0., Field::Rain), band(30., Field::Rain).min(band(-30., Field::Rain)));
    assert!(wet > dry * 2.0, "equator {wet:.0} mm, subtropics {dry:.0} mm");
    // every group within eight points of the observed share
    for (g, (got, obs)) in groups.iter().zip([0.19, 0.30, 0.13, 0.25, 0.13]).enumerate() {
        assert!((got - obs).abs() < 0.08, "group {} {:.0}% (observed {:.0}%)", &"ABCDE"[g..g + 1], got * 100.0, obs * 100.0);
    }
    // a few places in the right group: rain forest, desert, the taiga
    let group = |lon: f64, lat: f64| {
        let i = map_core::climate::index(map_core::LonLat::new(lon, lat));
        koppen::CODES[s.value(i, Field::Koppen, Period::Annual) as usize].chars().next().unwrap()
    };
    assert_eq!(group(114., 1.), 'A', "Borneo");
    assert_eq!(group(10., 24.), 'B', "the Sahara");
    assert_eq!(group(135., -25.), 'B', "inland Australia");
    assert_eq!(group(110., 62.), 'D', "Siberia");
}
