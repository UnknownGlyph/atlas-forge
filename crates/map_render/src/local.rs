//! Close views. The shared geometry ([`crate::tess`]) keeps its vertices
//! as 32-bit degrees and is projected on the GPU, which holds to about a
//! metre: fine for the whole map, not for a street. Close up, the part of
//! the map around the view is built again on the CPU in 64-bit arithmetic,
//! already projected and relative to a point near the view (the frame's
//! origin), so the GPU only shifts and scales small numbers and nothing
//! jitters down to centimetres. Smooth borders and curves are sampled to a
//! fraction of a pixel there, so their straight pieces show only at the
//! closest zoom. The scene covers a window a few times the view and is
//! built again when the view leaves it or the zoom changes much.
//!
//! On the flat map the local coordinates are the projection's units
//! relative to the origin; on the globe, a gnomonic (tangent-plane) map
//! around the origin in planet radii, from which the shader works out
//! each point's position relative to the eye without large numbers.

use crate::tess::{self, class, FillVertex, LineInstance};
use geo::{BooleanOps, Coord, LineString, MultiPolygon, Polygon, Rect};
use glam::DVec3;
use map_core::doc::Document;
use map_core::geom::{self, LonLat, P2};
use map_core::projection::{self, Projection};
use map_core::topo::{EdgeId, FaceId, BACKGROUND};
use std::collections::HashSet;
use std::time::Instant;

/// Where a close view's coordinates are measured from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Frame {
    /// The flat map: longitude relative to `lon0`, projected, less `origin`.
    Flat { proj: Projection, lon0: f64, origin: [f64; 2] },
    /// The globe: a gnomonic map around the unit vector `o`, with `e` and
    /// `n` pointing east and north there.
    Globe { o: [f64; 3], e: [f64; 3], n: [f64; 3] },
}

impl Frame {
    /// A flat-map frame with its origin at `centre`.
    pub fn flat(proj: Projection, lon0: f64, centre: LonLat) -> Self {
        Frame::Flat { proj, lon0, origin: proj.forward_deg(geom::wrap_lon(centre.lon - lon0), centre.lat) }
    }

    /// A globe frame with its origin at `centre`.
    pub fn globe(centre: LonLat) -> Self {
        let (l, p) = (centre.lon.to_radians(), centre.lat.to_radians());
        let o = projection::sphere_pos(centre.lon, centre.lat);
        let e = [l.cos(), 0.0, -l.sin()];
        let n = [-p.sin() * l.sin(), p.cos(), -p.sin() * l.cos()];
        Frame::Globe { o, e, n }
    }

    /// The longitude the frame's windows are given in, less the absolute
    /// one: `lon0` on the flat map (windows are relative), 0 on the globe.
    pub fn lon_shift(&self) -> f64 {
        match self {
            Frame::Flat { lon0, .. } => *lon0,
            Frame::Globe { .. } => 0.0,
        }
    }

    /// The local coordinates of a point given in the frame's longitudes.
    pub fn local(&self, x: f64, lat: f64) -> [f64; 2] {
        match self {
            Frame::Flat { proj, origin, .. } => {
                let p = proj.forward_deg(x, lat);
                [p[0] - origin[0], p[1] - origin[1]]
            }
            Frame::Globe { o, e, n } => {
                let (o, e, n) = (DVec3::from_array(*o), DVec3::from_array(*e), DVec3::from_array(*n));
                let p = DVec3::from_array(projection::sphere_pos(x, lat));
                let v = p / p.dot(o).max(1e-6) - o;
                [v.dot(e), v.dot(n)]
            }
        }
    }

    /// The point at local coordinates `q` (inverse of [`Self::local`]),
    /// with an absolute longitude.
    pub fn lonlat(&self, q: [f64; 2]) -> Option<LonLat> {
        match self {
            Frame::Flat { proj, lon0, origin } => {
                let ll = proj.inverse_deg(q[0] + origin[0], q[1] + origin[1])?;
                Some(LonLat::new(geom::wrap_lon(ll[0] + lon0), ll[1]))
            }
            Frame::Globe { o, e, n } => {
                let p = DVec3::from_array(*o) + DVec3::from_array(*e) * q[0] + DVec3::from_array(*n) * q[1];
                let ll = projection::sphere_to_lonlat(p.to_array());
                Some(LonLat::new(ll[0], ll[1]))
            }
        }
    }
}

