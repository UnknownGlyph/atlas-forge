//! "生成地理": heights, rivers and the climate made for the map as it is
//! drawn (not a new world: nothing drawn moves), and the relief drawn on
//! the map as on a standard physical map — layered height tints, natural
//! colours or climate classes over the land, depth tints in the sea.

use crate::app::{App, WorkContext};
use crate::i18n::tr;
use crate::view::{ViewGeom, ViewKind};
use eframe::egui::{self, Color32, RichText};
use map_core::climate::Scenario;
use map_core::geogen::{GeoReport, GeoSpec};
use map_core::relief::{self, Rasters, Relief, ReliefMode};
use map_core::terrain::Terrain;
use map_core::Document;
use map_render::camera::{Camera2D, GlobeCamera};
use map_render::underlay::{RgbaImage, UnderlayFrame, UnderlayUniform};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};

static KEYS: AtomicU64 = AtomicU64::new(0x9E0A_0000_0000_0000);

/// What the relief pictures are drawn from.
#[derive(Clone)]
struct Source {
    /// The map's shapes (its water keeps the land's tints off lakes): kept
    /// whole, so any change to them is a new table, and nothing else the
    /// map changes (places, names, styles) draws the pictures again.
    topo: map_core::topo::Topology,
    terrain: Arc<Terrain>,
    climate: Option<Arc<Scenario>>,
    relief: Relief,
    hillshade: u32,
    radius: u64,
}

impl PartialEq for Source {
    fn eq(&self, o: &Self) -> bool {
        self.topo.faces.ptr_eq(&o.topo.faces)
            && self.topo.edges.ptr_eq(&o.topo.edges)
            && self.topo.nodes.ptr_eq(&o.topo.nodes)
            && Arc::ptr_eq(&self.terrain, &o.terrain)
            && match (&self.climate, &o.climate) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
            && self.relief == o.relief
            && self.hillshade == o.hillshade
            && self.radius == o.radius
    }
}

impl Source {
    fn of(doc: &Document) -> Option<Self> {
        let terrain = doc.terrain.clone()?;
        doc.style.relief.on().then(|| Self {
            topo: doc.topo.clone(),
            terrain,
            climate: doc.climate.as_deref().and_then(|p| p.shown()).cloned(),
            relief: doc.style.relief.clone(),
            hillshade: doc.style.hillshade.to_bits(),
            radius: doc.radius().to_bits(),
        })
    }
}

struct Shown {
    source: Source,
    land: (u64, Arc<RgbaImage>),
    sea: Option<(u64, Arc<RgbaImage>)>,
    classes: Vec<usize>,
    no_climate: bool,
}

struct Job {
    context: WorkContext,
    made: mpsc::Receiver<Result<(Document, GeoReport), String>>,
    started: std::time::Instant,
}

#[derive(Default)]
pub struct GeographyUi {
    pub open: bool,
    spec: GeoSpec,
    job: Option<Job>,
    report: Option<GeoReport>,
    error: Option<String>,
    shown: Option<Shown>,
    building: Option<(Source, mpsc::Receiver<Option<Rasters>>)>,
}

impl GeographyUi {
    #[cfg(test)]
    pub(crate) fn busy(&self) -> bool {
        self.job.is_some()
    }
    #[cfg(test)]
    pub(crate) fn spec_mut(&mut self) -> &mut GeoSpec {
        &mut self.spec
    }
    #[cfg(test)]
    pub(crate) fn relief_ready(&self) -> bool {
        self.shown.is_some()
    }
    /// The colouring of the pictures shown, once they are current.
    #[cfg(test)]
    pub(crate) fn relief_shown(&self, doc: &Document) -> Option<ReliefMode> {
        self.shown.as_ref().filter(|s| s.source.relief == doc.style.relief).map(|s| s.source.relief.mode)
    }
}

/// What was made, in a line.
fn report_text(r: &GeoReport) -> String {
    let mut s = crate::trf!(
        "最高 {:.0} m，陆地平均 {:.0} m，海拔 1500 m 以上占 {:.0}%，海洋最深 {:.0} m",
        r.highest_m,
        r.mean_m,
        r.mountain_share * 100.0,
        r.deepest_m
    );
    if r.from_map > 0 {
        s += &crate::trf!("；依地图上的 {} 处山峰、山脉与山地", r.from_map);
    }
    if r.rivers_kept > 0 {
        s += &crate::trf!("；{} 条已画河流顺谷入海", r.rivers_kept);
    }
    if !r.rivers_added.is_empty() {
        s += &crate::trf!("；新增河流 {}", r.rivers_added.join("、"));
    }
    if r.climate {
        s += tr("；已计算气候");
    }
    s
}

