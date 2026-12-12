//! River erosion of a relief on a whole-globe grid: the land is carved by
//! the stream-power law, E = K·A^m·S (erosion grows with the water that
//! flows through a place, through its drainage area A, and with the slope
//! S), against an uplift U that raises it. Where the two balance (the
//! steady state) every place stands above the next one downstream by
//! U·L / (K·A^m), so rivers have concave profiles, steep near their heads
//! and nearly flat near the sea, valleys branch like trees, and ridges run
//! between them. The uplift comes from the relief made by noise, so the
//! mountain ranges stay where they were and are carved into ridges and
//! valleys (the approach of Cordonnier et al., "Large scale terrain
//! generation from tectonic uplift and fluvial erosion", 2016).
//!
//! Solved as Braun & Willett (2013) do: each place drains to its steepest
//! lower neighbour (eight neighbours; depressions are filled first by a
//! priority flood with a small rise, after Barnes et al. 2014, so every
//! place reaches the sea), the places are taken from the sea upwards, and
//! the steady-state height of each follows from the one below it in one
//! pass; the drainage is worked out again on the new surface until it no
//! longer changes. The heights are scaled so the highest ground keeps its
//! height, and the coasts do not move.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// A whole-globe grid of `w` × `h` cells, equal steps of longitude and
/// latitude, the first row at the north.
#[derive(Clone, Copy, Debug)]
pub struct Globe {
    pub w: usize,
    pub h: usize,
    pub radius_m: f64,
}

impl Globe {
    pub(crate) fn lat(&self, j: usize) -> f64 {
        90.0 - (j as f64 + 0.5) * 180.0 / self.h as f64
    }
    /// Metres east–west across a cell of row `j`, and north–south.
    pub(crate) fn steps(&self, j: usize) -> (f64, f64) {
        let dy = std::f64::consts::PI * self.radius_m / self.h as f64;
        let dx = std::f64::consts::TAU * self.radius_m * self.lat(j).to_radians().cos().max(1e-6) / self.w as f64;
        (dx, dy)
    }
    pub(crate) fn area(&self, c: usize) -> f64 {
        let (dx, dy) = self.steps(c / self.w);
        dx * dy
    }
    /// The eight neighbours, with the distance to each (metres); across
    /// the antimeridian, not past the poles. (The reference for [`Ring`],
    /// which the work uses.)
    #[cfg(test)]
    pub(crate) fn around(&self, c: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        let (w, h) = (self.w as i64, self.h as i64);
        let (i, j) = ((c % self.w) as i64, (c / self.w) as i64);
        let (dx, dy) = self.steps(c / self.w);
        [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)].into_iter().filter_map(move |(di, dj)| {
            let jj = j + dj;
            if jj < 0 || jj >= h {
                return None;
            }
            let ii = (i + di).rem_euclid(w);
            let d = ((di as f64 * dx).powi(2) + (dj as f64 * dy).powi(2)).sqrt();
            Some(((jj * w + ii) as usize, d))
        })
    }
}

/// The eight directions, in the order [`Globe::around`] gives them.
const DIRS: [(i64, i64); 8] = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];

/// A place's neighbours, the distances to them and its area, worked out
/// once per row of the [`Globe`]: no cosine and eight square roots at
/// every step.
pub(crate) struct Ring {
    w: usize,
    h: usize,
    dist: Vec<[f64; 8]>,
    area: Vec<f64>,
}

impl Ring {
    pub(crate) fn new(g: &Globe) -> Self {
        let dist = (0..g.h)
            .map(|j| {
                let (dx, dy) = g.steps(j);
                DIRS.map(|(di, dj)| ((di as f64 * dx).powi(2) + (dj as f64 * dy).powi(2)).sqrt())
            })
            .collect();
        let area = (0..g.h).map(|j| {
            let (dx, dy) = g.steps(j);
            dx * dy
        });
        Self { w: g.w, h: g.h, dist, area: area.collect() }
    }

    #[inline]
    pub(crate) fn area(&self, c: usize) -> f64 {
        self.area[c / self.w]
    }

    /// The eight neighbours, with the distance to each (metres); across
    /// the antimeridian, not past the poles.
    #[inline]
    pub(crate) fn around(&self, c: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        let (w, h) = (self.w as i64, self.h as i64);
        let (i, j) = ((c % self.w) as i64, (c / self.w) as i64);
        let row = &self.dist[j as usize];
        DIRS.iter().zip(row.iter()).filter_map(move |(&(di, dj), &d)| {
            let jj = j + dj;
            if jj < 0 || jj >= h {
                return None;
            }
            let ii = (i + di).rem_euclid(w);
            Some(((jj * w + ii) as usize, d))
        })
    }