/// What to build: around which frame, over which window (`[west, south,
/// east, north]` in the frame's longitudes) and how finely (degrees).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    pub frame: Frame,
    pub window: [f64; 4],
    pub tol: f64,
}

impl Request {
    /// The window in absolute longitudes.
    fn absolute(&self) -> [f64; 4] {
        let s = self.frame.lon_shift();
        [self.window[0] + s, self.window[1], self.window[2] + s, self.window[3]]
    }

    /// Does the window contain the box `b` (frame longitudes)?
    pub fn contains(&self, b: [f64; 4]) -> bool {
        b[0] >= self.window[0] && b[2] <= self.window[2] && b[1] >= self.window[1] && b[3] <= self.window[3]
    }

    /// The turns (multiples of 360°) that bring planar points whose
    /// longitudes span `w..e` (absolute, unwrapped) over the window, given
    /// as the shift to add to absolute longitudes to get the frame's.
    fn turns(&self, w: f64, e: f64) -> Vec<f64> {
        let s = self.frame.lon_shift();
        let (a, b) = (w - s, e - s);
        let k0 = (((self.window[0] + self.window[2]) * 0.5 - (a + b) * 0.5) / 360.0).round() * 360.0;
        [k0 - 360.0, k0, k0 + 360.0].into_iter().filter(|k| a + k <= self.window[2] && b + k >= self.window[0]).map(|k| k - s).collect()
    }
}

/// The geometry of a close view, in the frame's local coordinates.
#[derive(Clone, Debug, Default)]
pub struct LocalGeometry {
    /// The window's background (the sea's colour, slot 0).
    pub ocean: Vec<FillVertex>,
    pub fill: Vec<FillVertex>,
    pub lines: Vec<LineInstance>,
    /// Faces drawn, and the time it took (ms).
    pub faces: usize,
    pub ms: f64,
}

fn overlaps(b: &[f64; 4], w: &[f64; 4]) -> bool {
    b[1] <= w[3] && b[3] >= w[1] && [-360.0, 0.0, 360.0].iter().any(|k| b[0] + k <= w[2] && b[2] + k >= w[0])
}

/// Sutherland–Hodgman clip of a ring to a box (exact inside the box; the
/// parts outside become runs along its sides, which the boolean
/// intersection afterwards removes).
fn clip_ring(ring: &[P2], b: [f64; 4]) -> Vec<P2> {
    let mut pts = ring.to_vec();
    for (axis, bound, keep_below) in [(0, b[0], false), (0, b[2], true), (1, b[1], false), (1, b[3], true)] {
        if pts.is_empty() {
            break;
        }
        let inside = |p: &P2| if keep_below { p[axis] <= bound } else { p[axis] >= bound };
        let mut out = Vec::with_capacity(pts.len());
        for i in 0..pts.len() {
            let (a, c) = (pts[i], pts[(i + 1) % pts.len()]);
            let (ia, ic) = (inside(&a), inside(&c));
            if ia {
                out.push(a);
            }
            if ia != ic {
                let t = (bound - a[axis]) / (c[axis] - a[axis]);
                out.push([a[0] + (c[0] - a[0]) * t, a[1] + (c[1] - a[1]) * t]);
            }
        }
        pts = out;
    }
    pts
}

fn line_string(ring: &[P2]) -> LineString<f64> {
    LineString::from(ring.iter().map(|p| Coord { x: p[0], y: p[1] }).collect::<Vec<_>>())
}

