//! Filling what is circled: an outline drawn around part of the map is
//! looked at (how much of it is land, whose, which cities, rivers and town
//! plans are in it, how high it is) and filled with what suits it — a town,
//! islands, settlements with their people and roads, a lake, a forest or
//! mountains ([`map_core::lasso`]). The fill is shown over the map first;
//! applying it is one step that Ctrl+Z takes back. A change to the map, or
//! to the board, year or partition layer, while a fill is shown makes it
//! again; a fill is applied only as it was shown.
//!
//! Fills are made in the background, one at a time: settings changed while
//! one is being made wait for it, and only the newest is made next. A fill
//! that comes back made for other settings or another map is dropped, and
//! the map applied is the one previewed.

use crate::app::{App, WorkContext};
use crate::view::{Tool, ViewGeom};
use eframe::egui::{self, Color32, FontId, Pos2, RichText, Shape, Stroke};
use map_core::geom::LonLat;
use map_core::lasso::{self, Kind, Report, Spec, Survey};
use map_core::urban::UrbanPlan;
use std::cell::RefCell;
use std::sync::{mpsc, Arc};

/// A fill made and shown, not yet applied.
pub struct Shown {
    pub report: Report,
    roads: Vec<Vec<LonLat>>,
    /// New cities and those given figures: place, name, people, new.
    cities: Vec<(LonLat, String, f64, bool)>,
    area: Option<Vec<LonLat>>,
    plan: Arc<UrbanPlan>,
    cache: RefCell<crate::urban_ui::Cache>,
    ms: u128,
    /// The settings it was made with, and the map it makes (applied as is).
    spec: Spec,
    doc: map_core::Document,
}

/// What a fill is made for: the map, board, year and layer, and the
/// settings (the kind among them).
#[derive(Clone, PartialEq)]
struct Request {
    context: WorkContext,
    spec: Spec,
}

/// A fill being made in the background.
struct Job {
    request: Request,
    made: mpsc::Receiver<Result<Shown, String>>,
}

/// An outline drawn with the tool, what it holds and its fill.
pub struct Circled {
    pub ring: Vec<LonLat>,
    pub survey: Survey,
    pub kind: Kind,
    pub shown: Result<Shown, String>,
    /// What it was looked at and filled for.
    context: WorkContext,
}

#[derive(Default)]
pub struct LassoUi {
    pub spec: Spec,
    pub circled: Option<Circled>,
    job: Option<Job>,
}

impl LassoUi {
    /// Whether a fill is being made.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
}

/// Fills `ring` of `doc` and gathers what the preview draws.
fn make(doc: &map_core::Document, ring: &[LonLat], spec: Spec) -> Result<Shown, String> {
    let t = std::time::Instant::now();
    let out = lasso::generate(doc, ring, &spec)?;
    let roads = out.doc.rivers.iter().filter(|(id, _)| !doc.rivers.contains_key(*id)).map(|(_, r)| r.pts.clone()).collect();
    let cities = out.report.cities.iter().filter_map(|n| out.doc.entities.get(&n.id).and_then(|e| e.pos).map(|p| (p, n.name.clone(), n.population, n.new))).collect();
    let area = out.doc.areas.iter().find(|(id, _)| !doc.areas.contains_key(*id)).map(|(_, a)| a.ring.clone());
    // the town plan's new items
    let (old, new) = (doc.urban(), out.doc.urban());
    let mut plan = UrbanPlan::default();
    for (_, s) in new.streets.iter().filter(|(id, _)| !old.streets.contains_key(*id)) {
        plan.add_street(s.clone());
    }
    for (_, p) in new.plots.iter().filter(|(id, _)| !old.plots.contains_key(*id)) {
        plan.add_plot(p.clone());
    }
    for (_, b) in new.buildings.iter().filter(|(id, _)| !old.buildings.contains_key(*id)) {
        plan.add_building(b.clone());
    }
    Ok(Shown { report: out.report, roads, cities, area, plan: Arc::new(plan), cache: RefCell::default(), ms: t.elapsed().as_millis(), spec, doc: out.doc })
}

