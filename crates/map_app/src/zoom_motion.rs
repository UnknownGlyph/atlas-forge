//! Eased movement of the two views.
//!
//! A wheel turn or a zoom button adds to the zoom a view still owes; a
//! critically damped spring pays it off, so steps of the wheel run into one
//! smooth movement, the view never overshoots, and a turn in the middle of
//! one continues from the speed it has. The point under the cursor stays
//! under it (`Camera2D::zoom_at`, `GlobeCamera::zoom_at`). Going to a place
//! (the selection, the whole map) is a flight along the path of van Wijk and
//! Nuij, "Smooth and efficient zooming and panning" (2003): out, across and
//! in again, at a speed that looks even to the eye.

use map_core::geom;
use map_render::camera::{Camera2D, GlobeCamera};

/// Time constant of the spring (s): about 95 % of a zoom in twice this.
const SMOOTH: f64 = 0.11;
/// Curvature of the flight path: how far out a long one goes.
const RHO: f64 = 1.42;

/// The zoom a view still owes, as the logarithm of its factor.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spring {
    left: f64,
    speed: f64,
    /// Screen offset of the point it zooms about (px from the view's centre).
    anchor: [f64; 2],
}

impl Spring {
    pub fn push(&mut self, factor: f64, anchor: [f64; 2]) {
        if factor.is_finite() && factor > 0.0 {
            self.left += factor.ln();
            self.anchor = anchor;
        }
    }

    pub fn active(&self) -> bool {
        self.left != 0.0
    }

    /// This frame's factor (1 at rest) after `dt` seconds.
    fn step(&mut self, dt: f64) -> f64 {
        if self.left == 0.0 {
            return 1.0;
        }
        let before = self.left;
        let omega = 2.0 / SMOOTH;
        let x = omega * dt.clamp(0.0, 0.05);
        let decay = 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x);
        let temp = (self.speed + omega * before) * dt.clamp(0.0, 0.05);
        self.speed = (self.speed - omega * temp) * decay;
        self.left = (before + temp) * decay;
        if self.left.signum() != before.signum() || (self.left.abs() < 4e-4 && self.speed.abs() < 8e-3) {
            self.left = 0.0;
            self.speed = 0.0;
        }
        (before - self.left).exp()
    }
}

/// A flight over the flat map (projected units and a visible width).
#[derive(Clone, Copy, Debug)]
struct Flight {
    from: [f64; 2],
    to: [f64; 2],
    /// The visible width at each end.
    widths: [f64; 2],
    /// Distance between the centres.
    far: f64,
    start: f64,
    secs: f64,
    length: f64,
    /// The path's phase at the start (`far` ≈ 0: a pure zoom).
    phase: f64,
}

impl Flight {
    fn new(from: [f64; 2], from_w: f64, to: [f64; 2], to_w: f64, now: f64) -> Self {
        let far = (to[0] - from[0]).hypot(to[1] - from[1]);
        let (w0, w1) = (from_w.max(1e-12), to_w.max(1e-12));
        let r2 = RHO * RHO;
        // without distance to cover it only zooms
        let (length, phase) = if far < 1e-6 * w0.min(w1) {
            ((w1 / w0).ln().abs() / RHO, 0.0)
        } else {
            // the paper's b₀ and b₁ and the path phases they give
            let b = |sign: f64, w: f64| (w1 * w1 - w0 * w0 + sign * r2 * r2 * far * far) / (2.0 * w * r2 * far);
            let phase = |b: f64| (-b + b.hypot(1.0)).ln();
            let (r0, r1) = (phase(b(1.0, w0)), phase(b(-1.0, w1)));
            (((r1 - r0) / RHO).max(0.0), r0)
        };
        Flight { from, to, widths: [w0, w1], far, start: now, secs: (length * 0.5).clamp(0.3, 1.1), length, phase }
    }

    /// The centre and visible width at `now`, and whether it has ended.
    fn at(&self, now: f64) -> ([f64; 2], f64, bool) {
        let t = ((now - self.start) / self.secs).clamp(0.0, 1.0);
        if t >= 1.0 {
            return (self.to, self.widths[1], true);
        }
        let s = smootherstep(t) * self.length;
        let [w0, w1] = self.widths;
        if self.far < 1e-6 * w0.min(w1) {
            let sign = if w1 >= w0 { 1.0 } else { -1.0 };
            return (self.to, w0 * (sign * RHO * s).exp(), false);
        }
        let k = (RHO * s + self.phase).tanh();
        let width = w0 * self.phase.cosh() / (RHO * s + self.phase).cosh();
        let along = w0 / (RHO * RHO) * (self.phase.cosh() * k - self.phase.sinh());
        let f = (along / self.far).clamp(0.0, 1.0);
        ([self.from[0] + (self.to[0] - self.from[0]) * f, self.from[1] + (self.to[1] - self.from[1]) * f], width, false)
    }
}

