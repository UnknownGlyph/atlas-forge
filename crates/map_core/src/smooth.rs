//! Smooth lines. A border or coast the program makes (the new-world
//! wizard, generation inside a loop, a model asked for natural shapes) is
//! kept as a polyline but drawn as the centripetal Catmull–Rom spline
//! through its points (Yuksel, Schaefer & Keyser 2011, "Parameterization
//! and applications of Catmull–Rom curves": no cusps and no loops within a
//! segment, and it stays close to the polyline). The curve is sampled as
//! finely as the scale it is seen at needs, so straight pieces stay below
//! the drawing tolerance at every zoom; a finer tolerance gives more points
//! on the same curve, so the shape does not change while zooming.
//!
//! The points of the polyline are kept and the curve passes through them.
//! Lengths are measured with longitude scaled by the cosine of the line's
//! mean latitude, so a curve bends alike east–west and north–south.

use crate::geom::P2;

/// Most halvings of one segment (4096 pieces).
const DEPTH: u32 = 12;

/// The spline through `pts` (planar lon/lat degrees, unwrapped), sampled
/// so that no point of the curve is further than `tol` (degrees of
/// latitude) from the straight piece drawn for it. A line that ends where
/// it began is closed smoothly. With `near` (an unwrapped
/// `[west, south, east, north]` box), only segments that may reach the
/// box are refined and the others stay straight: a close view needs the
/// fine curve only where it looks.
pub fn spline(pts: &[P2], tol: f64, near: Option<[f64; 4]>) -> Vec<P2> {
    let n = pts.len();
    if n < 3 || tol.is_nan() || tol <= 0.0 {
        return pts.to_vec();
    }
    let mean_lat = pts.iter().map(|p| p[1]).sum::<f64>() / n as f64;
    let k = mean_lat.to_radians().cos().clamp(0.05, 1.0);
    let q: Vec<P2> = pts.iter().map(|p| [p[0] * k, p[1]]).collect();
    let closed = q[0] == q[n - 1];
    let at = |i: isize| -> P2 {
        if closed {
            // the ring without its repeated last point
            let m = (n - 1) as isize;
            q[i.rem_euclid(m) as usize]
        } else if i < 0 {
            [2.0 * q[0][0] - q[1][0], 2.0 * q[0][1] - q[1][1]]
        } else if i as usize >= n {
            [2.0 * q[n - 1][0] - q[n - 2][0], 2.0 * q[n - 1][1] - q[n - 2][1]]
        } else {
            q[i as usize]
        }
    };
    let near = near.map(|b| [b[0] * k, b[1], b[2] * k, b[3]]);
    let mut out: Vec<P2> = Vec::with_capacity(n * 2);
    out.push(q[0]);
    for i in 0..n - 1 {
        let (p1, p2) = (q[i], q[i + 1]);
        let reach = dist(p1, p2) * 0.3;
        let wanted = near.is_none_or(|b| {
            p1[0].min(p2[0]) - reach <= b[2] && p1[0].max(p2[0]) + reach >= b[0] && p1[1].min(p2[1]) - reach <= b[3] && p1[1].max(p2[1]) + reach >= b[1]
        });
        if !wanted || dist(p1, p2) <= tol {
            out.push(p2);
            continue;
        }
        let seg = Segment::new(at(i as isize - 1), p1, p2, at(i as isize + 2));
        refine(&seg, seg.t1, p1, seg.t2, p2, tol, 0, &mut out);
    }
    out.into_iter().map(|p| [p[0] / k, p[1]]).collect()
}