fn kind_help(k: Kind) -> &'static str {
    match k {
        Kind::Town => "在范围内的陆地上生成街道、街区与建筑；居民写入范围内城市的人口，没有城市时新建一座。",
        Kind::Islands => "在范围内的水域中升起一座主岛和几座小岛，海岸自然曲折；主岛够大时设一座港口城市。",
        Kind::Settlements => "按靠近海岸与河流、地势低、纬度适中选址放置城镇，彼此相隔约一个间距；按土地承载力估算人口，按位序—规模分给各城镇并写入人口字段，再用道路连接。",
        Kind::Lake => "在范围内陆地最宽处挖出一片湖泊。",
        Kind::Wilds => "把范围内的陆地标为林地；有地形且平均高于 800 m 时标为山地。",
    }
}

impl App {
    /// An outline was closed with the tool: look at it and show the fill
    /// that suits it best.
    pub fn finish_lasso(&mut self, ring: Vec<LonLat>) {
        if ring.len() < 3 {
            return;
        }
        match lasso::survey(&self.doc, &ring) {
            Ok(survey) => {
                let kind = survey.suggestions.first().copied().unwrap_or(Kind::Wilds);
                self.lasso.circled = Some(Circled { ring, survey, kind, shown: Err(String::new()), context: self.work_context() });
                self.lasso_preview();
            }
            Err(e) => self.set_status(crate::trf!("圈选：{e}"), true),
        }
    }

    /// What the circled outline's fill is to be made for now.
    fn lasso_request(&self) -> Option<Request> {
        let c = self.lasso.circled.as_ref()?;
        let mut spec = self.lasso.spec.clone();
        spec.town.limit = self.fill_limit();
        spec.kind = c.kind;
        Some(Request { context: self.work_context(), spec })
    }

    /// Makes the fill of the circled outline again, as now set (in the
    /// background; see the module notes).
    pub fn lasso_preview(&mut self) {
        let Some(request) = self.lasso_request() else { return };
        // one at a time: a newer request is made when this one comes back
        if self.lasso.job.is_none() {
            self.start_lasso(request);
        }
    }

    fn start_lasso(&mut self, request: Request) {
        let Some(c) = &self.lasso.circled else { return };
        let (doc, ring, spec) = (self.doc.clone(), c.ring.clone(), request.spec.clone());
        let (tx, made) = mpsc::channel();
        crate::perf_ui::spawn("圈选生成预览", move || {
            let _ = tx.send(make(&doc, &ring, spec));
        });
        self.lasso.job = Some(Job { request, made });
    }

    /// Takes in a fill made in the background, when it is still what is
    /// asked for; otherwise makes what is asked for now. Called every frame.
    pub fn poll_lasso(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.lasso.job else { return };
        let made = match job.made.try_recv() {
            Ok(made) => made,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(crate::i18n::tr("预览生成意外中止").to_string()),
        };
        let Some(job) = self.lasso.job.take() else { return };
        let now = self.lasso_request();
        if now.as_ref() != Some(&job.request) {
            // made for other settings or another map: make what is asked now
            if let Some(now) = now {
                self.start_lasso(now);
            }
            return;
        }
        let told = made.as_ref().map(|s| (s.report.summary(), s.ms)).map_err(Clone::clone);
        if let Some(c) = &mut self.lasso.circled {
            c.shown = made;
            c.context = job.request.context;
        }
        match told {
            Ok((line, ms)) => self.set_status(crate::trf!("预览：{line}（{ms} ms）。在工具面板中应用或放弃"), false),
            Err(e) => self.set_status(crate::trf!("圈选生成：{e}"), true),
        }
    }

