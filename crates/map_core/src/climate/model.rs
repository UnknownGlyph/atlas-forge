//! A monthly energy balance with heat stored by the surface and carried
//! along it (a seasonal diffusive energy-balance model resolving the
//! continents, after North, Mengel & Short 1983), and diagnostic
//! wind/moisture transport over three circulation cells a hemisphere on an
//! Earth-like world. Months are equal fractions of an orbit.
use super::*;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "[f32;6]", into = "[f32;6]")]
pub struct Weather {
    pub temp: f32,
    pub rain: f32,
    pub humidity: f32,
    pub east: f32,
    pub north: f32,
    pub ice: f32,
}
impl From<[f32; 6]> for Weather {
    fn from([temp, rain, humidity, east, north, ice]: [f32; 6]) -> Self {
        Self {
            temp,
            rain,
            humidity,
            east,
            north,
            ice,
        }
    }
}
impl From<Weather> for [f32; 6] {
    fn from(v: Weather) -> Self {
        [v.temp, v.rain, v.humidity, v.east, v.north, v.ice]
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub ground: Ground,
    pub months: [Weather; 12],
}

fn orbit(p: &Planet, m: usize) -> (f64, f64) {
    let mean = TAU * (m as f64 + 0.5) / 12.;
    let e = p[Param::Ecc];
    let mut eccentric = mean;
    for _ in 0..8 {
        eccentric -= (eccentric - e * eccentric.sin() - mean) / (1. - e * eccentric.cos());
    }
    let true_anomaly = ((1. - e * e).sqrt() * eccentric.sin()).atan2(eccentric.cos() - e);
    let declination = (p[Param::Tilt].to_radians().sin() * (true_anomaly - 1.36).sin()).asin();
    (
        declination,
        p[Param::Flux] / (1. - e * eccentric.cos()).powi(2),
    )
}
fn sunlight(lat: f64, lon: f64, dec: f64, locked: bool) -> f64 {
    let a = lat.sin() * dec.sin();
    let b = lat.cos() * dec.cos();
    if locked {
        return (a + b * lon.cos()).max(0.);
    }
    let h = (-lat.tan() * dec.tan()).clamp(-1., 1.).acos();
    ((h * a + b * h.sin()) / PI).max(0.)
}
fn breeze(p: &Planet, lat: f64, lon: f64, dec: f64) -> (f64, f64) {
    let rotation = (24. / p[Param::Spin]).sqrt().clamp(0.10, 4.);
    let dir = if p.retrograde { -1. } else { 1. };
    if p.locked_rotation {
        // Near-surface flow converges towards the moving substellar latitude.
        let east = -lon.sin() * dec.cos();
        let north = lat.cos() * dec.sin() - lat.sin() * dec.cos() * lon.cos();
        return (
            7. * east + dir * rotation * 2. * north,
            7. * north - dir * rotation * 2. * east,
        );
    }
    // three cells a hemisphere on Earth (more on faster spinners): trade
    // winds blowing west and towards the equator, westerlies blowing
    // polewards between about 30° and 60°, polar easterlies
    let relative = lat - dec * 0.5;
    let bands = (3. * rotation.sqrt()).clamp(1., 5.);
    (
        -5.5 * dir * (2. * bands * relative.abs()).sin() * lat.cos().sqrt(),
        -3. * (2. * bands * relative).sin(),
    )
}

#[derive(Clone, Copy, Default)]
struct Forcing {
    radiation: f64,
    wind: (f64, f64),
    migration: f64,
}

// The constants below without a source were fitted on a coarse Earth
// (`tests/climate_earth.rs`): zonal and seasonal temperatures at nine
// places, the global means, and the share of the land in each Köppen group.

/// Linear restoring of the surface temperature towards radiative balance
/// (W m⁻² K⁻¹; Budyko's B, steeper here as clouds are not modelled).
const RESTORE: f64 = 3.8;
/// Heat capacity of the ocean's mixed layer, 50 m of water (J m⁻² K⁻¹).
const OCEAN_HEAT: f64 = 4.2e6 * 50.0;
/// Of land, about a sixtieth of the ocean's (North et al. 1983).
const LAND_HEAT: f64 = OCEAN_HEAT / 60.0;
/// Of lakes, shallower than the open ocean.
const LAKE_HEAT: f64 = OCEAN_HEAT * 0.3;
/// Heat diffusion on the unit sphere for Earth's circulation (W m⁻² K⁻¹).
const DIFFUSION: f64 = 0.3;
/// How fast circulation aloft spreads sunlight over the whole planet
/// against the diffusion (the larger, the less).
const MIXING: f64 = 6.;
/// Evaporation from open water at 20 °C (mm a day), for Earth's vapour.
const EVAPORATION: f64 = 2.6;
/// Share of the water in the air that rains out a day in the tropical rain
/// belt (vapour stays a few days there, weeks in the dry subtropics).
const RAIN_RATE: f64 = 0.45;
/// How readily air rains where it sinks, against the rain belt.
const SINKING: f64 = 0.013;
/// How far the tropical rain belt follows the sun (of its declination).
const BELT_FOLLOWS: f64 = 0.5;
/// Half-width of the tropical rain belt, of a Hadley cell's width.
const BELT_WIDTH: f64 = 0.23;
/// The storm tracks: their strength against the rain belt, and where they
/// lie, in Hadley cells' widths from it.
const STORMS: f64 = 0.45;
const STORMS_AT: f64 = 1.73;
/// Share of the rain on land that evaporates again where it fell.
const RECYCLING: f64 = 0.17;
/// Eddy mixing of vapour (m² s⁻¹).
const EDDY: f64 = 3.4e5;
/// Wind (m s⁻¹) per degree of warmth across a cell, towards the warmer
/// side: sea breezes and monsoons.
const THERMAL_WIND: f64 = 1.05;
/// Seasonal harmonics kept (the mean and the first four).
const HARMONICS: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Cx(f64, f64);
impl Cx {
    fn add(self, o: Cx) -> Cx {
        Cx(self.0 + o.0, self.1 + o.1)
    }
    fn sub(self, o: Cx) -> Cx {
        Cx(self.0 - o.0, self.1 - o.1)
    }
    fn mul(self, o: Cx) -> Cx {
        Cx(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
    fn scale(self, k: f64) -> Cx {
        Cx(self.0 * k, self.1 * k)
    }
    fn div(self, o: Cx) -> Cx {
        let d = o.0 * o.0 + o.1 * o.1;
        Cx((self.0 * o.0 + self.1 * o.1) / d, (self.1 * o.0 - self.0 * o.1) / d)
    }
    fn norm2(self) -> f64 {
        self.0 * self.0 + self.1 * self.1
    }
}

/// Heat stored by the surface and carried along it: the seasonal energy
/// balance of North, Mengel & Short (1983, "Simple energy balance model
/// resolving the seasons and the continents"),
///
/// C ∂T/∂t = B (T_eq − T) + D ∇²T,
///
/// with T_eq the radiative balance of each place and month, a small heat
/// capacity C on land and a large one over the sea, and diffusion D on the
/// sphere. The periodic solution is found harmonic by harmonic: for each
/// one (iωC + B − D∇²) T̂ = B T̂_eq, solved by conjugate gradients for a
/// complex symmetric system (COCG) with a diagonal preconditioner. The
/// temperatures are taken at sea level (the lapse rate added back after),
/// so heat carried into mountains does not warm them.
fn transport(p: &Planet, ground: &[Ground], eq: &[[f64; 12]], diffusion: f64) -> Vec<[f64; 12]> {
    let n = W * H;
    let period = p[Param::Period].max(0.1) * 86_400.;
    let heat: Vec<f64> = ground
        .iter()
        .map(|g| match g.surface {
            Surface::Lake => LAKE_HEAT,
            _ => LAND_HEAT + g.water(p[Param::Ocean]) * (OCEAN_HEAT - LAND_HEAT),
        })
        .collect();
    // couplings on the unit sphere: east–west (the rows near the poles
    // filtered, as global models do) and to the rows north and south
    let (dl, dp) = (TAU / W as f64, PI / H as f64);
    let lat = |j: usize| (90. - (j as f64 + 0.5) * 180. / H as f64).to_radians();
    let area: Vec<f64> = (0..H).map(|j| lat(j).cos()).collect();
    let east: Vec<f64> = (0..H).map(|j| diffusion / (lat(j).cos().max(0.17).powi(2) * dl * dl)).collect();
    let north: Vec<f64> = (0..H).map(|j| if j == 0 { 0. } else { diffusion * (lat(j) + dp / 2.).cos() / (lat(j).cos() * dp * dp) }).collect();
    let south: Vec<f64> = (0..H).map(|j| if j + 1 == H { 0. } else { diffusion * (lat(j) - dp / 2.).cos() / (lat(j).cos() * dp * dp) }).collect();
    let mut out = vec![[0.; 12]; n];
    for k in 0..HARMONICS {
        let omega = TAU * k as f64 / period;
        // the forcing's harmonic (monthly means taken at mid-month)
        let phase = |m: usize| TAU * k as f64 * (m as f64 + 0.5) / 12.;
        let forcing: Vec<Cx> = eq.iter().map(|e| (0..12).fold(Cx::default(), |s, m| s.add(Cx(phase(m).cos(), -phase(m).sin()).scale(e[m] / 12.)))).collect();
        // A x = area·((B + iωC + Σw) x − Σ w x_j), symmetric in the area weights
        let diag: Vec<Cx> = (0..n).map(|i| {
            let j = i / W;
            Cx(RESTORE + 2. * east[j] + north[j] + south[j], omega * heat[i])
        }).collect();
        let apply = |x: &[Cx], y: &mut [Cx]| {
            for i in 0..n {
                let (j, c) = (i / W, i % W);
                let row = j * W;
                let mut s = diag[i].mul(x[i]);
                s = s.sub(x[row + (c + 1) % W].scale(east[j])).sub(x[row + (c + W - 1) % W].scale(east[j]));
                if j > 0 {
                    s = s.sub(x[i - W].scale(north[j]));
                }
                if j + 1 < H {
                    s = s.sub(x[i + W].scale(south[j]));
                }
                y[i] = s.scale(area[j]);
            }
        };
        let b: Vec<Cx> = (0..n).map(|i| forcing[i].scale(RESTORE * area[i / W])).collect();
        let precondition = |r: &[Cx], z: &mut [Cx]| {
            for i in 0..n {
                z[i] = r[i].div(diag[i].scale(area[i / W]));
            }
        };
        let dot = |a: &[Cx], b: &[Cx]| a.iter().zip(b).fold(Cx::default(), |s, (x, y)| s.add(x.mul(*y)));
        let mut x = forcing.clone();
        let mut ax = vec![Cx::default(); n];
        apply(&x, &mut ax);
        let mut r: Vec<Cx> = b.iter().zip(&ax).map(|(b, a)| b.sub(*a)).collect();
        let mut z = vec![Cx::default(); n];
        precondition(&r, &mut z);
        let mut dir = z.clone();
        let mut rho = dot(&r, &z);
        let size: f64 = b.iter().map(|v| v.norm2()).sum::<f64>().max(1e-30);
        let mut q = vec![Cx::default(); n];
        for _ in 0..400 {
            // to about a thousandth of a degree
            if r.iter().map(|v| v.norm2()).sum::<f64>() < 1e-10 * size {
                break;
            }
            apply(&dir, &mut q);
            let pq = dot(&dir, &q);
            if pq.norm2() < 1e-300 {
                break;
            }
            let alpha = rho.div(pq);
            for i in 0..n {
                x[i] = x[i].add(alpha.mul(dir[i]));
                r[i] = r[i].sub(alpha.mul(q[i]));
            }
            precondition(&r, &mut z);
            let next = dot(&r, &z);
            if rho.norm2() < 1e-300 {
                break;
            }
            let beta = next.div(rho);
            rho = next;
            for i in 0..n {
                dir[i] = z[i].add(beta.mul(dir[i]));
            }
        }
        // back to the months: the mean, and twice the real part of the others
        let twice = if k == 0 { 1. } else { 2. };
        for (i, t) in out.iter_mut().enumerate() {
            for (m, v) in t.iter_mut().enumerate() {
                *v += twice * x[i].mul(Cx(phase(m).cos(), phase(m).sin())).0;
            }
        }
    }
    out
}

pub fn calculate(p: &Planet, ground: &[Ground]) -> Vec<Cell> {
    use Param::*;
    let atmosphere = p[Pressure].powf(0.35) * p[AirDensity].powf(0.15);
    let spin_factor = if p.locked_rotation {
        1.0
    } else {
        (p[Spin] / 24.).powf(0.2).clamp(0.45, 1.8)
    };
    let circulation = (p[Transport] * atmosphere * spin_factor / p[Radius].powf(0.25)).max(0.001);
    // what the diffusion below does not carry: a little of the sunlight
    // spread over the whole planet (fast transport aloft)
    let mix = circulation / (circulation + MIXING);
    let gas = match p.gas {
        Gas::CarbonDioxide => 22.,
        Gas::Hydrogen => 10.,
        Gas::Argon => -6.,
        Gas::Nitrogen => 0.,
    };
    // 33 K on Earth, and some 4.5 K more for what the model leaves out
    // (clouds, the ocean's circulation)
    let greenhouse = (37.3
        + gas
        + 3. * ((p[CO2] + 40.) / 460.).ln()
        + 1.2 * ((p[Methane] + 1.) / 2.9).ln()
        + 2.2 * (0.2 + 0.8 * p[Vapour]).ln())
        * p[Greenhouse]
        * atmosphere;
    let orbits: [_; 12] = std::array::from_fn(|m| orbit(p, m));
    let belt = (3. * (24. / p[Spin]).powf(0.2)).clamp(0.6, 5.);
    let ice_sensitivity = (5772. / p[StarTemp]).powf(-0.45);
    let lapse_rate = 0.0065 * (p[Gravity] / 9.80665).powf(0.6);
    let forcing_at = |i: usize| -> [Forcing; 12] {
        let pos = center(i);
        let lat = pos.lat.to_radians();
        let lon = (pos.lon - p[Substellar]).to_radians();
        let cos_lat = lat.cos();
        std::array::from_fn(|m| {
            let (dec, flux) = orbits[m];
            let sun = sunlight(lat, lon, dec, p.locked_rotation);
            let wind = breeze(p, lat, lon, dec);
            // where air rises: the tropical rain belt, following the sun
            // part of the way, and the storm tracks of the middle latitudes
            // either side of the dry subtropics, where air sinks (Hadley
            // cells about 30° wide on Earth, wider on slow spinners)
            let migration = if p.locked_rotation {
                sun
            } else {
                let hadley = FRAC_PI_2 / belt;
                let off = (lat - dec * BELT_FOLLOWS).abs();
                let itcz = (-(off / (BELT_WIDTH * hadley)).powi(2)).exp();
                let storms = STORMS * (-((off - STORMS_AT * hadley) / (0.55 * hadley)).powi(2)).exp();
                (itcz + storms) * cos_lat.max(0.)
            };
            Forcing {
                radiation: flux * ((1. - mix) * sun + 0.25 * mix),
                wind,
                migration,
            }
        })
    };
    // On rotating worlds the forcing depends only on latitude and month.
    // A synchronous world retains a distinct day/night field at each cell.
    let forcings: Vec<[Forcing; 12]> = if p.locked_rotation {
        (0..W * H).map(forcing_at).collect()
    } else {
        (0..H).map(|j| forcing_at(j * W)).collect()
    };
    let forcing = |i: usize| -> &[Forcing; 12] {
        if p.locked_rotation { &forcings[i] } else { &forcings[i / W] }
    };
    // radiative balance of each place and month, at sea level
    let eq: Vec<[f64; 12]> = ground
        .iter()
        .enumerate()
        .map(|(i, &g)| {
            let water = g.water(p[Ocean]);
            let reflect = (p[Albedo]
                + match g.surface {
                    Surface::Ice => 0.28,
                    Surface::Forest => -0.055,
                    Surface::Water | Surface::Lake => -0.035,
                    _ if g.forest => -0.055,
                    _ => 0.,
                })
            .clamp(0.01, 0.96);
            std::array::from_fn(|m| {
                let temp = (forcing(i)[m].radiation * (1. - reflect) / 5.670374419e-8).powf(0.25) - 273.15 + greenhouse;
                let ice_feedback = ((-temp + 2.) / 20.).clamp(0., 1.) * (4. + 5. * water) * ice_sensitivity;
                temp - ice_feedback
            })
        })
        .collect();
    let sea_level = transport(p, ground, &eq, DIFFUSION * circulation);
    let n = W * H;
    let height: Vec<f64> = ground.iter().map(|g| f64::from(g.height.max(0.))).collect();
    let water: Vec<f64> = ground.iter().map(|g| g.water(p[Ocean])).collect();
    // metres across a cell, east–west by row and north–south
    let radius = p[Radius] * 6.371e6;
    let dx: Vec<f64> = (0..H).map(|j| (TAU * radius * center(j * W).lat.to_radians().cos() / W as f64).max(TAU * radius * 0.05 / W as f64)).collect();
    let dy = PI * radius / H as f64;
    let east_of = |i: usize| i / W * W + (i % W + 1) % W;
    let west_of = |i: usize| i / W * W + (i % W + W - 1) % W;
    let north_of = |i: usize| if i < W { i } else { i - W };
    let south_of = |i: usize| if i + W >= n { i } else { i + W };
    let evaporation = EVAPORATION * p[Vapour];
    let mut cells: Vec<_> = ground
        .iter()
        .map(|&g| Cell {
            ground: g,
            months: Default::default(),
        })
        .collect();
    let mut vapour = vec![0.; n];
    for m in 0..12 {
        let temp: Vec<f64> = (0..n).map(|i| sea_level[i][m] - lapse_rate * height[i]).collect();
        // warmth against the rest of the latitude (at sea level): low
        // pressure over warm land in summer draws air in (monsoons), high
        // pressure over cold land in winter sends it out
        let mut anomaly = vec![0.; n];
        for j in 0..H {
            let row = &sea_level[j * W..(j + 1) * W];
            let mean = row.iter().map(|t| t[m]).sum::<f64>() / W as f64;
            for i in j * W..(j + 1) * W {
                anomaly[i] = sea_level[i][m] - mean;
            }
        }
        // winds: the circulation cells, the thermal flow, and turning
        // along high relief
        let wind: Vec<(f64, f64)> = (0..n)
            .map(|i| {
                let (mut east, mut north) = forcing(i)[m].wind;
                east += THERMAL_WIND * (anomaly[east_of(i)] - anomaly[west_of(i)]) / 2.;
                north += THERMAL_WIND * (anomaly[north_of(i)] - anomaly[south_of(i)]) / 2.;
                let gx = (height[east_of(i)] - height[west_of(i)]) / 3000.;
                let gy = (height[north_of(i)] - height[south_of(i)]) / 3000.;
                let uphill = (east * gx + north * gy).max(0.) / (1. + gx * gx + gy * gy);
                (east - 0.6 * uphill * gx, north - 0.6 * uphill * gy)
            })
            .collect();
        let upwind = |i: usize| -> (usize, usize) {
            let (e, nn) = wind[i];
            (if e > 0. { west_of(i) } else { east_of(i) }, if nn > 0. { south_of(i) } else { north_of(i) })
        };
        // how readily the air rains: where it converges and rises (the
        // tropical rain belt, the storm tracks), and where it climbs
        let lift: Vec<f64> = (0..n)
            .map(|i| {
                let (ux, uy) = upwind(i);
                let climb = (height[i] - 0.5 * (height[ux] + height[uy])).clamp(-3000., 5000.);
                let slope = if climb > 0. { 1. + climb / 1200. } else { (1. + climb / 4000.).max(0.4) };
                (SINKING + forcing(i)[m].migration) * slope
            })
            .collect();
        // the water carried in the air (mm): what blows in from upwind,
        // stirred by eddies, evaporated from water (more when warmer, by
        // about 6% a degree), less what rains out; over land part of the
        // rain evaporates again (recycling)
        let source: Vec<f64> = (0..n).map(|i| water[i] * evaporation * (0.06 * (temp[i] - 20.)).exp().clamp(0.03, 3.)).collect();
        let keep: Vec<f64> = (0..n)
            .map(|i| {
                let g = ground[i];
                (1. - water[i]) * (RECYCLING + if g.forest || g.surface == Surface::Forest { 0.15 } else { 0. } + if g.river { 0.1 } else { 0. })
            })
            .collect();
        let flow: Vec<(f64, f64, f64)> = (0..n)
            .map(|i| {
                let (e, nn) = wind[i];
                let (ax, ay) = (e.abs() * 86_400. / dx[i / W], nn.abs() * 86_400. / dy);
                let eddy = EDDY * 86_400. / (dx[i / W] * dy);
                (ax, ay, eddy)
            })
            .collect();
        // row by row, north to south and back (Gauss–Seidel between rows);
        // within a row every cell from the row as it was (Jacobi), so a
        // world the same at every longitude stays exactly so
        let mut row = vec![0.; W];
        for sweep in 0..400 {
            let mut change: f64 = 0.;
            let forward = sweep % 2 == 0;
            for k in 0..H {
                let j = if forward { k } else { H - 1 - k };
                for (c, q) in row.iter_mut().enumerate() {
                    let i = j * W + c;
                    let (ax, ay, eddy) = flow[i];
                    let (ux, uy) = upwind(i);
                    let inflow = ax * vapour[ux] + ay * vapour[uy] + eddy * (vapour[east_of(i)] + vapour[west_of(i)] + vapour[north_of(i)] + vapour[south_of(i)]) + source[i];
                    let out = ax + ay + 4. * eddy + RAIN_RATE * lift[i] * (1. - keep[i]);
                    *q = inflow / out.max(1e-9);
                }
                for (c, q) in row.iter().enumerate() {
                    change = change.max((q - vapour[j * W + c]).abs());
                    vapour[j * W + c] = *q;
                }
            }
            // to a fiftieth of a millimetre of water in the air
            if change < 0.02 {
                break;
            }
        }
        for (i, cell) in cells.iter_mut().enumerate() {
            let g = ground[i];
            let t = temp[i];
            let rain_day = RAIN_RATE * lift[i] * vapour[i];
            let saturated = 45. * (0.065 * (t - 20.)).exp();
            cell.months[m] = Weather {
                temp: t.max(-273.15) as f32,
                rain: (rain_day * p[Period] / 12.) as f32,
                humidity: (100. * vapour[i] / saturated.max(0.01)).clamp(0., 100.) as f32,
                east: wind[i].0 as f32,
                north: wind[i].1 as f32,
                ice: if g.surface == Surface::Ice {
                    100.
                } else {
                    ((2. - t) * 8.).clamp(0., 100.) as f32
                },
            };
        }
    }
    cells
}