/// A natural outline from a coarse one (a model's polygon, a loop drawn
/// quickly): the shape above a fortieth of its length is kept, and below
/// that each segment is split again and again with its middle pushed
/// sideways by up to `rough` of the segment (midpoint displacement, the
/// classic fractal coast), down to a five-hundredth of the length. The
/// same outline and `seed` give the same result. Draw the result as a
/// smooth line ([`spline`]) to hide the last straight pieces.
pub fn natural(pts: &[crate::geom::LonLat], closed: bool, rough: f64, seed: u64) -> Vec<crate::geom::LonLat> {
    use crate::geom::{lon_delta, wrap_lon, LonLat};
    if pts.len() < 2 {
        return pts.to_vec();
    }
    // longitudes continuous along the line, lengths east–west scaled
    let mut un: Vec<P2> = vec![[pts[0].lon, pts[0].lat]];
    for q in &pts[1..] {
        let prev = un[un.len() - 1];
        un.push([prev[0] + lon_delta(prev[0], q.lon), q.lat]);
    }
    if closed {
        let (first, last) = (un[0], un[un.len() - 1]);
        un.push([last[0] + lon_delta(last[0], first[0]), first[1]]);
    }
    let len = |a: P2, b: P2| {
        let k = ((a[1] + b[1]) * 0.5).to_radians().cos().max(0.05);
        ((b[0] - a[0]) * k).hypot(b[1] - a[1])
    };
    let total: f64 = un.windows(2).map(|w| len(w[0], w[1])).sum();
    let (keep, step) = (total / 40.0, total / 500.0);
    let mut rng = crate::sample::Rng::new(seed);
    #[allow(clippy::too_many_arguments)]
    fn split(rng: &mut crate::sample::Rng, a: P2, b: P2, keep: f64, step: f64, rough: f64, len: &dyn Fn(P2, P2) -> f64, out: &mut Vec<P2>) {
        let l = len(a, b);
        if l <= step {
            return;
        }
        let k = ((a[1] + b[1]) * 0.5).to_radians().cos().max(0.05);
        let off = if l > keep { 0.0 } else { rough * rng.range(-1.0, 1.0) };
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let m = [(a[0] + b[0]) * 0.5 - dy * off / k, ((a[1] + b[1]) * 0.5 + dx * k * off).clamp(-89.9, 89.9)];
        split(rng, a, m, keep, step, rough, len, out);
        out.push(m);
        split(rng, m, b, keep, step, rough, len, out);
    }
    let mut out: Vec<P2> = vec![un[0]];
    for w in un.windows(2) {
        split(&mut rng, w[0], w[1], keep, step, rough, &len, &mut out);
        out.push(w[1]);
    }
    if closed {
        out.pop();
    }
    out.into_iter().map(|p| LonLat::new(wrap_lon(p[0]), p[1])).collect()
}

fn dist(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Distance of `p` from the segment `a`–`b`.
fn off_chord(p: P2, a: P2, b: P2) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    if l2 == 0.0 {
        return dist(p, a);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0);
    dist(p, [a[0] + dx * t, a[1] + dy * t])
}

/// One centripetal Catmull–Rom segment, from `p1` (at `t1`) to `p2` (at `t2`).
struct Segment {
    p: [P2; 4],
    t0: f64,
    t1: f64,
    t2: f64,
    t3: f64,
}

impl Segment {
    fn new(p0: P2, p1: P2, p2: P2, p3: P2) -> Self {
        // knots spaced by the square root of the chord (centripetal);
        // repeated points get a sliver of spacing
        let step = |a: P2, b: P2| dist(a, b).sqrt().max(1e-12);
        let t0 = 0.0;
        let t1 = t0 + step(p0, p1);
        let t2 = t1 + step(p1, p2);
        let t3 = t2 + step(p2, p3);
        Segment { p: [p0, p1, p2, p3], t0, t1, t2, t3 }
    }

    /// The point at `t` (Barry–Goldman pyramid).
    fn at(&self, t: f64) -> P2 {
        let lerp = |a: P2, b: P2, ta: f64, tb: f64| -> P2 {
            let u = (t - ta) / (tb - ta);
            [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]
        };
        let [p0, p1, p2, p3] = self.p;
        let a1 = lerp(p0, p1, self.t0, self.t1);
        let a2 = lerp(p1, p2, self.t1, self.t2);
        let a3 = lerp(p2, p3, self.t2, self.t3);
        let b1 = lerp(a1, a2, self.t0, self.t2);
        let b2 = lerp(a2, a3, self.t1, self.t3);
        lerp(b1, b2, self.t1, self.t2)
    }
}