    /// Puts the shown fill into the map, as one step.
    pub fn apply_lasso(&mut self) {
        // only the fill shown: made for something else, it is made again
        // and shown first
        if self.lasso_stale() {
            self.lasso_refresh();
            self.set_status(crate::i18n::tr("地图、年份、分区层或画板已改变：已按现在的状态重新预览，确认后再应用"), true);
            return;
        }
        let Some(c) = &self.lasso.circled else { return };
        let Ok(shown) = &c.shown else { return };
        // the fill shown, made for the settings as they are now: nothing newer is on its way
        let now = self.lasso_request().map(|r| r.spec);
        if self.lasso.job.is_some() || now.as_ref() != Some(&shown.spec) {
            self.set_status(crate::i18n::tr("预览仍在按新的设置生成，完成后再应用"), true);
            return;
        }
        let label = crate::trf!("圈选生成{}", crate::i18n::tr(c.kind.name()));
        // the map previewed, made from this map with these settings
        let (doc, report) = (shown.doc.clone(), shown.report.clone());
        if let Some(rep) = self.edit(&label, move |d| {
            *d = doc;
            Ok(report)
        }) {
            self.lasso.circled = None;
            let line = rep.summary();
            self.set_status(crate::trf!("已生成：{line}（Ctrl+Z 撤销）"), false);
        }
        // on failure the outline and its settings stay, to change and try again
    }

    /// Whether the fill shown was made for another map, board, year or layer.
    fn lasso_stale(&self) -> bool {
        self.lasso.circled.as_ref().is_some_and(|c| c.context != self.work_context())
    }

    /// Looks at the circled outline again and fills it as now set, keeping
    /// the kind chosen.
    fn lasso_refresh(&mut self) {
        let kind = self.lasso.circled.as_ref().map(|c| c.kind);
        let ring = self.lasso.circled.take().map(|c| c.ring).unwrap_or_default();
        self.finish_lasso(ring);
        if let (Some(k), Some(c)) = (kind, &mut self.lasso.circled) {
            if c.kind != k {
                c.kind = k;
                self.lasso_preview();
            }
        }
    }

    /// The circled outline and its fill, over the map.
    pub fn draw_lasso(&self, painter: &egui::Painter, vg: &ViewGeom) {
        if self.tool != Tool::Lasso {
            return;
        }
        let Some(c) = &self.lasso.circled else { return };
        let accent = Color32::from_rgb(230, 80, 20);
        let screen = |pts: &[LonLat], close: bool| -> Vec<Pos2> { pts.iter().chain(if close { pts.first() } else { None }).filter_map(|q| vg.to_screen(*q)).collect() };
        // a fill made for another map, year, layer or board is not shown
        if let Some(s) = c.shown.as_ref().ok().filter(|_| !self.lasso_stale()) {
            let r = self.doc.radius();
            if !s.plan.is_empty() {
                let mpp = vg.metres_per_px(r);
                crate::urban_ui::paint(&mut s.cache.borrow_mut(), &s.plan, r, painter, vg, mpp.min(crate::urban_ui::FAR_M_PER_PX), None, 0.75, None);
            }
            let (land, water) = (self.doc.style.land, self.doc.style.lake);
            for shape in &s.report.shapes {
                let colour = if c.kind == Kind::Lake { water } else { land };
                let pts = screen(shape, true);
                painter.add(Shape::line(pts, Stroke::new(2.0, Color32::from_rgb(colour[0], colour[1], colour[2]).gamma_multiply(0.9))));
            }
            if let Some(a) = &s.area {
                painter.add(Shape::dashed_line(&screen(a, true), Stroke::new(1.5, Color32::from_rgb(56, 120, 60)), 5.0, 3.0));
            }
            for road in &s.roads {
                painter.add(Shape::line(screen(road, false), Stroke::new(1.6, Color32::from_rgb(150, 90, 40))));
            }
            // every town a dot; names, largest first, where they fit
            let mut taken: Vec<egui::Rect> = Vec::new();
            for (p, _, _, new) in &s.cities {
                if let Some(q) = vg.to_screen(*p) {
                    painter.circle(q, if *new { 4.0 } else { 3.0 }, Color32::WHITE, Stroke::new(1.5, accent));
                }
            }
            let mut by_size: Vec<&(LonLat, String, f64, bool)> = s.cities.iter().collect();
            by_size.sort_by(|a, b| b.2.total_cmp(&a.2));
            for (p, name, people, _) in by_size {
                let Some(q) = vg.to_screen(*p) else { continue };
                let galley = painter.layout_no_wrap(format!("{name}  {people:.0}"), FontId::proportional(11.5), Color32::from_gray(30));
                let r = egui::Rect::from_min_size(q + egui::vec2(6.0, -galley.size().y * 0.5), galley.size());
                if taken.iter().any(|t| t.intersects(r)) {
                    continue;
                }
                taken.push(r);
                painter.galley(r.min, galley, Color32::from_gray(30));
            }
        }
        painter.add(Shape::dashed_line(&screen(&c.ring, true), Stroke::new(1.5, accent), 6.0, 4.0));
    }