fn image(w: u32, h: u32, pixels: Vec<u8>) -> (u64, Arc<RgbaImage>) {
    (KEYS.fetch_add(1, Ordering::Relaxed), Arc::new(RgbaImage { w, h, pixels }))
}

impl App {
    pub fn geography_open(&mut self) {
        self.geography.open = true;
        self.geography.error = None;
    }

    /// Makes the geography in the background.
    pub(crate) fn geography_start(&mut self) {
        if self.geography.job.is_some() {
            return;
        }
        let (doc, spec) = (self.doc.clone(), self.geography.spec.clone());
        let (tx, made) = mpsc::channel();
        crate::perf_ui::spawn("生成地理", move || {
            let _ = tx.send(map_core::geogen::generate(&doc, &spec));
        });
        self.geography.error = None;
        self.geography.job = Some(Job { context: self.work_context(), made, started: std::time::Instant::now() });
    }

    /// Takes in the geography made and keeps the relief pictures current
    /// (called every frame).
    pub fn poll_geography(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.geography.job {
            match job.made.try_recv() {
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(60)),
                got => {
                    let got = got.unwrap_or_else(|_| Err(tr("生成地理意外中止").to_string()));
                    let Some(job) = self.geography.job.take() else { return };
                    if job.context != self.work_context() {
                        self.geography.error = Some(tr("地图在生成完成前已经改变：没有采用这次结果，请再生成一次").to_string());
                    } else {
                        match got {
                            Ok((mut doc, report)) => {
                                // shown at once, as a physical map
                                if doc.style.relief.mode == ReliefMode::None {
                                    doc.style.relief.mode = ReliefMode::Hypsometric;
                                }
                                let before = std::mem::replace(&mut self.doc, doc);
                                self.history.push(tr("生成地理"), before, &self.doc);
                                self.dirty = true;
                                let text = report_text(&report);
                                self.set_status(crate::trf!("生成地理：{text}（Ctrl+Z 撤销）"), false);
                                self.geography.report = Some(report);
                            }
                            Err(e) => {
                                let e = crate::i18n::message(e);
                                self.set_status(crate::trf!("生成地理失败：{e}"), true);
                                self.geography.error = Some(e);
                            }
                        }
                    }
                }
            }
        }
        // the relief pictures
        let Some(source) = Source::of(&self.doc) else {
            self.geography.shown = None;
            self.geography.building = None;
            return;
        };
        if self.geography.shown.as_ref().is_some_and(|s| s.source == source) {
            self.geography.building = None;
            return;
        }
        if let Some((s, rx)) = &self.geography.building {
            if *s == source {
                match rx.try_recv() {
                    Ok(r) => {
                        self.geography.building = None;
                        self.geography.shown = r.map(|r| Shown {
                            source,
                            land: image(r.w, r.h, r.land),
                            sea: r.sea.map(|px| image(r.w, r.h, px)),
                            classes: r.classes,
                            no_climate: r.no_climate,
                        });
                    }
                    Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(60)),
                    Err(mpsc::TryRecvError::Disconnected) => self.geography.building = None,
                }
                return;
            }
        }
        let (tx, rx) = mpsc::channel();
        let s = source.clone();
        let repaint = ctx.clone();
        crate::perf_ui::spawn("地形设色", move || {
            let water = relief::water_mask_of(&s.topo, s.terrain.w as usize, s.terrain.h as usize);
            let _ = tx.send(relief::rasters_of(&s.terrain, s.climate.as_deref(), Some(&water), &s.relief, f32::from_bits(s.hillshade), f64::from_bits(s.radius)));
            repaint.request_repaint();
        });
        self.geography.building = Some((source, rx));
    }

    /// Whether the relief takes the place of the plain hill shading.
    pub(crate) fn relief_drawn(&self) -> bool {
        self.doc.style.relief.on() && self.doc.terrain.is_some()
    }

    /// The relief pictures for one view: the sea's under the land, the
    /// land's over it.
    pub(crate) fn relief_frames(&self, kind: ViewKind, cam: &Camera2D, globe: &GlobeCamera, w: f32, h: f32) -> Vec<UnderlayFrame> {
        let Some(s) = self.geography.shown.as_ref().filter(|_| self.relief_drawn()) else { return vec![] };
        let frame = |(key, img): &(u64, Arc<RgbaImage>), opacity: f32, above_land: bool| {
            let g = map_core::terrain::global_georef(img.w, img.h);
            let size = [img.w, img.h];
            let uniform = match kind {
                ViewKind::Flat => UnderlayUniform::for_2d(&g, size, opacity, cam, w, h),
                ViewKind::Globe => UnderlayUniform::for_globe(&g, size, opacity, globe, w, h),
            };
            UnderlayFrame { key: *key, image: img.clone(), uniform, above_land }
        };
        let mut out = vec![];
        if let Some(sea) = &s.sea {
            out.push(frame(sea, 1.0, false));
        }
        out.push(frame(&s.land, 1.0, true));
        out
    }

    /// The relief's legend in the map's lower left corner.
    pub(crate) fn relief_legend(&self, ctx: &egui::Context, vg: &ViewGeom) {
        let Some(s) = self.geography.shown.as_ref().filter(|_| self.relief_drawn()) else { return };
        let mode = if s.no_climate { ReliefMode::Hypsometric } else { s.source.relief.mode };
        let at = egui::pos2(vg.rect.left() + 10.0, vg.rect.bottom() - 10.0);
        egui::Area::new(egui::Id::unique(("relief-legend", vg.kind.index())))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).inner_margin(6.0).show(ui, |ui| {
                    ui.set_max_width(240.0);
                    ui.label(RichText::new(tr(mode.label())).small().strong());
                    match mode {
                        ReliefMode::Hypsometric | ReliefMode::None => {
                            let stops = relief::legend_heights();
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for (_, c) in &stops {
                                    let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 10.0), egui::Sense::hover());
                                    ui.painter().rect_filled(r, 0.0, Color32::from_rgb(c[0], c[1], c[2]));
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for (h, _) in &stops {
                                    ui.add_sized([24.0, 10.0], egui::Label::new(RichText::new(if *h >= 1000.0 { format!("{}k", h / 1000.0) } else { format!("{h}") }).size(9.0)));
                                }
                            });
                            ui.label(RichText::new(tr("海拔（米）")).size(9.0).weak());
                        }
                        ReliefMode::Natural | ReliefMode::Climate => {
                            for k in s.classes.iter().take(10) {
                                let c = if mode == ReliefMode::Natural { relief::NATURAL[*k] } else { map_core::climate::koppen::COLOURS[*k] };
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 10.0), egui::Sense::hover());
                                    ui.painter().rect_filled(r, 2.0, Color32::from_rgb(c[0], c[1], c[2]));
                                    ui.label(RichText::new(format!("{} {}", map_core::climate::koppen::CODES[*k], tr(map_core::climate::koppen::NAMES[*k]))).size(10.0));
                                });
                            }
                            if s.classes.len() > 10 {
                                ui.label(RichText::new(crate::trf!("另有 {} 类", s.classes.len() - 10)).size(9.0).weak());
                            }
                        }
                    }
                });
            });
    }

    /// The relief's settings (shared by the window and the style panel).
    pub(crate) fn relief_controls(&mut self, ui: &mut egui::Ui) {
        let before = self.doc.style.relief.clone();
        let has_climate = self.doc.climate.as_deref().and_then(|p| p.shown()).is_some();
        let r = &mut self.doc.style.relief;
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("地形设色"));
            for m in ReliefMode::ALL {
                let tip = match m {
                    ReliefMode::None => "按国家着色，只显示地形晕渲",
                    ReliefMode::Hypsometric => "按海拔分层设色：低地绿、高原黄褐、高山棕、雪峰白，海洋由浅到深的蓝",
                    ReliefMode::Natural => "按各地气候（随海拔递减的气温）推出的地表：雨林、草原、荒漠、森林、苔原与冰原",
                    ReliefMode::Climate => "柯本气候分类的标准配色",
                };
                ui.radio_value(&mut r.mode, m, tr(m.label())).on_hover_text(tr(tip));
            }
        });
        if matches!(r.mode, ReliefMode::Natural | ReliefMode::Climate) && !has_climate {
            ui.colored_label(ui.visuals().warn_fg_color, tr("还没有气候结果：暂按海拔分层设色。生成地理时勾选“气候”，或运行一次行星气候。"));
        }
        if r.mode != ReliefMode::None {
            ui.horizontal(|ui| {
                ui.label(tr("覆盖程度"));
                ui.add(egui::Slider::new(&mut r.opacity, 0.2..=1.0).fixed_decimals(2))
                    .on_hover_text(tr("设色盖住国家颜色的程度；国界线与名称照常显示"));
            });
            ui.checkbox(&mut r.sea, tr("海洋按水深设色"));
        }
        if self.doc.style.relief != before {
            self.dirty = true;
        }
    }

    pub fn geography_window(&mut self, ctx: &egui::Context) {
        if !self.geography.open {
            return;
        }
        let mut open = true;
        let mut start = false;
        let mut reroll = false;
        let paper = self.doc.paper.is_some();
        let has_terrain = self.doc.terrain.is_some();
        egui::Window::new(tr("生成地理")).open(&mut open).default_width(420.0).resizable(false).show(ctx, |ui| {
            ui.label(tr("为已经画好的地图生成地形、水深、河流与气候：海岸、湖泊、国界与已画的河流都不移动。"));
            ui.weak(tr("与新世界向导、套索和速写画笔不同，这里不添加陆地，也不改变形状，只为现有地图补上自然地理。"));
            ui.weak(tr("地图上的山峰与火山符号、画成“山形”的线路、名称含“山”“岭”“高原”的斜线区域都会被当作山地；已画的河流会刻出一路向下的河谷。"));
            if paper {
                ui.colored_label(ui.visuals().warn_fg_color, tr("纸面地图没有经纬度，不能生成地理。"));
                return;
            }
            ui.separator();
            let spec = &mut self.geography.spec;
            egui::Grid::new("geogen").num_columns(2).show(ui, |ui| {
                ui.label(tr("精细程度"));
                ui.horizontal(|ui| {
                    ui.radio_value(&mut spec.per_degree, 4, tr("标准（1/4 度）"));
                    ui.radio_value(&mut spec.per_degree, 8, tr("精细（1/8 度，较慢）"));
                });
                ui.end_row();
                ui.label(tr("山地多少"));
                ui.add(egui::Slider::new(&mut spec.relief, 0.3..=2.0).fixed_decimals(1)).on_hover_text(tr("1 约与地球相当；越大山脉越多越长"));
                ui.end_row();
                ui.label(tr("最高峰"));
                ui.add(egui::Slider::new(&mut spec.peak_m, 1000.0..=12000.0).step_by(100.0).suffix(" m"));
                ui.end_row();
                ui.label(tr("河流侵蚀"));
                ui.add(egui::Slider::new(&mut spec.erosion, 0.0..=1.0).fixed_decimals(2)).on_hover_text(tr("越大，河谷越深、山脊越分明"));
                ui.end_row();
                ui.label(tr("补充河流"));
                ui.add(egui::Slider::new(&mut spec.rivers, 0..=40)).on_hover_text(tr("在没有画河流的大流域里补上主河道并命名（0 为不补）"));
                ui.end_row();
                ui.label(tr("气候"));
                ui.checkbox(&mut spec.climate, tr("按新地形计算逐月气候"));
                ui.end_row();
            });
            if has_terrain {
                ui.colored_label(ui.visuals().warn_fg_color, tr("地图已有地形：生成会替换它（可撤销）。"));
            }
            ui.horizontal(|ui| {
                let busy = self.geography.job.is_some();
                start = ui.add_enabled(!busy, egui::Button::new(RichText::new(tr("生成")).strong())).clicked();
                reroll = ui.add_enabled(!busy && has_terrain, egui::Button::new(tr("换一种"))).on_hover_text(tr("用另一个随机种子重新生成")).clicked();
                if let Some(job) = &self.geography.job {
                    ui.spinner();
                    ui.weak(crate::trf!("正在生成… {:.0} 秒", job.started.elapsed().as_secs_f32()));
                }
            });
            if let Some(e) = &self.geography.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            if let Some(r) = &self.geography.report {
                ui.weak(report_text(r));
            }
            if self.doc.terrain.is_some() {
                ui.separator();
                self.relief_controls(ui);
                ui.horizontal(|ui| {
                    ui.label(tr("地形晕渲"));
                    if ui.add(egui::Slider::new(&mut self.doc.style.hillshade, 0.0..=1.0).fixed_decimals(2)).changed() {
                        self.dirty = true;
                    }
                });
            }
        });
        if reroll {
            self.geography.spec.seed = self.geography.spec.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) >> 11;
        }
        if start || reroll {
            self.geography_start();
        }
        self.geography.open = open;
    }
}