/// Build the close view of `doc` for `req`. `slot` gives each face's
/// colour slot (the shared scene's), faces without one are not drawn.
pub fn build(doc: &Document, req: &Request, slot: &dyn Fn(FaceId) -> Option<u32>) -> LocalGeometry {
    let t0 = Instant::now();
    let mut g = LocalGeometry::default();
    let abs = req.absolute();
    let w = req.window;
    // the background, as a few cells so it follows the projection
    let steps = 4;
    for i in 0..steps {
        for j in 0..steps {
            let x = |k: usize| w[0] + (w[2] - w[0]) * k as f64 / steps as f64;
            let y = |k: usize| w[1] + (w[3] - w[1]) * k as f64 / steps as f64;
            let c = [[x(i), y(j)], [x(i + 1), y(j)], [x(i + 1), y(j + 1)], [x(i), y(j + 1)]].map(|p| req.frame.local(p[0], p[1]));
            for p in [c[0], c[1], c[2], c[0], c[2], c[3]] {
                g.ocean.push(FillVertex { ll: [p[0] as f32, p[1] as f32], slot: 0 });
            }
        }
    }
    // a little beyond the window, so the clip's runs along the window's
    // sides never show
    let (mx, my) = ((w[2] - w[0]) * 0.05, (w[3] - w[1]) * 0.05);
    let wider = [w[0] - mx, w[1] - my, w[2] + mx, w[3] + my];
    let window = Rect::new(Coord { x: w[0], y: w[1] }, Coord { x: w[2], y: w[3] }).to_polygon();
    for (fid, face) in doc.topo.faces.iter() {
        if *fid == BACKGROUND || !overlaps(&face.bbox, &abs) {
            continue;
        }
        let Some(s) = slot(*fid) else { continue };
        let (outer, holes) = doc.topo.face_planar_display(*fid, req.tol, Some(abs));
        if outer.len() < 3 {
            continue;
        }
        let ob = geom::bbox(&outer);
        for k in req.turns(ob[0], ob[2]) {
            let shifted = |r: &[P2]| -> Vec<P2> { r.iter().map(|p| [p[0] + k, p[1]]).collect() };
            let o = clip_ring(&shifted(&outer), wider);
            if o.len() < 3 {
                continue;
            }
            let hs: Vec<LineString<f64>> = holes.iter().map(|h| {
                // a hole is near its outer ring: bring it to the same turn
                let hb = geom::bbox(h);
                let kk = k + ((ob[0] + ob[2] - hb[0] - hb[2]) * 0.5 / 360.0).round() * 360.0;
                clip_ring(&h.iter().map(|p| [p[0] + kk, p[1]]).collect::<Vec<_>>(), wider)
            }).filter(|h| h.len() >= 3).map(|h| line_string(&h)).collect();
            let poly = Polygon::new(line_string(&o), hs);
            let cut: MultiPolygon<f64> = poly.intersection(&window);
            for piece in cut.0 {
                triangulate(&piece, &req.frame, s, &mut g.fill);
            }
            g.faces += 1;
        }
    }
    // boundaries
    for (_, e) in doc.topo.edges.iter() {
        if !overlaps(&e.bbox, &abs) || doc.topo.on_pole(e) {
            continue;
        }
        let Some(cls) = tess::edge_class(doc, e.left, e.right) else { continue };
        push_line(&doc.topo.edge_display(e, req.tol, Some(abs)), req, cls, &mut g.lines);
    }
    // rivers (routes and rivers in a layer are drawn with the overlay)
    for (id, r) in doc.rivers.iter().filter(|(id, r)| r.route.is_none() && !r.hidden && doc.group_of_id(**id).is_none()) {
        let pts = match doc.curves.get(id) {
            Some(c) => c.flatten_near(req.tol, abs),
            None => geom::unwrap_path(&r.pts, None),
        };
        push_line(&pts, req, class::RIVER, &mut g.lines);
    }
    g.ms = t0.elapsed().as_secs_f64() * 1e3;
    g
}

/// Triangles of one clipped piece (window longitudes), in local coordinates.
fn triangulate(piece: &Polygon<f64>, frame: &Frame, slot: u32, out: &mut Vec<FillVertex>) {
    let mut data: Vec<f64> = Vec::new();
    let mut holes = Vec::new();
    for (k, ring) in std::iter::once(piece.exterior()).chain(piece.interiors()).enumerate() {
        if k > 0 {
            holes.push(data.len() / 2);
        }
        let n = ring.0.len().saturating_sub(1);
        for c in &ring.0[..n] {
            data.extend([c.x, c.y]);
        }
    }
    let Ok(idx) = earcutr::earcut(&data, &holes, 2) else { return };
    let local: Vec<[f64; 2]> = data.as_chunks::<2>().0.iter().map(|p| frame.local(p[0], p[1])).collect();
    for i in idx {
        let p = local[i];
        out.push(FillVertex { ll: [p[0] as f32, p[1] as f32], slot });
    }
}

