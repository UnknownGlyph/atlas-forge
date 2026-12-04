//! Close views on the map: when a pixel is less than [`CLOSE_M_PER_PX`]
//! metres, the part of the map around the view is built on the CPU in
//! 64-bit arithmetic (`map_render::local`) and drawn instead of the shared
//! geometry, so nothing jitters and smooth borders and curves stay smooth
//! down to the closest zoom. The scene covers a window three views wide
//! and is built again when the view leaves it, the zoom changes more than
//! twofold or the map changes; the overlays (selection, hover, another
//! layer's boundaries, a local view's changes) are built in the same
//! coordinates.

use crate::app::App;
use crate::view::ViewKind;
use map_core::geom::{self, LonLat};
use map_render::camera::Camera2D;
use map_render::gpu::{LineStyle, LocalFrameData, ViewUniform};
use map_render::local::{self, Frame, LocalGeometry, Request};
use map_render::tess::{class, LineInstance};
use std::collections::HashSet;
use std::sync::Arc;

/// Closer than this many metres to a pixel, the view is built on the CPU.
pub const CLOSE_M_PER_PX: f64 = 10.0;

/// A close view's geometry and what it was built for.
pub(crate) struct CloseView {
    req: Request,
    /// Pixels per radian it was built for.
    zoom: f64,
    /// The shared scene's geometry generation it was built from.
    source: u64,
    gen: u64,
    geometry: Arc<LocalGeometry>,
    /// The overlays in local coordinates, and the generations of the
    /// shared ones they were made from.
    overlay: (u64, (u64, Arc<Vec<LineInstance>>)),
    hover: (u64, (u64, Arc<Vec<LineInstance>>)),
}

/// What a frame of a close view draws with.
pub(crate) struct CloseFrame {
    pub uniform: ViewUniform,
    pub local: LocalFrameData,
    pub overlay: (u64, Arc<Vec<LineInstance>>),
    pub hover: (u64, Arc<Vec<LineInstance>>),
}