    /// The distance from a place to its neighbour (1 when not one).
    #[inline]
    pub(crate) fn step(&self, c: usize, x: usize) -> f64 {
        self.around(c).find(|(y, _)| *y == x).map_or(1.0, |v| v.1)
    }
}

/// How hard the land is carved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    /// The area exponent m of the stream-power law (with n = 1 it is the
    /// rivers' concavity; about 0.4–0.6 on Earth).
    pub m: f64,
    /// Times the drainage is worked out again (it settles in a few).
    pub iterations: usize,
    /// 0 keeps the relief as it was, 1 replaces it by the carved one.
    pub strength: f64,
    /// Work out the report's concavity, Hack's exponent and heights (two
    /// more passes over the drainage; off when only the heights are wanted).
    pub measure: bool,
}

impl Default for Spec {
    fn default() -> Self {
        Spec { m: 0.45, iterations: 10, strength: 0.75, measure: true }
    }
}

/// What carving did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub iterations: usize,
    /// Share of the land whose next place downstream changed in the last
    /// pass (0 when it had settled).
    pub unsettled: f64,
    /// The rivers' concavity: the fitted θ of slope ∝ area^−θ over the
    /// places draining at least `CHANNEL_CELLS` cells (Flint's law). Above
    /// the area exponent where the uplift falls off downstream.
    pub concavity: Option<f64>,
    /// Hack's exponent: the fitted h of main-stream length ∝ area^h over
    /// the same places (about 0.5–0.6 on Earth, Hack 1957).
    pub hack: Option<f64>,
    /// Mean and median height of the land before and after, metres.
    pub before: [f64; 2],
    pub after: [f64; 2],
    pub ms: f64,
}

/// Places draining at least this many cells count as channels.
pub const CHANNEL_CELLS: f64 = 8.0;

/// Where each land place drains (its steepest lower neighbour on the
/// surface with depressions filled; `usize::MAX` for the sea) and the land
/// in order from the sea upwards.
pub(crate) fn routing(g: &Globe, z: &[f64], land: &[bool]) -> (Vec<usize>, Vec<usize>, Vec<f64>) {
    let n = g.w * g.h;
    let ring = Ring::new(g);
    let mut fill: Vec<f64> = (0..n).map(|c| if land[c] { z[c].max(0.0) } else { 0.0 }).collect();
    // no pits (every land place has a lower neighbour, or the sea, beside
    // it, as the steady state always has): nothing to fill, and the way
    // down is the steepest one (worked out in parallel)
    let steepest = |c: usize| {
        let mut best = (0.0, usize::MAX);
        for (x, d) in ring.around(c) {
            let s = (fill[c] - fill[x]) / d;
            if s > best.0 {
                best = (s, x);
            }
        }
        best.1
    };
    let down: Vec<usize> = crate::geogen::par_map(g.w, g.h, |c| if land[c] { steepest(c) } else { usize::MAX });
    // (a place with no way down is a mouth only on the coast, at sea level)
    if (0..n).all(|c| !land[c] || down[c] != usize::MAX || (fill[c] <= 0.0 && ring.around(c).any(|(x, _)| !land[x]))) {
        let count = land.iter().filter(|l| **l).count();
        let order = downstream_first(&down, land, count);
        if order.len() == count {
            return (down, order, fill);
        }
    }
    drop(down);
    let mut seen: Vec<bool> = land.iter().map(|l| !l).collect();
    // (the height, as an f32's bits, and the place in one number; each
    // place goes in once, so its exact height is read back from `fill`)
    let key = |h: f64, c: usize| Reverse(((h as f32).to_bits() as u64) << 32 | c as u64);
    let mut heap: BinaryHeap<Reverse<u64>> = BinaryHeap::new();
    // the coast first
    for c in 0..n {
        if land[c] && ring.around(c).any(|(x, _)| !land[x]) {
            seen[c] = true;
            heap.push(key(fill[c], c));
        }
    }
    let mut order = Vec::with_capacity(n);
    while let Some(Reverse(k)) = heap.pop() {
        let c = (k & 0xffff_ffff) as usize;
        let h = fill[c];
        order.push(c);
        for (x, _) in ring.around(c) {
            if !seen[x] {
                seen[x] = true;
                // a small rise across a filled depression, so it drains
                fill[x] = fill[x].max(h + 1e-3);
                heap.push(key(fill[x], x));
            }
        }
    }
    // land cut off from the sea (none in a world made by the generator)
    order.extend((0..n).filter(|c| !seen[*c]));
    let mut down = vec![usize::MAX; n];
    for &c in &order {
        let mut best = (0.0, usize::MAX);
        for (x, d) in ring.around(c) {
            let s = (fill[c] - fill[x]) / d;
            if s > best.0 {
                best = (s, x);
            }
        }
        down[c] = best.1;
    }
    // the order the flood reached them is not quite downstream-first once
    // the steepest neighbour is taken: walk the drainage tree from its
    // mouths instead (each place after the one it drains to; no sort)
    let order = downstream_first(&down, land, order.len());
    (down, order, fill)
}