    /// The tool's panel: what the outline holds, what to fill it with, and
    /// what the fill makes.
    pub fn lasso_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading(crate::i18n::tr("所圈即生成"));
        // the map, board, year or layer changed under a shown fill: look again
        if self.lasso_stale() {
            self.lasso_refresh();
        }
        let Some(c) = &self.lasso.circled else {
            ui.label(crate::i18n::tr("在地图上圈出一片范围（单击加点或按住拖动，单击起点、双击或回车闭合）。工具会识别其中的陆地、水域、归属、城市与河流，给出适合生成的内容并先预览。"));
            return;
        };
        let sv = &c.survey;
        let mut changed = false;
        egui::Grid::new("lasso-survey").num_columns(2).spacing([10.0, 3.0]).show(ui, |ui| {
            ui.label(crate::i18n::tr("面积"));
            ui.label(format!("{:.1} km²", sv.area_km2));
            ui.end_row();
            ui.label(crate::i18n::tr("陆地"));
            ui.label(format!("{:.0}%", sv.land * 100.0));
            ui.end_row();
            if !sv.owners.is_empty() {
                ui.label(crate::i18n::tr("归属"));
                let names: Vec<String> = sv.owners.iter().take(3).map(|(o, s)| {
                    let n = o.and_then(|o| self.doc.entities.get(&o)).map_or_else(|| crate::i18n::tr("无主").to_string(), |e| e.name.clone());
                    format!("{n} {:.0}%", s * 100.0)
                }).collect();
                ui.label(names.join("，"));
                ui.end_row();
            }
            ui.label(crate::i18n::tr("城市 / 河流"));
            ui.label(format!("{} / {}", sv.cities.len(), sv.rivers));
            ui.end_row();
            if sv.urban > 0 {
                ui.label(crate::i18n::tr("城市平面要素"));
                ui.label(sv.urban.to_string());
                ui.end_row();
            }
            if let Some(h) = sv.height {
                ui.label(crate::i18n::tr("高度"));
                ui.label(crate::trf!("平均 {} m，最高 {} m", h[0].round(), h[1].round()));
                ui.end_row();
            }
        });
        ui.separator();
        ui.label(RichText::new(crate::i18n::tr("生成")).strong());
        let (suggested, current) = (sv.suggestions.clone(), c.kind);
        let mut pick = current;
        for k in Kind::ALL {
            let mut text = crate::i18n::tr(k.name()).to_string();
            if suggested.first() == Some(&k) {
                text.push_str(crate::i18n::tr("（推荐）"));
            } else if suggested.contains(&k) {
                text.push_str(crate::i18n::tr("（适合）"));
            }
            if ui.radio(pick == k, text).on_hover_text(crate::i18n::tr(kind_help(k))).clicked() {
                pick = k;
            }
        }
        if pick != current {
            if let Some(c) = &mut self.lasso.circled {
                c.kind = pick;
            }
            changed = true;
        }
        let spec = &mut self.lasso.spec;
        ui.horizontal(|ui| {
            ui.label(crate::i18n::tr("种子"));
            changed |= ui.add(egui::DragValue::new(&mut spec.seed).range(0..=u32::MAX as u64)).changed();
            if ui.button(crate::i18n::tr("换一个")).clicked() {
                spec.seed = spec.seed.wrapping_add(1);
                changed = true;
            }
        });
        if matches!(pick, Kind::Settlements | Kind::Islands) {
            egui::Grid::new("lasso-people").num_columns(2).spacing([10.0, 3.0]).show(ui, |ui| {
                ui.label(crate::i18n::tr("人口密度"));
                changed |= ui.add(egui::DragValue::new(&mut spec.density).range(0.1..=2000.0).speed(0.5).suffix(crate::i18n::tr(" 人/km²"))).on_hover_text(crate::i18n::tr("最好的土地上每平方千米的人数；靠农业的古代地区约几十人")).changed();
                ui.end_row();
                ui.label(crate::i18n::tr("城镇人口比例"));
                let mut pct = spec.urban_share * 100.0;
                if ui.add(egui::DragValue::new(&mut pct).range(0.0..=100.0).speed(0.2).suffix(" %")).changed() {
                    spec.urban_share = pct / 100.0;
                    changed = true;
                }
                ui.end_row();
                if pick == Kind::Settlements {
                    ui.label(crate::i18n::tr("城镇间距"));
                    changed |= ui.add(egui::DragValue::new(&mut spec.spacing_km).range(2.0..=500.0).speed(0.5).suffix(" km")).on_hover_text(crate::i18n::tr("相邻城镇大约相隔的距离（集镇约一天往返的路程）")).changed();
                    ui.end_row();
                    ui.label(crate::i18n::tr("道路"));
                    changed |= ui.checkbox(&mut spec.roads, crate::i18n::tr("连接新城镇")).changed();
                    ui.end_row();
                }
            });
        }
        if pick == Kind::Town {
            let mut replace = true;
            ui.menu_button(crate::i18n::tr("生成设置…"), |ui| {
                let before = spec.town;
                crate::urban_ui::fill_settings(ui, &mut spec.town, &mut replace);
                changed |= spec.town != before;
            });
        }
        if changed {
            self.lasso_preview();
        }
        let Some(c) = &self.lasso.circled else { return };
        ui.separator();
        if self.lasso.job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(crate::i18n::tr("正在生成预览…"));
            });
        }
        match &c.shown {
            Ok(s) => {
                let rep = &s.report;
                ui.label(RichText::new(rep.summary()).strong());
                if !rep.cities.is_empty() {
                    let mut cities = rep.cities.clone();
                    cities.sort_by(|a, b| b.population.total_cmp(&a.population));
                    egui::ScrollArea::vertical().max_height(160.0).id_salt("lasso-cities").show(ui, |ui| {
                        egui::Grid::new("lasso-cities-grid").num_columns(2).striped(true).show(ui, |ui| {
                            for n in &cities {
                                ui.label(if n.new { RichText::new(&n.name).strong() } else { RichText::new(&n.name) });
                                let line = match (n.written, n.recorded) {
                                    (true, _) => format!("{:.0}", n.population),
                                    (false, Some(v)) => crate::trf!("{} （已有 {}，不覆盖）", n.population.round(), v.round()),
                                    (false, None) => format!("{:.0}", n.population),
                                };
                                ui.label(line);
                                ui.end_row();
                            }
                        });
                    });
                }
                for n in &rep.notes {
                    ui.label(RichText::new(n).small().weak());
                }
            }
            Err(e) if e.is_empty() => {}
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
        let ok = c.shown.is_ok() && self.lasso.job.is_none();
        let (mut apply, mut drop) = (false, false);
        ui.horizontal(|ui| {
            apply = ui.add_enabled(ok, egui::Button::new(RichText::new(crate::i18n::tr("应用")).strong())).clicked();
            drop = ui.button(crate::i18n::tr("放弃")).clicked();
        });
        if apply {
            self.apply_lasso();
        } else if drop {
            self.lasso.circled = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::App;
    use eframe::{egui, App as _};
    use map_core::geom::LonLat;

    /// Waits for the fill being made in the background, as the frames do.
    fn settle(app: &mut App, ctx: &egui::Context) {
        let started = std::time::Instant::now();
        while app.lasso.busy() {
            app.poll_lasso(ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(started.elapsed().as_secs() < 60, "the preview never came back");
        }
    }

    #[test]
    fn a_fill_made_in_the_background_is_applied_as_shown_and_only_for_its_map() {
        // App startup installs process-wide localization and crash handling:
        // this case runs in its own process with its own preferences.
        const CHILD: &str = "ATLAS_TEST_LASSO_BACKGROUND";
        if std::env::var_os(CHILD).is_none() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("prefs.json");
            let prefs = map_io::prefs::Prefs { cache_directory: Some(dir.path().into()), autosave_on: false, welcome: false, ..Default::default() };
            map_io::prefs::save(&path, &prefs).unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "lasso_ui::tests::a_fill_made_in_the_background_is_applied_as_shown_and_only_for_its_map", "--nocapture"])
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
        app.doc = map_core::sample::grid_world(6, 4, 4, 3);
        app.set_tool(crate::view::Tool::Lasso);
        let ring = vec![LonLat::new(-20.0, -10.0), LonLat::new(20.0, -10.0), LonLat::new(20.0, 20.0), LonLat::new(-20.0, 20.0)];
        app.finish_lasso(ring);
        assert!(app.lasso.busy(), "made in the background");
        settle(&mut app, &ctx);
        let shown = app.lasso.circled.as_ref().unwrap().shown.as_ref().map(|s| s.doc.clone()).expect("a preview");

        // a setting changed while a fill is being made: nothing older is applied
        app.lasso.spec.seed += 1;
        app.lasso_preview();
        let before = app.doc.clone();
        app.apply_lasso();
        assert!(map_core::change::ChangeSet::between(&before, &app.doc).is_empty(), "not applied while the new preview is made");
        settle(&mut app, &ctx);
        let reseeded = app.lasso.circled.as_ref().unwrap().shown.as_ref().map(|s| s.doc.clone()).expect("the new preview");

        // another year: the preview is made again first, then applied as shown
        app.doc.set_year(Some(1500));
        let before = app.doc.clone();
        app.apply_lasso();
        assert!(map_core::change::ChangeSet::between(&before, &app.doc).is_empty(), "not applied for another year");
        assert!(app.lasso.circled.is_some(), "the outline stays");
        settle(&mut app, &ctx);
        let fresh = app.lasso.circled.as_ref().unwrap().shown.as_ref().map(|s| s.doc.clone()).expect("made again");
        assert_eq!(fresh.year, Some(1500));
        app.apply_lasso();
        assert!(app.lasso.circled.is_none(), "applied");
        assert!(map_core::change::ChangeSet::between(&fresh, &app.doc).is_empty(), "the map applied is the one shown");
        assert!(!map_core::change::ChangeSet::between(&before, &app.doc).is_empty(), "something was made");
        let _ = (shown, reseeded);

        // the city tool's fill: laid out in the background; one that comes
        // back for another year is laid out again, then applied as shown
        let at = LonLat::new(5.0, 5.0);
        let d = 0.004;
        let town = vec![LonLat::new(at.lon - d, at.lat - d), LonLat::new(at.lon + d, at.lat - d), LonLat::new(at.lon + d, at.lat + d), LonLat::new(at.lon - d, at.lat + d)];
        app.preview_town(town);
        assert!(app.urban.busy());
        app.doc.set_year(Some(1600));
        let started = std::time::Instant::now();
        while app.urban.busy() {
            app.poll_town(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(started.elapsed().as_secs() < 60, "the town never came back");
        }
        let laid = app.urban.preview.as_ref().expect("a town").fill.buildings.len();
        assert!(laid > 0);
        let houses = app.doc.urban().buildings.len();
        app.apply_preview();
        assert_eq!(app.doc.urban().buildings.len(), houses + laid, "the houses previewed");
        assert!(app.doc.urban().buildings.values().all(|b| b.from.is_none() || b.from == Some(1600)), "from the year shown");
        app.on_exit();
        crate::shutdown::finish();
    }
}