impl App {
    /// The close view of `kind` for a camera (`cam`, already scaled to
    /// physical pixels) and a viewport of `w` × `h` physical pixels, or
    /// None when the view is not that close.
    pub(crate) fn close_frame(&mut self, kind: ViewKind, cam: &Camera2D, w: f32, h: f32, styles: &[LineStyle]) -> Option<CloseFrame> {
        let slot = kind as usize;
        let (w64, h64) = (f64::from(w), f64::from(h));
        let px_per_rad = match kind {
            ViewKind::Flat => cam.zoom,
            ViewKind::Globe => self.globe.px_per_rad(w64, h64),
        };
        let metres = self.doc.radius() * 1000.0 / px_per_rad;
        // (ATLAS_CLOSE_OFF: the shared geometry at every zoom, to compare)
        if metres.is_nan() || metres >= CLOSE_M_PER_PX || w < 1.0 || h < 1.0 || std::env::var_os("ATLAS_CLOSE_OFF").is_some() {
            self.close[slot] = None;
            return None;
        }
        // what the view shows, in the frame's longitudes
        let (centre, seen) = match kind {
            ViewKind::Flat => {
                let centre = cam.screen_to_lonlat([0.0, 0.0])?;
                let corners: Vec<LonLat> = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].iter().filter_map(|d| cam.screen_to_lonlat([d[0] * w64, d[1] * h64])).collect();
                if corners.len() < 4 {
                    self.close[slot] = None;
                    return None;
                }
                let rel = |p: &LonLat| geom::wrap_lon(p.lon - cam.lon0);
                let c = rel(&centre);
                // longitudes continuous across the seam from the centre
                let xs: Vec<f64> = corners.iter().map(|p| c + geom::lon_delta(c, rel(p))).collect();
                let ys: Vec<f64> = corners.iter().map(|p| p.lat).collect();
                let b = [xs.iter().copied().fold(f64::INFINITY, f64::min), ys.iter().copied().fold(f64::INFINITY, f64::min), xs.iter().copied().fold(f64::NEG_INFINITY, f64::max), ys.iter().copied().fold(f64::NEG_INFINITY, f64::max)];
                (centre, b)
            }
            ViewKind::Globe => {
                let centre = LonLat::new(self.globe.center_lon, self.globe.center_lat);
                let half = (w64.hypot(h64) * 0.5 / px_per_rad).to_degrees();
                let across = half / centre.lat.to_radians().cos().max(0.01);
                (centre, [centre.lon - across, centre.lat - half, centre.lon + across, centre.lat + half])
            }
        };
        let geometry_gen = self.scene.geometry_gen;
        let same_frame = |r: &Request| match (r.frame, kind) {
            (Frame::Flat { proj, lon0, .. }, ViewKind::Flat) => proj == cam.proj && lon0 == cam.lon0,
            (Frame::Globe { .. }, ViewKind::Globe) => true,
            _ => false,
        };
        let fresh = self.close[slot].as_ref().is_some_and(|v| {
            v.source == geometry_gen && same_frame(&v.req) && v.req.contains(seen) && px_per_rad <= v.zoom * 2.0 && px_per_rad >= v.zoom * 0.5
        });
        if !fresh {
            let frame = match kind {
                ViewKind::Flat => Frame::flat(cam.proj, cam.lon0, centre),
                ViewKind::Globe => Frame::globe(centre),
            };
            // a view's size on each side, at most to the map's edges
            let (dx, dy) = (seen[2] - seen[0], seen[3] - seen[1]);
            let mut window = [seen[0] - dx, seen[1] - dy, seen[2] + dx, seen[3] + dy];
            window[1] = window[1].max(-90.0);
            window[3] = window[3].min(90.0);
            if kind == ViewKind::Flat {
                window[0] = window[0].max(-180.0);
                window[2] = window[2].min(180.0);
            }
            // fine enough for twice the zoom: a quarter of a pixel then
            let tol = (0.125 / px_per_rad).to_degrees();
            let req = Request { frame, window, tol };
            let scene = &self.scene;
            let geometry = local::build(&self.doc, &req, &|f| scene.slot_of(f));
            if std::env::var_os("ATLAS_PROFILE").is_some() {
                eprintln!("CLOSE {:.1} ms, {} faces, {} triangles, {} lines, {:.2} m/px", geometry.ms, geometry.faces, geometry.fill.len() / 3, geometry.lines.len(), metres);
            }
            self.close_gen += 1;
            self.close[slot] = Some(CloseView {
                req, zoom: px_per_rad, source: geometry_gen, gen: self.close_gen, geometry: Arc::new(geometry),
                overlay: (u64::MAX, (0, Arc::new(vec![]))), hover: (u64::MAX, (0, Arc::new(vec![]))),
            });
        }
        // the overlays, in the same coordinates
        let overlay_gen = self.overlay.0;
        let hover_gen = self.hover_overlay.0;
        let doc = &self.doc;
        let layer_edges = doc.overlay_layer().map(|l| doc.layer_border_edges(l)).unwrap_or_default();
        let focus: HashSet<_> = self.focus_view.as_ref().map(|v| v.changed.clone()).unwrap_or_default();
        let highlight = self.highlight.faces.clone();
        let hover_face = self.hover_key.map(|(face, _)| face);
        let next = self.close_gen + 1;
        let v = self.close[slot].as_mut()?;
        let mut bumped = false;
        if v.overlay.0 != overlay_gen || v.overlay.1 .0 == 0 {
            let mut lines = local::edge_lines(doc, layer_edges, &v.req, class::LAYER_OVERLAY);
            if !focus.is_empty() {
                lines.extend(local::outline_lines(doc, &focus, &v.req, class::FOCUS));
            }
            lines.extend(local::outline_lines(doc, &highlight, &v.req, class::SELECT));
            v.overlay = (overlay_gen, (next, Arc::new(lines)));
            bumped = true;
        }
        if v.hover.0 != hover_gen || v.hover.1 .0 == 0 {
            let lines = hover_face.map_or_else(Vec::new, |face| local::outline_lines(doc, &HashSet::from([face]), &v.req, class::HOVER));
            v.hover = (hover_gen, (next, Arc::new(lines)));
            bumped = true;
        }
        let (req, gen, geometry, overlay, hover) = (v.req, v.gen, v.geometry.clone(), v.overlay.1.clone(), v.hover.1.clone());
        if bumped {
            self.close_gen = next;
        }
        let uniform = match (kind, req.frame) {
            (ViewKind::Flat, Frame::Flat { origin, .. }) => ViewUniform::for_2d_local(cam, origin, w, h, styles),
            (ViewKind::Globe, frame) => ViewUniform::for_globe_local(&self.globe, &frame, self.scene.lon0(), w, h, styles),
            _ => return None,
        };
        Some(CloseFrame { uniform, local: LocalFrameData { gen, geometry }, overlay, hover })
    }
}