/// A line (absolute longitudes, unwrapped) clipped to the window and put
/// in local coordinates.
fn push_line(pts: &[P2], req: &Request, cls: u32, out: &mut Vec<LineInstance>) {
    if pts.len() < 2 {
        return;
    }
    let b = geom::bbox(pts);
    let w = req.window;
    for k in req.turns(b[0], b[2]) {
        for s in pts.windows(2) {
            let (a, c) = ([s[0][0] + k, s[0][1]], [s[1][0] + k, s[1][1]]);
            // Liang–Barsky
            let (dx, dy) = (c[0] - a[0], c[1] - a[1]);
            let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
            let mut keep = true;
            for (p, q) in [(-dx, a[0] - w[0]), (dx, w[2] - a[0]), (-dy, a[1] - w[1]), (dy, w[3] - a[1])] {
                if p == 0.0 {
                    if q < 0.0 {
                        keep = false;
                    }
                    continue;
                }
                let r = q / p;
                if p < 0.0 {
                    t0 = t0.max(r);
                } else {
                    t1 = t1.min(r);
                }
            }
            if !keep || t0 > t1 {
                continue;
            }
            let p0 = req.frame.local(a[0] + dx * t0, a[1] + dy * t0);
            let p1 = req.frame.local(a[0] + dx * t1, a[1] + dy * t1);
            out.push(LineInstance { p0: [p0[0] as f32, p0[1] as f32], p1: [p1[0] as f32, p1[1] as f32], class: cls, _pad: 0 });
        }
    }
}

/// The given edges as lines of class `cls` (another layer's boundaries).
pub fn edge_lines(doc: &Document, edges: impl IntoIterator<Item = EdgeId>, req: &Request, cls: u32) -> Vec<LineInstance> {
    let abs = req.absolute();
    let mut out = Vec::new();
    for id in edges {
        if let Some(e) = doc.topo.edges.get(&id).filter(|e| overlaps(&e.bbox, &abs) && !doc.topo.on_pole(e)) {
            push_line(&doc.topo.edge_display(e, req.tol, Some(abs)), req, cls, &mut out);
        }
    }
    out
}

/// The outline of a set of faces (the selection, the hovered face).
pub fn outline_lines(doc: &Document, faces: &HashSet<FaceId>, req: &Request, cls: u32) -> Vec<LineInstance> {
    edge_lines(doc, tess::bounding_edges(doc, faces), req, cls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_coordinates_are_exact_both_ways() {
        let centre = LonLat::new(116.391_234_5, 39.907_654_3);
        for frame in [Frame::flat(Projection::Mercator, 0.0, centre), Frame::flat(Projection::EqualEarth, 100.0, centre), Frame::globe(centre)] {
            let s = frame.lon_shift();
            // the origin is the centre
            let o = frame.local(centre.lon - s, centre.lat);
            assert!(o[0].abs() < 1e-15 && o[1].abs() < 1e-15, "{o:?}");
            // a point a metre east comes back where it was
            let east = LonLat::new(centre.lon + 1.0 / (111_320.0 * centre.lat.to_radians().cos()), centre.lat);
            let q = frame.local(east.lon - s, east.lat);
            let back = frame.lonlat(q).unwrap();
            assert!((back.lon - east.lon).abs() < 1e-11 && (back.lat - east.lat).abs() < 1e-11, "{frame:?}: {back:?}");
            // a centimetre further is still a centimetre in 32-bit local units
            let further = frame.local(east.lon - s + (east.lon - centre.lon) * 0.01, east.lat);
            let (a, b) = (q[0] as f32, further[0] as f32);
            let step = f64::from(b - a) / (further[0] - q[0]);
            assert!((step - 1.0).abs() < 1e-3, "{frame:?}: {step}");
        }
    }

    #[test]
    fn a_close_view_is_cut_to_its_window() {
        let ring = vec![LonLat::new(10.0, 10.0), LonLat::new(11.0, 10.0), LonLat::new(11.0, 11.0), LonLat::new(10.0, 11.0)];
        let (d, _) = map_core::overlay::apply(&Document::default(), &ring, map_core::overlay::DrawIntent::AddLand).unwrap();
        let centre = LonLat::new(10.0, 10.5);
        let frame = Frame::flat(Projection::Equirectangular, 0.0, centre);
        let req = Request { frame, window: [9.99, 10.49, 10.01, 10.51], tol: 1e-6 };
        let g = build(&d, &req, &|_| Some(1));
        assert_eq!(g.faces, 1);
        // the land covers the eastern half of the window, the coast runs north–south through the middle
        let x: Vec<f32> = g.fill.iter().map(|v| v.ll[0]).collect();
        let r = 0.01_f64.to_radians() as f32;
        assert!(x.iter().all(|x| *x >= -1e-9 && *x <= r * 1.0001), "{x:?}");
        assert!(!g.lines.is_empty() && g.lines.iter().all(|l| l.p0[0].abs() < 1e-9 && l.p1[0].abs() < 1e-9));
    }
}
