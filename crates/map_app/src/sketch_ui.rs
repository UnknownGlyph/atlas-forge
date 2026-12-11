//! The sketch brush (速写画笔): one tool for making a world, used the way
//! one sketches on paper. Each stroke is read from where it lies
//! ([`map_core::sketch`]): a loop in the sea becomes land, a loop from a
//! country's coast grows it, a loop on land becomes a country or a region,
//! a line from land to water a river, a line across a country a new
//! border, a line between two cities a road, and a dot on land a city. The
//! stroke is made as soon as the button is let go, named and coloured, as
//! one step Ctrl+Z takes back; a small card beside it says what it became
//! and why, and offers the other things it could be.
//!
//! The making runs in the background, one stroke at a time. A stroke made
//! for a map that has changed meanwhile is dropped; another reading
//! replaces the stroke's step only while nothing else has been done.

use crate::app::{App, WorkContext};
use crate::i18n::tr;
use crate::view::{Tool, ViewGeom, ViewKind};
use eframe::egui::{self, Color32, Pos2, RichText, Stroke};
use map_core::geom::LonLat;
use map_core::sketch::{self, Intent, Made, Mark, Reading, Why};
use map_core::{Document, EntityId};
use std::sync::mpsc;

/// A stroke's end this close (screen pixels) to its start closes a loop.
const CLOSE_PX: f32 = 28.0;
/// A line's end this close (screen pixels) to a city starts or ends there.
const CITY_PX: f32 = 16.0;
/// A stroke shorter than this (screen pixels) is a dot.
const DOT_PX: f32 = 6.0;
/// Screen pixels between the points kept of a stroke.
const STEP_PX: f32 = 3.0;

/// The stroke under the pointer.
#[derive(Default)]
struct Drawing {
    pts: Vec<LonLat>,
    screen: Vec<Pos2>,
    view: Option<ViewKind>,
}

impl Drawing {
    fn length(&self) -> f32 {
        self.screen.windows(2).map(|w| w[0].distance(w[1])).sum()
    }

    /// Whether letting go now closes a loop.
    fn closes(&self) -> bool {
        let len = self.length();
        match (self.screen.first(), self.screen.last()) {
            (Some(a), Some(b)) => self.screen.len() >= 4 && len > CLOSE_PX * 3.0 && a.distance(*b) <= CLOSE_PX.max(len * 0.06),
            _ => false,
        }
    }
}

/// What a stroke was made into.
struct Done {
    intent: Intent,
    text: String,
    /// The map just after: another reading replaces it only from here.
    context: WorkContext,
}

/// A stroke, how it was read, and what it became.
pub struct Sketched {
    mark: Mark,
    reading: Reading,
    /// The map before the stroke, which every reading is made from.
    base: Document,
    done: Option<Done>,
    error: Option<String>,
    view: ViewKind,
}

/// A reading being made in the background.
struct Job {
    intent: Intent,
    context: WorkContext,
    /// Takes the place of the reading made before (its undo step).
    replace: bool,
    made: mpsc::Receiver<Result<Made, String>>,
}

#[derive(Default)]
pub struct SketchUi {
    drawing: Drawing,
    sketched: Option<Sketched>,
    job: Option<Job>,
}

impl SketchUi {
    /// Whether a stroke is being made.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Lets go of the stroke under the pointer and, unless one is being
    /// made, of the card.
    pub fn cancel(&mut self) {
        self.drawing = Drawing::default();
        if self.job.is_none() {
            self.sketched = None;
        }
    }

    /// What the last stroke became (for tests).
    #[cfg(test)]
    pub(crate) fn made(&self) -> Option<Intent> {
        self.sketched.as_ref().and_then(|s| s.done.as_ref()).map(|d| d.intent)
    }
}

fn name(doc: &Document, e: EntityId) -> String {
    doc.entities.get(&e).map_or_else(String::new, |x| x.name.clone())
}

/// What a reading makes, in a few words.
pub fn intent_label(i: Intent, doc: &Document) -> String {
    match i {
        Intent::Land => tr("陆地").into(),
        Intent::Islands => tr("群岛").into(),
        Intent::Coast(x) => crate::trf!("扩大“{}”", name(doc, x)),
        Intent::Country => tr("新国家").into(),
        Intent::Province(x) => crate::trf!("“{}”的新地区", name(doc, x)),
        Intent::Lake => tr("湖泊").into(),
        Intent::Town => tr("城镇街区").into(),
        Intent::Settlements => tr("聚落与道路").into(),
        Intent::Forest => tr("林地或山地").into(),
        Intent::River => tr("河流").into(),
        Intent::Border(x) => crate::trf!("从“{}”分出新国家", name(doc, x)),
        Intent::Road => tr("道路").into(),
        Intent::City => tr("城市").into(),
    }
}

