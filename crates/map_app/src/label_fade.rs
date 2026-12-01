//! Names that come and go while the map moves.
//!
//! Which names there is room for changes a little every frame as the map
//! zooms and pans; drawn as they come, names would pop in and out and jump
//! between the places they can have. So a name that is (no longer) wanted
//! fades in (out), and what is already there has the better claim to its
//! place: each name keeps the way it was laid, and one shown for a while is
//! laid before a new one that is not much bigger.

use map_core::doc::LineId;
use map_core::EntityId;
use std::collections::HashMap;

/// Seconds from nothing to fully there, and from there to nothing: the most
/// a name's opacity changes by is that fraction of the frame.
const FADE_IN: f32 = 0.24;
const FADE_OUT: f32 = 0.16;

/// A name drawn on the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Name {
    Country(EntityId),
    Region(EntityId),
    City(EntityId),
    /// A city's symbol.
    Dot(EntityId),
    /// The name along a river or a route.
    Line(LineId),
    /// A drawn area's name.
    Area(LineId),
    /// The name beside a symbol.
    Symbol(LineId),
    /// The line saying where the view is.
    Place,
}

#[derive(Clone, Copy, Debug, Default)]
struct Fade {
    /// How opaque it is drawn.
    opacity: f32,
    wanted: bool,
    /// The way it was laid out last (see [`LabelFades::way`]).
    way: Option<u8>,
    /// Offered since the frame began.
    offered: bool,
}

/// The names of the two views.
#[derive(Default)]
pub struct LabelFades {
    views: [HashMap<Name, Fade>; 2],
    dt: f32,
    moving: bool,
}

impl LabelFades {
    /// Begin a frame of a view: `dt` seconds after the last, and forget the
    /// names nothing offered in it.
    pub fn begin(&mut self, view: usize, dt: f32) {
        self.dt = dt.clamp(0.0, 0.05);
        self.views[view].retain(|_, f| std::mem::replace(&mut f.offered, false));
        self.moving = false;
    }

    /// Whether a name is there already (and staying).
    pub fn shown(&self, view: usize, name: Name) -> bool {
        self.views[view].get(&name).is_some_and(|f| f.wanted && f.opacity > 0.3)
    }

    /// Whether any of a name is to be seen (on its way out too).
    pub fn visible(&self, view: usize, name: Name) -> bool {
        self.views[view].get(&name).is_some_and(|f| f.opacity > 0.0)
    }

    /// Offer a name this frame, meant to be drawn as opaque as `target` (0
    /// when it is not wanted), and take the opacity to draw it with: that of
    /// last frame, moved towards `target` no faster than a name comes and
    /// goes. (`instant`: at once, without fading.)
    pub fn offer(&mut self, view: usize, name: Name, target: f32, instant: bool) -> f32 {
        let names = &mut self.views[view];
        if target <= 0.0 && !names.contains_key(&name) {
            return 0.0;
        }
        let f = names.entry(name).or_default();
        f.offered = true;
        f.wanted = target > 0.0;
        if instant {
            f.opacity = target;
        } else if f.opacity < target {
            f.opacity = (f.opacity + self.dt / FADE_IN).min(target);
        } else {
            f.opacity = (f.opacity - self.dt / FADE_OUT).max(target);
        }
        let opacity = f.opacity;
        self.moving |= opacity != target;
        if opacity <= 0.0 && target <= 0.0 {
            names.remove(&name);
        }
        opacity
    }

    /// The way the name was laid out last time, so that it can be tried first.
    pub fn way(&self, view: usize, name: Name) -> Option<u8> {
        self.views[view].get(&name).and_then(|f| f.way)
    }

    pub fn set_way(&mut self, view: usize, name: Name, way: u8) {
        if let Some(f) = self.views[view].get_mut(&name) {
            f.way = Some(way);
        }
    }

    /// How opaque each name of a view is drawn.
    #[cfg(test)]
    pub fn opacities(&self, view: usize) -> HashMap<Name, f32> {
        self.views[view].iter().map(|(n, f)| (*n, f.opacity)).collect()
    }

    /// Whether a name is still on its way in or out.
    pub fn moving(&self) -> bool {
        self.moving
    }
}

/// How much of `rect` is inside `view`, as a share of its area (0 to 1).
pub fn share_inside(rect: eframe::egui::Rect, view: eframe::egui::Rect) -> f32 {
    let part = rect.intersect(view);
    if !part.is_positive() || !rect.is_positive() {
        return 0.0;
    }
    (part.area() / rect.area()).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{pos2, Rect};

    fn name(n: u64) -> Name {
        Name::Country(EntityId(n))
    }

    #[test]
    fn a_name_fades_in_and_out_and_is_forgotten() {
        let mut f = LabelFades::default();
        let dt = 1.0 / 60.0;
        let mut last = 0.0;
        let mut frames = 0;
        // wanted: from nothing to there in about a quarter of a second
        loop {
            f.begin(0, dt);
            let o = f.offer(0, name(1), 1.0, false);
            assert!(o >= last && o <= 1.0);
            last = o;
            frames += 1;
            if o >= 1.0 || frames > 60 {
                break;
            }
        }
        assert!(last == 1.0 && frames as f32 * dt <= FADE_IN + 2.0 * dt, "{frames}");
        assert!(f.shown(0, name(1)) && !f.moving());
        // not wanted: out again, faster, then gone from the list
        let mut steps = 0;
        loop {
            f.begin(0, dt);
            let o = f.offer(0, name(1), 0.0, false);
            assert!(o <= last);
            last = o;
            steps += 1;
            if o <= 0.0 || steps > 60 {
                break;
            }
        }
        assert!(last == 0.0 && steps < frames);
        f.begin(0, dt);
        assert_eq!(f.offer(0, name(1), 0.0, false), 0.0);
        f.begin(0, dt);
        assert!(f.views[0].is_empty(), "a name nothing offers is forgotten");
    }

    #[test]
    fn the_views_fade_apart_and_the_way_a_name_is_laid_is_kept() {
        let mut f = LabelFades::default();
        f.begin(0, 0.05);
        f.begin(1, 0.05);
        f.offer(0, name(7), 1.0, false);
        f.offer(0, name(7), 1.0, false);
        f.set_way(0, name(7), 3);
        assert_eq!(f.way(0, name(7)), Some(3));
        assert_eq!(f.way(1, name(7)), None);
        assert!(f.moving());
        // the other view's name starts from nothing
        assert!(!f.shown(1, name(7)));
        // at once, where an image (an export's preview, a test) wants no fading
        f.begin(1, 0.05);
        assert_eq!(f.offer(1, name(7), 1.0, true), 1.0);
    }

    #[test]
    fn a_name_at_the_edge_is_part_in_the_view() {
        let view = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 100.0));
        assert_eq!(share_inside(Rect::from_min_max(pos2(10.0, 10.0), pos2(20.0, 20.0)), view), 1.0);
        assert_eq!(share_inside(Rect::from_min_max(pos2(95.0, 0.0), pos2(105.0, 10.0)), view), 0.5);
        assert_eq!(share_inside(Rect::from_min_max(pos2(120.0, 0.0), pos2(130.0, 10.0)), view), 0.0);
    }
}