/// The land places, each after the one it drains to: breadth first from
/// the mouths up the tree that `down` makes.
fn downstream_first(down: &[usize], land: &[bool], count: usize) -> Vec<usize> {
    let n = down.len();
    // who drains into each place, packed (counts, then offsets)
    let mut start = vec![0u32; n + 1];
    for c in 0..n {
        let r = down[c];
        if land[c] && r != usize::MAX && land[r] {
            start[r + 1] += 1;
        }
    }
    for c in 0..n {
        start[c + 1] += start[c];
    }
    let mut fill = start.clone();
    let mut donors = vec![0u32; start[n] as usize];
    for c in 0..n {
        let r = down[c];
        if land[c] && r != usize::MAX && land[r] {
            donors[fill[r] as usize] = c as u32;
            fill[r] += 1;
        }
    }
    let mut order = Vec::with_capacity(count);
    order.extend((0..n).filter(|&c| land[c] && (down[c] == usize::MAX || !land[down[c]])));
    let mut i = 0;
    while i < order.len() {
        let c = order[i];
        i += 1;
        order.extend(donors[start[c] as usize..start[c + 1] as usize].iter().map(|d| *d as usize));
    }
    order
}

/// Drainage area of each place (m²), its own cell included.
pub(crate) fn areas(g: &Globe, down: &[usize], order: &[usize], land: &[bool]) -> Vec<f64> {
    let ring = Ring::new(g);
    let mut a: Vec<f64> = (0..down.len()).map(|c| if land[c] { ring.area(c) } else { 0.0 }).collect();
    for &c in order.iter().rev() {
        let r = down[c];
        if r != usize::MAX && land[r] {
            a[r] += a[c];
        }
    }
    a
}

fn mean_median(z: &[f64], land: &[bool], g: &Globe) -> [f64; 2] {
    let mut v: Vec<(f64, f64)> = (0..z.len()).filter(|c| land[*c]).map(|c| (z[c], g.area(c))).collect();
    if v.is_empty() {
        return [0.0, 0.0];
    }
    let total: f64 = v.iter().map(|x| x.1).sum();
    let mean = v.iter().map(|x| x.0 * x.1).sum::<f64>() / total;
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut acc = 0.0;
    let mut median = v[0].0;
    for (h, a) in v {
        acc += a;
        median = h;
        if acc >= total * 0.5 {
            break;
        }
    }
    [mean, median]
}

/// The least-squares slope of y on x.
fn fit(pts: &[(f64, f64)]) -> Option<f64> {
    if pts.len() < 20 {
        return None;
    }
    let n = pts.len() as f64;
    let (mx, my) = (pts.iter().map(|p| p.0).sum::<f64>() / n, pts.iter().map(|p| p.1).sum::<f64>() / n);
    let sxx: f64 = pts.iter().map(|p| (p.0 - mx).powi(2)).sum();
    let sxy: f64 = pts.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    (sxx > 0.0).then(|| sxy / sxx)
}

/// Hack's exponent h, fitted by least squares to log L = c + h·log A over
/// the channels of `z` (L: the length of the longest stream above a place).
pub fn hack(g: &Globe, z: &[f64], land: &[bool]) -> Option<f64> {
    let (down, order, _) = routing(g, z, land);
    let a = areas(g, &down, &order, land);
    let cell = g.area(g.w * g.h / 2);
    let ring = Ring::new(g);
    let mut len: Vec<f64> = (0..down.len()).map(|c| if land[c] { g.area(c).sqrt() * 0.5 } else { 0.0 }).collect();
    for &c in order.iter().rev() {
        let r = down[c];
        if r != usize::MAX && land[r] {
            let d = ring.around(c).find(|(x, _)| *x == r).map_or(0.0, |x| x.1);
            len[r] = len[r].max(len[c] + d);
        }
    }
    let pts: Vec<(f64, f64)> = order.iter().filter(|c| land[**c] && a[**c] >= CHANNEL_CELLS * cell).map(|c| (a[*c].ln(), len[*c].ln())).collect();
    fit(&pts)
}