/// Push the curve from `pa` (at `ta`, already pushed) to `pb` (at `tb`),
/// halving while a quarter, the middle or three quarters of the way is
/// further than `tol` from the straight piece.
#[allow(clippy::too_many_arguments)]
fn refine(seg: &Segment, ta: f64, pa: P2, tb: f64, pb: P2, tol: f64, depth: u32, out: &mut Vec<P2>) {
    let tm = (ta + tb) * 0.5;
    let pm = seg.at(tm);
    let far = depth < DEPTH
        && [pm, seg.at((ta + tm) * 0.5), seg.at((tm + tb) * 0.5)].iter().any(|p| off_chord(*p, pa, pb) > tol);
    if far {
        refine(seg, ta, pa, tm, pm, tol, depth + 1, out);
        refine(seg, tm, pm, tb, pb, tol, depth + 1, out);
    } else {
        out.push(pb);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wiggle() -> Vec<P2> {
        (0..12).map(|i| [i as f64 * 0.5, if i % 2 == 0 { 0.0 } else { 0.4 }]).collect()
    }

    #[test]
    fn the_curve_keeps_the_points_and_the_tolerance() {
        let pts = wiggle();
        for tol in [1e-2, 1e-4, 1e-6] {
            let s = spline(&pts, tol, None);
            for p in &pts {
                assert!(s.iter().any(|q| q == p || dist(*q, *p) < 1e-12), "{p:?} kept at {tol}");
            }
            // a finer sampling lies on the same curve: every fine point is
            // within the coarse tolerance of the coarse polyline
            let fine = spline(&pts, tol / 10.0, None);
            let worst = fine.iter().map(|p| s.windows(2).map(|w| off_chord(*p, w[0], w[1])).fold(f64::INFINITY, f64::min)).fold(0.0, f64::max);
            assert!(worst <= tol * 1.05, "{tol}: {worst}");
            assert!(fine.len() > s.len());
        }
        // a straight line stays straight and needs no points
        let straight: Vec<P2> = (0..5).map(|i| [i as f64, i as f64 * 0.5]).collect();
        assert_eq!(spline(&straight, 1e-6, None).len(), 5);
    }

    #[test]
    fn a_close_view_refines_only_what_it_sees() {
        let pts = wiggle();
        let all = spline(&pts, 1e-5, None);
        let part = spline(&pts, 1e-5, Some([2.4, -0.1, 2.6, 0.5]));
        assert!(part.len() < all.len() / 3, "{} of {}", part.len(), all.len());
        // where it looks, the same points
        let inside = |v: &[P2]| v.iter().filter(|p| (2.45..=2.55).contains(&p[0])).count();
        assert_eq!(inside(&part), inside(&all));
    }

    #[test]
    fn a_natural_outline_keeps_the_shape_and_adds_detail() {
        use crate::geom::LonLat;
        let square = [LonLat::new(0.0, 0.0), LonLat::new(10.0, 0.0), LonLat::new(10.0, 10.0), LonLat::new(0.0, 10.0)];
        let a = natural(&square, true, 0.2, 7);
        assert_eq!(a, natural(&square, true, 0.2, 7), "the same each time");
        assert_ne!(a, natural(&square, true, 0.2, 8));
        assert!(a.len() > 200, "{}", a.len());
        // the corners are kept, and no point strays far from the square
        for c in &square {
            assert!(a.contains(c));
        }
        assert!(a.iter().all(|p| p.lon > -1.5 && p.lon < 11.5 && p.lat > -1.5 && p.lat < 11.5));
        let area = crate::geom::signed_area(&a.iter().map(|p| [p.lon, p.lat]).collect::<Vec<_>>()).abs();
        assert!((area / 100.0 - 1.0).abs() < 0.12, "{area}");
    }

    #[test]
    fn a_ring_closes_without_a_corner() {
        let ring: Vec<P2> = (0..=8).map(|i| {
            let a = std::f64::consts::TAU * (i % 8) as f64 / 8.0;
            [a.cos(), a.sin()]
        }).collect();
        let s = spline(&ring, 1e-4, None);
        // round, not an octagon: every point near the unit circle
        assert!(s.iter().all(|p| (p[0].hypot(p[1]) - 1.0).abs() < 0.02), "{s:?}");
        // the turn at the first point is as gentle as anywhere else
        let turn = |a: P2, b: P2, c: P2| {
            let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
            (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]).abs()
        };
        let m = s.len();
        let at_start = turn(s[m - 2], s[0], s[1]);
        let most = s.windows(3).map(|w| turn(w[0], w[1], w[2])).fold(0.0, f64::max);
        assert!(at_start <= most * 1.5 + 1e-9, "{at_start} vs {most}");
    }
}