fn why_text(w: Why, doc: &Document) -> String {
    match w {
        Why::MostlySea => tr("大部分在水面上").into(),
        Why::OverCoast => tr("跨过海岸").into(),
        Why::SmallPatch => tr("陆地上的一小片").into(),
        Why::Unclaimed => tr("圈住了无主的陆地").into(),
        Why::Within(x) => crate::trf!("在“{}”境内", name(doc, x)),
        Why::SeveralOwners => tr("圈住了几国的土地").into(),
        Why::Dot => tr("在陆地上点了一下").into(),
        Why::BetweenCities => tr("连起两座城市").into(),
        Why::CityAndBack => tr("从一座城市出发又回到它").into(),
        Why::Across(x) => crate::trf!("横穿“{}”", name(doc, x)),
        Why::LandToWater => tr("从陆地画到水边").into(),
        Why::OnWater => tr("画在水面上").into(),
        Why::OnLand => tr("画在陆地上").into(),
    }
}

/// What was made, in a line.
fn made_text(m: &Made, base: &Document) -> String {
    match m.intent {
        Intent::Land => crate::trf!("新陆地 {:.0} km²", m.km2),
        Intent::Coast(_) => crate::trf!("“{}”扩大 {:.0} km²", m.name, m.km2),
        Intent::Lake => crate::trf!("湖泊 {:.0} km²", m.km2),
        Intent::Country => crate::trf!("新国家“{}” {:.0} km²", m.name, m.km2),
        Intent::Province(x) => crate::trf!("“{}”的新地区“{}” {:.0} km²", name(base, x), m.name, m.km2),
        Intent::Border(x) => crate::trf!("“{}”从“{}”分出 {:.0} km²", m.name, name(base, x), m.km2),
        Intent::River => crate::trf!("河流“{}”", m.name),
        Intent::Road => crate::trf!("道路“{}”", m.name),
        Intent::City => crate::trf!("城市“{}”", m.name),
        Intent::Islands | Intent::Town | Intent::Settlements | Intent::Forest => crate::i18n::message(m.summary.clone()),
    }
}