/// The rivers' concavity θ, fitted by least squares to
/// log S = c − θ·log A over the channels of `z`.
pub fn concavity(g: &Globe, z: &[f64], land: &[bool]) -> Option<f64> {
    let (down, order, _) = routing(g, z, land);
    let a = areas(g, &down, &order, land);
    let cell = g.area(g.w * g.h / 2);
    let ring = Ring::new(g);
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for &c in &order {
        let r = down[c];
        if !land[c] || r == usize::MAX || a[c] < CHANNEL_CELLS * cell {
            continue;
        }
        let d = ring.around(c).find(|(x, _)| *x == r).map(|x| x.1)?;
        let s = (z[c] - if land[r] { z[r] } else { 0.0 }) / d;
        if s > 0.0 {
            pts.push((a[c].ln(), s.ln()));
        }
    }
    fit(&pts).map(|s| -s)
}

/// Carves the land of `z` (metres; the sea below zero, untouched) under
/// `uplift` (any units, zero or more; where the land is pushed up most the
/// ground stays highest) as `spec` asks.
pub fn carve(g: &Globe, z: &mut [f64], land: &[bool], uplift: &[f64], spec: &Spec) -> Report {
    let t0 = std::time::Instant::now();
    let n = g.w * g.h;
    assert!(z.len() == n && land.len() == n && uplift.len() == n);
    let before = if spec.measure { mean_median(z, land, g) } else { [0.0; 2] };
    let peak = (0..n).filter(|c| land[*c]).map(|c| z[c]).fold(0.0, f64::max);
    let ring = Ring::new(g);
    let mut rep = Report { before, ..Default::default() };
    if peak <= 0.0 || spec.strength <= 0.0 {
        rep.after = before;
        return rep;
    }
    let mut ss: Vec<f64> = z.to_vec();
    let mut last: Vec<usize> = Vec::new();
    for it in 0..spec.iterations.max(1) {
        let (down, order, _) = routing(g, &ss, land);
        let a = areas(g, &down, &order, land);
        // the steady state, from the sea upwards (K = 1: the scale is set
        // below): each place's rise above where it drains, in parallel, then
        // added up the network
        let rise: Vec<f64> = crate::geogen::par_map(g.w, g.h, |c| {
            if !land[c] {
                return 0.0;
            }
            let d = match down[c] {
                usize::MAX => g.steps(c / g.w).1,
                r => ring.step(c, r),
            };
            uplift[c].max(0.0) * d / a[c].powf(spec.m)
        });
        let mut next = ss;
        for &c in &order {
            let r = down[c];
            let base = if r != usize::MAX && land[r] { next[r] } else { 0.0 };
            next[c] = base + rise[c];
        }
        ss = next;
        rep.iterations = it + 1;
        let changed = if last.is_empty() { n } else { (0..n).filter(|c| land[*c] && down[*c] != last[*c]).count() };
        let land_n = land.iter().filter(|l| **l).count().max(1);
        rep.unsettled = if last.is_empty() { 1.0 } else { changed as f64 / land_n as f64 };
        last = down;
        if rep.unsettled < 1e-3 {
            break;
        }
    }
    // the highest ground keeps its height (the top thousandth of the land)
    let mut tops: Vec<f64> = (0..n).filter(|c| land[*c]).map(|c| ss[c]).collect();
    let rank = ((tops.len() as f64 * 0.999) as usize).min(tops.len() - 1);
    let top = tops.select_nth_unstable_by(rank, |a, b| a.total_cmp(b)).1.max(1e-12);
    let k = peak / top;
    let s = spec.strength.clamp(0.0, 1.0);
    for c in 0..n {
        if land[c] {
            z[c] = ((1.0 - s) * z[c] + s * (ss[c] * k).min(peak * 1.2)).max(1.0);
        }
    }
    if spec.measure {
        rep.after = mean_median(z, land, g);
        rep.concavity = concavity(g, z, land);
        rep.hack = hack(g, z, land);
    }
    rep.ms = t0.elapsed().as_secs_f64() * 1000.0;
    rep
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A round continent on a coarse globe, highest along a ridge.
    fn continent(g: &Globe) -> (Vec<f64>, Vec<bool>, Vec<f64>) {
        let n = g.w * g.h;
        let mut z = vec![-1000.0; n];
        let mut land = vec![false; n];
        let mut up = vec![0.0; n];
        for c in 0..n {
            let (lon, lat) = ((c % g.w) as f64 * 360.0 / g.w as f64 - 180.0, g.lat(c / g.w));
            let r = (lon.powi(2) + (lat - 10.0).powi(2)).sqrt();
            if r < 30.0 {
                land[c] = true;
                // a ridge across the middle and a little roughness
                let ridge = (-((lat - 10.0 - 0.3 * lon) / 6.0).powi(2)).exp();
                let rough = ((lon * 1.7).sin() * (lat * 2.3).cos()).abs() * 0.15;
                up[c] = (1.0 - r / 30.0) * 0.6 + ridge + rough;
                z[c] = 4000.0 * up[c] / 1.75 + 50.0;
            }
        }
        (z, land, up)
    }

    #[test]
    fn carved_land_drains_to_the_sea_with_concave_rivers() {
        let g = Globe { w: 360, h: 180, radius_m: 6.371e6 };
        let (mut z, land, up) = continent(&g);
        let z0 = z.clone();
        let rep = carve(&g, &mut z, &land, &up, &Spec { strength: 1.0, ..Spec::default() });
        println!("{rep:?}");
        // the sea and the coast stay
        for c in 0..z.len() {
            assert_eq!(land[c], z0[c] > 0.0);
            if !land[c] {
                assert_eq!(z[c], z0[c]);
            }
        }
        // it settled, and every land place has a lower place to drain to
        assert!(rep.unsettled < 0.05, "{rep:?}");
        for c in (0..z.len()).filter(|c| land[*c]) {
            assert!(g.around(c).any(|(x, _)| !land[x] || z[x] < z[c]), "a pit at {c}");
        }
        // the highest ground keeps about its height
        let peak0 = z0.iter().copied().fold(0.0, f64::max);
        let peak = z.iter().copied().fold(0.0, f64::max);
        assert!(peak <= peak0 * 1.2 + 1e-9 && peak > peak0 * 0.9, "{peak} {peak0}");
        // concave rivers (the uplift falls off towards the coast here, which
        // makes them more concave than the area exponent alone)
        let theta = rep.concavity.expect("channels");
        assert!(theta > 0.3 && theta < 1.2, "θ = {theta}");
        // the network as on Earth: the longest stream grows as about the
        // square root of the area (Hack's law, h ≈ 0.5–0.6)
        let h = rep.hack.expect("channels");
        assert!((0.45..=0.7).contains(&h), "h = {h}");
        // most of the land is low, a little of it high (as on Earth: the
        // mean above the median), and lower than the uplift alone made it
        assert!(rep.after[0] > rep.after[1], "{rep:?}");
        assert!(rep.after[1] < rep.before[1], "{rep:?}");
    }

    #[test]
    fn under_even_uplift_the_concavity_is_the_area_exponent() {
        let g = Globe { w: 360, h: 180, radius_m: 6.371e6 };
        let (mut z, land, _) = continent(&g);
        let up: Vec<f64> = land.iter().map(|l| if *l { 1.0 } else { 0.0 }).collect();
        for m in [0.4, 0.5] {
            let rep = carve(&g, &mut z, &land, &up, &Spec { m, strength: 1.0, iterations: 12, measure: true });
            let theta = rep.concavity.unwrap();
            assert!((theta - m).abs() < 0.03, "m = {m}, θ = {theta}");
        }
    }

    #[test]
    fn no_strength_changes_nothing() {
        let g = Globe { w: 90, h: 45, radius_m: 6.371e6 };
        let (mut z, land, up) = continent(&g);
        let z0 = z.clone();
        carve(&g, &mut z, &land, &up, &Spec { strength: 0.0, ..Spec::default() });
        assert_eq!(z, z0);
    }

    #[test]
    fn the_table_of_neighbours_is_the_globe_s() {
        let g = Globe { w: 36, h: 18, radius_m: 6.371e6 };
        let ring = Ring::new(&g);
        for c in 0..g.w * g.h {
            let a: Vec<(usize, f64)> = g.around(c).collect();
            let b: Vec<(usize, f64)> = ring.around(c).collect();
            assert_eq!(a.len(), b.len());
            for ((x, d), (y, e)) in a.iter().zip(&b) {
                assert_eq!(x, y);
                assert!((d - e).abs() < 1e-6 * d, "{d} {e}");
            }
            assert!((g.area(c) - ring.area(c)).abs() < 1e-6 * g.area(c));
        }
    }
}