/// A turn of the globe with a change of its distance.
#[derive(Clone, Copy, Debug)]
struct Turn {
    from: GlobeCamera,
    to: GlobeCamera,
    start: f64,
    secs: f64,
}

impl Turn {
    fn at(&self, now: f64) -> (GlobeCamera, bool) {
        let t = ((now - self.start) / self.secs).clamp(0.0, 1.0);
        if t >= 1.0 {
            return (self.to, true);
        }
        let f = smootherstep(t);
        let (a, b) = (unit(self.from.center_lon, self.from.center_lat), unit(self.to.center_lon, self.to.center_lat));
        let angle = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0).acos();
        let (lon, lat) = if angle > std::f64::consts::PI - 0.02 {
            // opposite sides of the globe have no one great circle: round
            // by longitude, latitude along with it
            (self.from.center_lon + geom::wrap_lon(self.to.center_lon - self.from.center_lon) * f, self.from.center_lat + (self.to.center_lat - self.from.center_lat) * f)
        } else {
            let (ka, kb) = if angle < 1e-6 { (1.0 - f, f) } else { (((1.0 - f) * angle).sin() / angle.sin(), (f * angle).sin() / angle.sin()) };
            let p = [a[0] * ka + b[0] * kb, a[1] * ka + b[1] * kb, a[2] * ka + b[2] * kb];
            let n = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt().max(1e-9);
            (p[1].atan2(p[0]).to_degrees(), (p[2] / n).clamp(-1.0, 1.0).asin().to_degrees())
        };
        let dist = 1.0 + (self.from.dist - 1.0).max(1e-3).powf(1.0 - f) * (self.to.dist - 1.0).max(1e-3).powf(f);
        (GlobeCamera { center_lon: lon, center_lat: lat.clamp(-89.0, 89.0), dist, ..self.to }, false)
    }
}

fn unit(lon: f64, lat: f64) -> [f64; 3] {
    let (l, p) = (lon.to_radians(), lat.to_radians());
    [p.cos() * l.cos(), p.cos() * l.sin(), p.sin()]
}

fn smootherstep(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Movement under way in both views.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    flat: Spring,
    globe: Spring,
    flight: Option<Flight>,
    turn: Option<Turn>,
    /// The cameras as this left them, to see when something else moves one.
    flat_seen: Option<Camera2D>,
    globe_seen: Option<GlobeCamera>,
}

impl Motion {
    /// Stop everything (a new map, another view, a jump the user asked for).
    pub fn stop(&mut self) {
        *self = Motion { flat_seen: self.flat_seen, globe_seen: self.globe_seen, ..Default::default() };
    }

    /// A zoom of the flat map about a screen offset, taken in over the next moments.
    pub fn zoom_flat(&mut self, factor: f64, anchor: [f64; 2]) {
        self.flight = None;
        self.flat.push(factor, anchor);
    }

    /// As [`Motion::zoom_flat`] for the globe.
    pub fn zoom_globe(&mut self, factor: f64, anchor: [f64; 2]) {
        self.turn = None;
        self.globe.push(factor, anchor);
    }

    /// Grabbing the map ends a flight to somewhere else.
    pub fn cancel_flight(&mut self, kind: crate::view::ViewKind) {
        match kind {
            crate::view::ViewKind::Flat => self.flight = None,
            crate::view::ViewKind::Globe => self.turn = None,
        }
    }

    /// Fly the flat map to `centre` and `zoom` (the view is `width` px wide).
    pub fn fly_flat(&mut self, cam: &Camera2D, centre: [f64; 2], zoom: f64, width: f64, now: f64) {
        let width = width.max(1.0);
        self.flat = Spring::default();
        self.flight = Some(Flight::new(cam.center, width / cam.zoom, centre, width / zoom, now));
        self.flat_seen = Some(*cam);
    }