impl App {
    /// The pointer on the map with the sketch brush: a drag draws a
    /// stroke, a click a dot.
    pub(crate) fn sketch_input(&mut self, resp: &egui::Response, vg: &ViewGeom, ll: Option<LonLat>) {
        use egui::PointerButton::Primary;
        if resp.hovered() {
            resp.ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        let pos = resp.interact_pointer_pos().or(resp.hover_pos());
        if resp.drag_started_by(Primary) {
            self.sketch.drawing = Drawing { view: Some(vg.kind), ..Default::default() };
            // from where the button went down
            if let Some(o) = resp.ctx.input(|i| i.pointer.press_origin()) {
                if let Some(p) = vg.to_lonlat(o) {
                    self.sketch.drawing.pts.push(p);
                    self.sketch.drawing.screen.push(o);
                }
            }
        }
        let mine = self.sketch.drawing.view == Some(vg.kind);
        if resp.dragged_by(Primary) && mine {
            if let (Some(s), Some(p)) = (pos, ll) {
                let d = &mut self.sketch.drawing;
                if d.screen.last().is_none_or(|l| l.distance(s) >= STEP_PX) {
                    d.pts.push(p);
                    d.screen.push(s);
                }
            }
        }
        if resp.drag_stopped() && mine {
            let d = std::mem::take(&mut self.sketch.drawing);
            self.sketch_stroke(d, vg);
        } else if resp.clicked_by(Primary) {
            if let Some(p) = ll {
                self.sketch_mark(Mark::Point(p), vg, pos);
            }
        }
    }

    fn sketch_stroke(&mut self, d: Drawing, vg: &ViewGeom) {
        let Some(&last) = d.screen.last() else { return };
        if d.length() < DOT_PX {
            return self.sketch_mark(Mark::Point(d.pts[0]), vg, Some(last));
        }
        let mark = if d.closes() {
            let mut ring = d.pts;
            // the end where the start is
            if d.screen.len() > 1 && d.screen[0].distance(last) < STEP_PX * 2.0 {
                ring.pop();
            }
            Mark::Loop(ring)
        } else {
            Mark::Line(d.pts)
        };
        self.sketch_mark(mark, vg, Some(last));
    }

    /// Reads a stroke and makes what it most likely means.
    pub(crate) fn sketch_mark(&mut self, mark: Mark, vg: &ViewGeom, at: Option<Pos2>) {
        if self.sketch.job.is_some() {
            return self.set_status(tr("上一笔还在画，请稍候"), true);
        }
        let near = at.map_or(0.5, |p| vg.deg_per_px(p, CITY_PX));
        match sketch::read(&self.doc, &mark, near) {
            Ok(reading) => {
                let intent = reading.choices[0];
                self.sketch.sketched = Some(Sketched { mark, reading, base: self.doc.clone(), done: None, error: None, view: vg.kind });
                self.start_sketch(intent, false);
            }
            Err(e) => {
                self.sketch.sketched = None;
                self.set_status(crate::trf!("速写：{e}"), true);
            }
        }
    }

    fn start_sketch(&mut self, intent: Intent, replace: bool) {
        let Some(s) = &self.sketch.sketched else { return };
        let (base, mark) = (s.base.clone(), s.mark.clone());
        let (tx, made) = mpsc::channel();
        crate::perf_ui::spawn("速写", move || {
            let _ = tx.send(sketch::make(&base, &mark, intent));
        });
        self.sketch.job = Some(Job { intent, context: self.work_context(), replace, made });
    }

    /// Takes in a stroke made in the background (called every frame).
    pub fn poll_sketch(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.sketch.job else { return };
        let made = match job.made.try_recv() {
            Ok(made) => made,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(tr("速写意外中止").to_string()),
        };
        let Some(job) = self.sketch.job.take() else { return };
        if job.context != self.work_context() {
            self.sketch.sketched = None;
            return self.set_status(tr("地图在这一笔画成前已经改变：这一笔没有画上，请再画一次"), true);
        }
        let Some(s) = &self.sketch.sketched else { return };
        match made {
            Ok(made) => {
                let text = made_text(&made, &s.base);
                let label = crate::trf!("速写{}", intent_label(job.intent, &s.base));
                let had = self.active_group.map(|_| s.base.feature_ids());
                let before = if job.replace {
                    // the reading made before goes with its step: the map is
                    // the one before the stroke again
                    let base = s.base.clone();
                    let _ = self.history.undo(&mut self.doc);
                    self.doc = made.doc;
                    base
                } else {
                    std::mem::replace(&mut self.doc, made.doc)
                };
                if let Some(had) = &had {
                    self.adopt_new_features(had);
                }
                self.history.push(&label, before, &self.doc);
                self.dirty = true;
                // what was made, ready to name or style
                self.selected_river = made.line;
                self.selected_area = None;
                self.selected = made.entity;
                self.selected_face = None;
                self.set_status(crate::trf!("速写：{text}（Ctrl+Z 撤销）"), false);
                let context = self.work_context();
                if let Some(s) = &mut self.sketch.sketched {
                    s.done = Some(Done { intent: job.intent, text, context });
                    s.error = None;
                }
            }
            Err(e) => {
                let e = crate::i18n::message(e);
                self.set_status(crate::trf!("速写没能画成：{e}"), true);
                if let Some(s) = &mut self.sketch.sketched {
                    s.error = Some(e);
                }
            }
        }
    }

    /// The stroke under the pointer, and one being made, over the map.
    pub(crate) fn draw_sketch(&self, painter: &egui::Painter, vg: &ViewGeom) {
        if self.tool != Tool::Sketch {
            return;
        }
        let ink = Color32::from_rgb(230, 90, 30);
        let d = &self.sketch.drawing;
        if d.view == Some(vg.kind) && d.screen.len() >= 2 {
            let closes = d.closes();
            if closes {
                if let Some(fill) = fill_mesh(&d.screen, ink.gamma_multiply(0.18)) {
                    painter.add(fill);
                }
                painter.circle_stroke(d.screen[0], CLOSE_PX * 0.6, Stroke::new(1.2, ink.gamma_multiply(0.7)));
            }
            painter.add(egui::Shape::line(d.screen.clone(), Stroke::new(3.0, ink)));
            let hint = if closes { tr("松开：画成一圈") } else { tr("松开：画成一条线") };
            let at = *d.screen.last().unwrap() + egui::vec2(14.0, 14.0);
            let font = egui::FontId::proportional(12.5);
            let galley = painter.layout_no_wrap(hint.to_owned(), font, Color32::WHITE);
            let r = egui::Rect::from_min_size(at, galley.size()).expand2(egui::vec2(6.0, 3.0));
            painter.rect_filled(r, 5.0, Color32::from_black_alpha(170));
            painter.galley(at, galley, Color32::WHITE);
        }
        // the stroke being made, until it is
        if let (Some(s), true) = (&self.sketch.sketched, self.sketch.job.is_some()) {
            let pts: Vec<Pos2> = s.mark.points().iter().filter_map(|p| vg.to_screen(*p)).collect();
            match &s.mark {
                Mark::Point(_) => {
                    if let Some(p) = pts.first() {
                        painter.circle_stroke(*p, 6.0, Stroke::new(2.0, ink));
                    }
                }
                Mark::Line(_) => painter.extend(egui::Shape::dashed_line(&pts, Stroke::new(2.0, ink), 6.0, 4.0)),
                Mark::Loop(_) => {
                    let mut ring = pts;
                    if let Some(first) = ring.first().copied() {
                        ring.push(first);
                    }
                    painter.extend(egui::Shape::dashed_line(&ring, Stroke::new(2.0, ink), 6.0, 4.0));
                }
            }
        }
    }

    /// Beside the last stroke: what it became and why, and what else it
    /// could be.
    pub(crate) fn sketch_card(&mut self, ctx: &egui::Context, vg: &ViewGeom) {
        if self.tool != Tool::Sketch || !self.sketch.drawing.screen.is_empty() {
            return;
        }
        let busy = self.sketch.job.as_ref().map(|j| j.intent);
        let now = self.work_context();
        let Some(s) = &self.sketch.sketched else { return };
        if s.view != vg.kind {
            return;
        }
        // the map has moved on (another edit, an undo, another year): the card goes
        if busy.is_none() && s.done.as_ref().is_some_and(|d| d.context != now) {
            self.sketch.sketched = None;
            return;
        }
        let Some(anchor) = s.mark.points().last().and_then(|p| vg.to_screen(*p)) else { return };
        let current = busy.or(s.done.as_ref().map(|d| d.intent));
        let others: Vec<(Intent, String)> = s.reading.choices.iter().filter(|i| Some(**i) != current).map(|i| (*i, intent_label(*i, &s.base))).collect();
        let why = why_text(s.reading.why, &s.base);
        let headline = match (busy, &s.done, &s.error) {
            (Some(i), _, _) => crate::trf!("正在画成{}…", intent_label(i, &s.base)),
            (None, Some(d), _) => crate::trf!("已画成：{}", d.text),
            (None, None, Some(e)) => crate::trf!("没能画成：{e}"),
            _ => return,
        };
        let failed = busy.is_none() && s.done.is_none();
        let undoable = busy.is_none() && s.done.is_some();
        // beside the stroke's end, inside the map (a narrow map: its corner)
        let far = (vg.rect.max - egui::vec2(260.0, 120.0)).max(vg.rect.min);
        let at = (anchor + egui::vec2(18.0, 14.0)).clamp(vg.rect.min, far);
        let (mut pick, mut undo, mut close) = (None, false, false);
        egui::Area::new(egui::Id::unique(("sketch-card", vg.kind.index())))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .constrain_to(vg.rect)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(300.0);
                    ui.horizontal(|ui| {
                        if busy.is_some() {
                            ui.spinner();
                        }
                        let text = RichText::new(&headline).strong();
                        ui.label(if failed { text.color(ui.visuals().error_fg_color) } else { text });
                    });
                    ui.label(RichText::new(crate::trf!("看作：{why}")).weak().small());
                    if !others.is_empty() {
                        ui.add_space(2.0);
                        ui.label(RichText::new(tr("也可以是：")).small());
                        ui.horizontal_wrapped(|ui| {
                            for (i, label) in &others {
                                if ui.add_enabled(busy.is_none(), egui::Button::new(label.as_str()).small()).clicked() {
                                    pick = Some(*i);
                                }
                            }
                        });
                    }
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        if undoable && ui.small_button(tr("撤销这一笔")).clicked() {
                            undo = true;
                        }
                        if ui.small_button(tr("好")).on_hover_text(tr("收起；接着画下一笔也会收起")).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if let Some(i) = pick {
            let replace = self.sketch.sketched.as_ref().is_some_and(|s| s.done.is_some());
            self.start_sketch(i, replace);
        } else if undo {
            self.sketch.sketched = None;
            self.undo();
        } else if close {
            self.sketch.sketched = None;
        }
    }

    /// The options bar of the brush: what a stroke becomes where.
    pub(crate) fn sketch_legend(&mut self, ui: &mut egui::Ui) {
        for (gesture, makes) in [
            ("海上画圈", "陆地"),
            ("从海岸圈出", "扩大国家"),
            ("陆地上画圈", "国家或地区"),
            ("陆地画到水边", "河流"),
            ("横穿国家", "新国界"),
            ("连起两城", "道路"),
            ("点一下", "城市"),
        ] {
            ui.label(RichText::new(crate::trf!("{} → {}", tr(gesture), tr(makes))).small());
        }
        ui.separator();
    }
}

/// A filled outline of screen points (None when it cannot be cut into
/// triangles).
fn fill_mesh(pts: &[Pos2], colour: Color32) -> Option<egui::Shape> {
    let flat: Vec<f64> = pts.iter().flat_map(|p| [p.x as f64, p.y as f64]).collect();
    let tri = earcutr::earcut(&flat, &[], 2).ok()?;
    let mut mesh = egui::Mesh::default();
    for p in pts {
        mesh.colored_vertex(*p, colour);
    }
    mesh.indices = tri.into_iter().map(|i| i as u32).collect();
    Some(egui::Shape::mesh(mesh))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::App as _;

    fn settle(app: &mut App, ctx: &egui::Context) {
        let started = std::time::Instant::now();
        while app.sketch.busy() {
            app.poll_sketch(ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(started.elapsed().as_secs() < 60, "the stroke never came back");
        }
    }

    fn circle(x: f64, y: f64, r: f64) -> Vec<LonLat> {
        (0..24).map(|k| {
            let a = k as f64 / 24.0 * std::f64::consts::TAU;
            LonLat::new(x + r * a.cos(), y + r * a.sin())
        }).collect()
    }

    #[test]
    fn strokes_are_made_at_once_and_another_reading_takes_their_step() {
        // App startup installs process-wide localization and crash handling:
        // this case runs in its own process with its own preferences.
        const CHILD: &str = "ATLAS_TEST_SKETCH";
        if std::env::var_os(CHILD).is_none() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("prefs.json");
            let prefs = map_io::prefs::Prefs { cache_directory: Some(dir.path().into()), autosave_on: false, welcome: false, ..Default::default() };
            map_io::prefs::save(&path, &prefs).unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "sketch_ui::tests::strokes_are_made_at_once_and_another_reading_takes_their_step", "--nocapture"])
                .env(CHILD, "1")
                .env("ATLAS_PREFS", path)
                .env_remove("ATLAS_PERF_LOG")
                .output()
                .unwrap();
            assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
            return;
        }
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let ctx = cc.egui_ctx.clone();
        let mut app = App::new(&cc, None, None);
        app.doc = Document::new("空白", 6371.0);
        app.history.clear();
        app.set_tool(Tool::Sketch);
        let vg = app.test_view();