#[cfg(test)]
mod tests {
    use crate::app::App;
    use map_core::relief::ReliefMode;

    #[test]
    fn geography_is_made_for_the_map_in_one_step_and_drawn_as_a_physical_map() {
        if std::env::var_os("ATLAS_GEO_CHILD").is_none() {
            let exe = std::env::current_exe().unwrap();
            let dir = std::env::temp_dir().join(format!("atlas-geo-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let status = std::process::Command::new(exe)
                .args(["--exact", "geography_ui::tests::geography_is_made_for_the_map_in_one_step_and_drawn_as_a_physical_map", "--nocapture"])
                .env("ATLAS_GEO_CHILD", "1")
                .env("ATLAS_PREFS", dir.join("prefs.json"))
                .status()
                .unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(status.success());
            return;
        }
        let ctx = eframe::egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&cc, None, None);
        app.doc = map_core::sample::demo_world();
        app.doc.terrain = None;
        app.doc.climate = None;
        let (faces, rivers) = (app.doc.topo.faces.len(), app.doc.rivers.len());
        app.geography.spec_mut().per_degree = 1;
        app.geography.spec_mut().rivers = 2;
        app.geography_start();
        let t0 = std::time::Instant::now();
        while app.geography.busy() {
            assert!(t0.elapsed().as_secs() < 120, "the geography took too long");
            app.poll_geography(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(app.doc.terrain.is_some(), "{:?}", app.geography.error);
        assert!(app.doc.climate.as_ref().is_some_and(|c| c.current.is_some()));
        assert_eq!(app.doc.topo.faces.len(), faces, "nothing drawn moved");
        assert!(app.doc.rivers.len() >= rivers);
        assert_eq!(app.doc.style.relief.mode, ReliefMode::Hypsometric, "shown as a physical map at once");
        // one undo step takes it all away
        assert!(app.history.undo(&mut app.doc).is_some());
        assert!(app.doc.terrain.is_none() && app.doc.rivers.len() == rivers);
        assert!(app.history.redo(&mut app.doc).is_some());
        // the relief pictures are made in the background, the sea under the land
        let t0 = std::time::Instant::now();
        while !app.geography.relief_ready() {
            assert!(t0.elapsed().as_secs() < 60);
            app.poll_geography(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let vg = app.test_view();
        let frames = app.relief_frames(vg.kind, &vg.cam, &vg.globe, 1200.0, 800.0);
        assert_eq!(frames.iter().map(|f| f.above_land).collect::<Vec<_>>(), vec![false, true]);
        let all = app.underlay_frames(vg.kind, &vg.cam, &vg.globe, 1200.0, 800.0);
        assert_eq!(all.len(), 2, "the relief takes the place of the plain hill shading");
        // natural colours from the climate just made
        app.doc.style.relief.mode = ReliefMode::Natural;
        while app.geography.relief_ready() && app.geography.shown.as_ref().is_some_and(|s| s.source.relief.mode != ReliefMode::Natural) || !app.geography.relief_ready() {
            assert!(t0.elapsed().as_secs() < 60);
            app.poll_geography(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let s = app.geography.shown.as_ref().unwrap();
        assert!(!s.no_climate && !s.classes.is_empty());
        let key = s.land.0;
        // an edit away from the shapes (a place renamed) keeps the pictures;
        // a coast moved makes them again
        let before = app.doc.clone();
        let city = *app.doc.entities.keys().next().unwrap();
        app.doc.entities.get_mut(&city).unwrap().name = "改名城".into();
        app.history.push("改名", before, &app.doc);
        app.poll_geography(&ctx);
        assert!(app.geography.building.is_none() && app.geography.shown.as_ref().is_some_and(|s| s.land.0 == key));
        let before = app.doc.clone();
        let edge = *app.doc.topo.edges.iter().find(|(_, e)| !e.pts.is_empty()).unwrap().0;
        let mut e = app.doc.topo.edges[&edge].clone();
        e.pts[0].lat += 0.01;
        app.doc.topo.edges.insert(edge, e);
        app.history.push("移岸", before, &app.doc);
        app.poll_geography(&ctx);
        assert!(app.geography.building.is_some(), "the pictures are made again");
        // a political map again: nothing drawn over the land
        app.doc.style.relief.mode = ReliefMode::None;
        app.poll_geography(&ctx);
        assert!(app.relief_frames(vg.kind, &vg.cam, &vg.globe, 1200.0, 800.0).is_empty());
    }
}