    /// Turn the globe to `to`.
    pub fn fly_globe(&mut self, cam: &GlobeCamera, to: GlobeCamera, now: f64) {
        self.globe = Spring::default();
        let (a, b) = (unit(cam.center_lon, cam.center_lat), unit(to.center_lon, to.center_lat));
        let angle = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0).acos();
        self.turn = Some(Turn { from: *cam, to: GlobeCamera { center_lon: geom::wrap_lon(to.center_lon), ..to }, start: now, secs: (0.35 + angle * 0.35).clamp(0.35, 1.2) });
        self.globe_seen = Some(*cam);
    }

    /// Whether the camera was moved since `seen_flat` by anything but this.
    fn flat_moved(&self, cam: &Camera2D) -> bool {
        self.flat_seen.is_some_and(|seen| seen != *cam)
    }

    /// Move the flat camera on by `dt` seconds; whether it is still moving.
    /// `width`: the view's width in pixels. Nothing happens (and the rest is
    /// dropped) when something else moved the camera since last frame.
    pub fn advance_flat(&mut self, cam: &mut Camera2D, width: f64, now: f64, dt: f64) -> bool {
        if self.flat_moved(cam) {
            self.flat = Spring::default();
            self.flight = None;
        }
        if let Some(f) = self.flight {
            let (centre, w, done) = f.at(now);
            cam.center = centre;
            cam.zoom = (width.max(1.0) / w).clamp(10.0, map_render::camera::MAX_ZOOM);
            if done {
                self.flight = None;
            }
        } else if self.flat.active() {
            let factor = self.flat.step(dt);
            cam.zoom_at(self.flat.anchor, factor);
        }
        self.flat_seen = Some(*cam);
        self.flight.is_some() || self.flat.active()
    }

    /// Record the camera after this frame's own panning, so that it does not
    /// look like something else's move.
    pub fn seen_flat(&mut self, cam: &Camera2D) {
        self.flat_seen = Some(*cam);
    }

    pub fn advance_globe(&mut self, cam: &mut GlobeCamera, size: [f64; 2], now: f64, dt: f64) -> bool {
        if self.globe_seen.is_some_and(|seen| seen != *cam) {
            self.globe = Spring::default();
            self.turn = None;
        }
        if let Some(t) = self.turn {
            let (to, done) = t.at(now);
            *cam = to;
            if done {
                self.turn = None;
            }
        } else if self.globe.active() {
            let factor = self.globe.step(dt);
            cam.zoom_at(self.globe.anchor, factor, size[0], size[1]);
        }
        self.globe_seen = Some(*cam);
        self.turn.is_some() || self.globe.active()
    }

    pub fn seen_globe(&mut self, cam: &GlobeCamera) {
        self.globe_seen = Some(*cam);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map_core::projection::Projection;

    const FRAME: f64 = 1.0 / 60.0;

    /// The zooms' logs summed, the largest of one frame, and the frames it took.
    fn run(s: &mut Spring, frames: usize) -> (f64, f64, usize) {
        let (mut sum, mut biggest, mut used) = (0.0, 0.0f64, 0);
        while s.active() && used < frames {
            let f = s.step(FRAME).ln();
            (sum, biggest, used) = (sum + f, biggest.max(f.abs()), used + 1);
        }
        (sum, biggest, used)
    }

    #[test]
    fn a_wheel_turn_is_paid_off_smoothly_and_exactly() {
        let mut s = Spring::default();
        s.push(1.5, [0.0, 0.0]);
        let (sum, biggest, used) = run(&mut s, 200);
        assert!((sum - 1.5f64.ln()).abs() < 1e-9, "{sum}");
        // no jump: the first frame is a small share of it, nothing overshoots
        assert!(biggest < 1.5f64.ln() * 0.2, "{biggest}");
        assert!(used as f64 * FRAME < 0.8, "{used} frames");
        assert_eq!(s.left, 0.0);
        // and a turn back arriving in the middle takes over without a jump
        let mut s = Spring::default();
        s.push(1.4, [0.0, 0.0]);
        let mut log = 0.0;
        for _ in 0..6 {
            log += s.step(FRAME).ln();
        }
        s.push(1.3, [0.0, 0.0]);
        let first = s.step(FRAME).ln();
        assert!(first.abs() < 0.12, "{first}");
        log += first;
        log += run(&mut s, 400).0;
        assert!((log - (1.4f64.ln() + 1.3f64.ln())).abs() < 1e-9, "{log}");
        // several quick turns the same way add up, out of the map too
        let mut s = Spring::default();
        let mut total = 0.0;
        for _ in 0..4 {
            s.push(0.8, [0.0, 0.0]);
            total += s.step(FRAME).ln();
        }
        total += run(&mut s, 500).0;
        assert!((total - 4.0 * 0.8f64.ln()).abs() < 1e-9 && !s.active(), "{total}");
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor() {
        let mut cam = Camera2D::new(Projection::EqualEarth);
        cam.zoom = 300.0;
        let anchor = [130.0, -70.0];
        let at = cam.screen_to_proj(anchor);
        let mut m = Motion::default();
        m.advance_flat(&mut cam, 1000.0, 0.0, FRAME);
        m.zoom_flat(3.0, anchor);
        let mut t = 0.0;
        for _ in 0..200 {
            t += FRAME;
            m.advance_flat(&mut cam, 1000.0, t, FRAME);
            let now = cam.screen_to_proj(anchor);
            assert!((now[0] - at[0]).abs() < 1e-6 && (now[1] - at[1]).abs() < 1e-6);
        }
        assert!((cam.zoom / 300.0 - 3.0).abs() < 1e-6, "{}", cam.zoom);
        assert!(!m.flat.active());
    }

    #[test]
    fn something_else_moving_the_camera_ends_the_motion() {
        let mut cam = Camera2D::new(Projection::EqualEarth);
        cam.zoom = 200.0;
        let mut m = Motion::default();
        m.advance_flat(&mut cam, 800.0, 0.0, FRAME);
        m.zoom_flat(2.0, [0.0, 0.0]);
        m.advance_flat(&mut cam, 800.0, FRAME, FRAME);
        assert!(m.flat.active());
        // (an action sets the camera directly)
        cam.zoom = 999.0;
        cam.center = [0.1, 0.2];
        let moving = m.advance_flat(&mut cam, 800.0, FRAME * 2.0, FRAME);
        assert!(!moving && cam.zoom == 999.0 && cam.center == [0.1, 0.2]);
        // the view's own panning in the frame is not "something else"
        m.zoom_flat(2.0, [0.0, 0.0]);
        m.advance_flat(&mut cam, 800.0, FRAME * 3.0, FRAME);
        cam.pan_px([5.0, 3.0]);
        m.seen_flat(&cam);
        assert!(m.advance_flat(&mut cam, 800.0, FRAME * 4.0, FRAME));
    }

    #[test]
    fn a_flight_goes_out_and_in_again_and_ends_where_asked() {
        let mut cam = Camera2D::new(Projection::EqualEarth);
        cam.center = [0.0, 0.0];
        cam.zoom = 500.0;
        let (to, zoom) = ([3.0, 1.0], 4000.0);
        let width = 1000.0;
        let mut m = Motion::default();
        m.advance_flat(&mut cam, width, 0.0, FRAME);
        m.fly_flat(&cam.clone(), to, zoom, width, 0.0);
        let (mut t, mut widest, mut steps) = (0.0, 0.0f64, 0);
        let (mut last, mut far) = (cam.center, f64::INFINITY);
        while m.advance_flat(&mut cam, width, t, FRAME) && steps < 400 {
            t += FRAME;
            steps += 1;
            widest = widest.max(width / cam.zoom);
            // it closes on the place, and not backwards
            let d = (cam.center[0] - to[0]).hypot(cam.center[1] - to[1]);
            assert!(d <= far + 1e-6, "{d} {far}");
            far = d;
            let step = (cam.center[0] - last[0]).hypot(cam.center[1] - last[1]);
            assert!(step < 1.0, "{step}");
            last = cam.center;
        }
        assert!((cam.center[0] - to[0]).abs() < 1e-9 && (cam.center[1] - to[1]).abs() < 1e-9);
        assert!((cam.zoom - zoom).abs() < 1e-6 && t < 1.3, "{} in {t}", cam.zoom);
        // further than either end of it, in the middle: out, then in
        assert!(widest > (width / 500.0).max(width / zoom) * 1.05, "{widest}");
        // a pure zoom is a pure zoom
        let mut cam = Camera2D::new(Projection::EqualEarth);
        cam.zoom = 100.0;
        cam.center = [1.0, 1.0];
        m.stop();
        m.fly_flat(&cam.clone(), [1.0, 1.0], 800.0, width, 0.0);
        let mut t = 0.0;
        while m.advance_flat(&mut cam, width, t, FRAME) {
            t += FRAME;
            assert!((cam.center[0] - 1.0).abs() < 1e-9 && (100.0..=800.0 + 1e-6).contains(&cam.zoom));
            assert!(t < 5.0);
        }
        assert!((cam.zoom - 800.0).abs() < 1e-6);
    }

    #[test]
    fn the_globe_turns_the_short_way_and_stops_there() {
        let from = GlobeCamera { center_lon: 170.0, center_lat: 10.0, dist: 3.0, ..Default::default() };
        let to = GlobeCamera { center_lon: -170.0, center_lat: -10.0, dist: 1.8, ..Default::default() };
        let mut m = Motion::default();
        let mut cam = from;
        m.advance_globe(&mut cam, [1000.0, 700.0], 0.0, FRAME);
        m.fly_globe(&from, to, 0.0);
        let (mut t, mut lons) = (0.0, vec![]);
        while m.advance_globe(&mut cam, [1000.0, 700.0], t, FRAME) {
            t += FRAME;
            lons.push(cam.center_lon);
            assert!(t < 5.0);
        }
        // across the date line, never over the far side (0°)
        assert!(lons.iter().all(|l| l.abs() > 160.0), "{lons:?}");
        assert!((geom::wrap_lon(cam.center_lon - to.center_lon)).abs() < 1e-6 && (cam.center_lat - to.center_lat).abs() < 1e-6);
        assert!((cam.dist - 1.8).abs() < 1e-9);
    }
}