        // a loop in the empty sea: land, at once and as one step
        app.sketch_mark(Mark::Loop(circle(10.0, 10.0, 8.0)), &vg, None);
        assert!(app.sketch.busy(), "made in the background");
        settle(&mut app, &ctx);
        assert_eq!(app.sketch.made(), Some(Intent::Land));
        assert_eq!(app.history.len(), 1);
        let land = app.doc.clone();

        // a loop on it: a country; made a lake instead, it takes the same step
        app.sketch_mark(Mark::Loop(circle(10.0, 10.0, 3.0)), &vg, None);
        settle(&mut app, &ctx);
        assert_eq!(app.sketch.made(), Some(Intent::Country));
        let country = app.selected.expect("the new country is selected");
        assert!(app.doc.entities.contains_key(&country));
        app.start_sketch(Intent::Lake, true);
        settle(&mut app, &ctx);
        assert_eq!(app.sketch.made(), Some(Intent::Lake));
        assert_eq!(app.history.len(), 2, "one step for the stroke");
        assert!(!app.doc.entities.contains_key(&country), "the country made first is gone");
        app.undo();
        assert!(map_core::change::ChangeSet::between(&land, &app.doc).is_empty(), "undo goes back to before the stroke");

        // a stroke that comes back for a map changed meanwhile is dropped
        app.sketch_mark(Mark::Point(LonLat::new(10.0, 10.0)), &vg, None);
        app.doc.set_year(Some(1500));
        let before = app.doc.clone();
        settle(&mut app, &ctx);
        assert!(map_core::change::ChangeSet::between(&before, &app.doc).is_empty(), "not made on another year");
        assert!(app.sketch.made().is_none());

        // a dot on the sea is no city
        app.sketch_mark(Mark::Point(LonLat::new(-60.0, 0.0)), &vg, None);
        assert!(!app.sketch.busy() && app.status_err);
        app.on_exit();
        crate::shutdown::finish();
    }
}
