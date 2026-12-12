//! Map views (2D projection and globe), editing tools and overlays.
//! Both views convert the pointer to lon/lat first, so every tool works in
//! either view.

use crate::app::App;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use eframe::egui_wgpu;
use map_core::geom::{self, LonLat};
use map_core::topo::{FaceKind, BACKGROUND};
use map_core::EntityKind;
use map_render::camera::{Camera2D, GlobeCamera, GlobeProjection};
use map_render::gpu::{globe_raster_zoom, FrameData, GlobeDetail, LineStyle, MapGpu, ViewUniform};
use map_render::tess::rgba;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    DrawLand,
    DrawLake,
    Split,
    /// Redraw a stretch of border: the land between old and new line changes hands.
    Redraw,
    EditVertex,
    Assign,
    City,
    River,
    MergeFaces,
    Align,
    /// Place country labels by hand.
    Label,
    /// Point symbols: peaks, battles, ports...
    Symbol,
    /// Hatched areas: disputed, occupied, claimed...
    Hatch,
    /// Measure lengths and areas (nothing is saved).
    Measure,
    /// Bézier curves: rivers, routes and hatched areas (see `curve_ui`).
    Pen,
    /// Takes a feature's look (and style) to the selected features.
    Eyedropper,
    /// Streets, buildings and plots at the street scale (see `urban_ui`).
    Urban,
    /// An outline recognised and filled with what suits it (see `lasso_ui`).
    Lasso,
    /// One brush for everything: each stroke read from where it lies (see
    /// `sketch_ui`).
    Sketch,
}

impl Tool {
    /// Open lines that start and end on an existing boundary.
    pub fn ends_on_boundary(self) -> bool {
        matches!(self, Tool::Split | Tool::Redraw)
    }

    pub const ALL: [Tool; 20] = [
        Tool::Select,
        Tool::Sketch,
        Tool::DrawLand,
        Tool::DrawLake,
        Tool::Split,
        Tool::Redraw,
        Tool::EditVertex,
        Tool::Assign,
        Tool::MergeFaces,
        Tool::City,
        Tool::River,
        Tool::Pen,
        Tool::Label,
        Tool::Symbol,
        Tool::Hatch,
        Tool::Urban,
        Tool::Lasso,
        Tool::Eyedropper,
        Tool::Measure,
        Tool::Align,
    ];

    /// The name without the shortcut letter.
    pub fn name(self) -> &'static str {
        let l = self.label();
        l.rsplit_once("  ").map_or(l, |x| x.0)
    }

    /// The name as written (Chinese), without its key.
    pub fn source_name(self) -> &'static str {
        let l = self.source_label();
        l.rsplit_once("  ").map_or(l, |x| x.0)
    }

    /// The key that selects the tool.
    pub fn key(self) -> egui::Key {
        use egui::Key;
        match self {
            Tool::Select => Key::V,
            Tool::DrawLand => Key::L,
            Tool::DrawLake => Key::K,
            Tool::Split => Key::S,
            Tool::Redraw => Key::G,
            Tool::EditVertex => Key::E,
            Tool::Assign => Key::B,
            Tool::MergeFaces => Key::M,
            Tool::City => Key::C,
            Tool::River => Key::R,
            Tool::Align => Key::A,
            Tool::Label => Key::T,
            Tool::Symbol => Key::Y,
            Tool::Hatch => Key::H,
            Tool::Measure => Key::D,
            Tool::Pen => Key::P,
            Tool::Eyedropper => Key::I,
            Tool::Urban => Key::U,
            Tool::Lasso => Key::O,
            Tool::Sketch => Key::N,
        }
    }

    /// The tool's name in the interface's language.
    pub fn label(self) -> &'static str {
        crate::i18n::tr(self.source_label())
    }

    /// What the tool does, in the interface's language.
    pub fn help(self) -> &'static str {
        crate::i18n::tr(self.source_help())
    }

    /// The name as written (Chinese).
    pub fn source_label(self) -> &'static str {
        match self {
            Tool::Select => "选择 / 浏览  V",
            Tool::DrawLand => "绘制陆地  L",
            Tool::DrawLake => "绘制湖泊  K",
            Tool::Split => "切分 / 画边界  S",
            Tool::Redraw => "重画国界  G",
            Tool::EditVertex => "编辑顶点  E",
            Tool::Assign => "领土画笔  B",
            Tool::MergeFaces => "合并相邻面  M",
            Tool::City => "添加城市  C",
            Tool::River => "河流 / 线路  R",
            Tool::Align => "配准参考图  A",
            Tool::Label => "标注  T",
            Tool::Symbol => "地图符号  Y",
            Tool::Hatch => "斜线区域  H",
            Tool::Measure => "测量  D",
            Tool::Pen => "钢笔 / 曲线  P",
            Tool::Eyedropper => "吸管  I",
            Tool::Urban => "城市街区  U",
            Tool::Lasso => "所圈即生成  O",
            Tool::Sketch => "速写画笔  N",
        }
    }

    /// What the tool does, as written (Chinese).
    pub fn source_help(self) -> &'static str {
        match self {
            Tool::Select => "单击选择国家/地区；拖动平移（球体为旋转），滚轮缩放。",
            Tool::DrawLand => "单击加点或按住拖动手绘；靠近边界/海岸自动吸附，两点都在边界上时沿边界描线（Ctrl 临时关闭）；Shift 约束 15° 方向；拖动草稿点移动、拖动中点插入、右键删除；单击起点/双击/回车完成，Backspace 撤回，Esc 取消。",
            Tool::DrawLake => "与绘制陆地相同的操作；画出的区域变为水域（可跨越边界）。",
            Tool::Split => "从边界上一点开始，单击或拖动手绘穿过面内部，落到边界上即完成 → 一个面切成两个；草稿点可拖动、右键删除。",
            Tool::Redraw => "从边界上一点出发画新的走向，落回边界即完成：新旧边界之间的土地归对侧所有（对侧是海则变为水域）。这是领土变化，选了年份时只从该年起生效，更早的地图不变。光标停在边界上时预览移交的区域。",
            Tool::EditVertex => "拖动顶点（共享边界两侧同步）；拖动边上任意位置插入新顶点；右键删除顶点。",
            Tool::Assign => "左键单击/拖动把陆地分配给“当前画笔国家”；右键取消归属；Shift+单击（或勾选“填充”）把相连的一整片分配给它。",
            Tool::MergeFaces => "依次单击两个相邻的面，删除它们之间的边界。",
            Tool::City => "单击空白处添加城市（自动归属所在国家）；单击城市选中，拖动城市移动，右键城市删除。",
            Tool::River => "单击添加折线点，双击或回车结束；工具面板中选择画河流还是线路（道路、商路、行军路线）。点会吸附到同类线的端点和线上（线路还吸附到城市），Ctrl 临时关闭；从一条线的端点开始（或在端点结束）会延长那条线。画好的线用选择工具单击选中。",
            Tool::Align => "把参考图片上的地物拖到它的真实位置，图片随之变形对齐；右键单击配准点删除。",
            Tool::Measure => "单击各点沿大圆测量距离，单击第一个点闭合并给出面积；右键撤回一个点，Esc 清除。按本星球半径计算，不会保存。",
            Tool::Hatch => "像绘制陆地一样画出区域（单击加点或拖动手绘，可吸附并沿边界描线；单击起点/双击/回车完成），用斜线标出争议、占领、势力范围等；不改变领土归属。单击区域边线选中，在国家页的面板中修改。",
            Tool::Symbol => "单击空白处放置符号（山峰、战役、首都、港口、要塞、遗址），单击选中，拖动移动，右键或 Delete 删除；可命名并设置显示的年份范围（未选年份时全部显示）。",
            Tool::Pen => "用贝塞尔曲线画河流、线路或斜线区域（在选项栏选择）：单击放尖角锚点，按住拖动放平滑锚点并拉出控制柄；画区域时单击第一个锚点闭合；双击或回车完成，右键或 Backspace 撤回上一个锚点，Esc 放弃。没有在画时，单击一条线或区域选中它，拖动其锚点与控制柄修改。",
            Tool::Eyedropper => "先用选择工具选中要修改的线路、区域、文字或符号，再用吸管单击作样板的要素：所选的同类要素换成它的外观；样板使用某个样式时，它们也使用这个样式。",
            Tool::Urban => "放大到街道尺度绘制城市：街道（单击加点，宽度以米计）、建筑（可整理成直角或三点画矩形）、地块（公园、广场、水面等），或圈出一片范围自动生成街道、街区与建筑并给出人口与岗位，预览后应用。点会吸附到已有街道与转角，接近直角时取直角，长度取整到米；Ctrl 临时关闭，Shift 约束 15° 方向。",
            Tool::Lasso => "圈出一片范围（像绘制陆地一样单击加点或拖动手绘，可吸附并沿边界描线），工具识别其中的陆地与水域、归属、城市、河流和高度，推荐适合生成的内容：城镇、岛屿、聚落与道路、湖泊、林地或山地；生成的城市带有人口数据。先在地图上预览，在工具面板中换一种、改参数或换种子，应用后可一步撤销。",
            Tool::Sketch => "一支笔画出整个世界：在海上画一圈成陆地，从国家的海岸圈向海上扩大它，在陆地上画圈成新国家（一国境内为它的新地区，很小时为城镇街区）；从陆地画到水边成河流，横穿一国成新国界，连起两座城市成道路；点一下成城市。松手即画成，自动命名、配色，第一座城市成为首都；旁边的卡片说明这一笔被看作什么，可以一键改成别的，或撤销这一笔。",
            Tool::Label => "双击空白处添加地图文字；拖动国家标注到想要的位置（所有年份相同，始终显示，导出同样生效）；单击标注选中国家，在国家属性中旋转、缩放、隐藏或恢复自动。此工具下显示全部标注（含被避让和隐藏的）。",
        }
    }
}

/// What the draw-land tool does where the shape overlaps existing land.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DrawMode {
    Province(map_core::EntityId),
    AddLand,
    Expand,
    Take,
    /// Create a new country holding the whole drawn area.
    NewCountry,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    Flat,
    Globe,
}

impl ViewKind {
    /// Slot shared by viewport state for the flat map and the globe.
    pub(crate) fn index(self) -> usize {
        match self { Self::Flat => 0, Self::Globe => 1 }
    }
}

/// Screen ⇄ lon/lat mapping of one view.
#[derive(Clone, Copy)]
pub struct ViewGeom {
    pub kind: ViewKind,
    pub rect: Rect,
    pub cam: Camera2D,
    pub globe: GlobeCamera,
    projection: Option<GlobeProjection>,
    paper: Option<map_core::paper::Paper>,
}

#[cfg(test)]
impl crate::app::App {
    /// A flat view of the map in a window of 1200 × 800 pixels.
    pub(crate) fn test_view(&self) -> ViewGeom {
        ViewGeom::new(ViewKind::Flat, Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0)), self.cam2d, self.globe)
    }
}

impl ViewGeom {
    fn new(kind: ViewKind, rect: Rect, cam: Camera2D, globe: GlobeCamera) -> Self {
        let projection = (kind == ViewKind::Globe).then(|| globe.projection(rect.width() as f64, rect.height() as f64));
        Self { kind, rect, cam, globe, projection, paper: None }
    }
    fn d(&self, p: Pos2) -> [f64; 2] {
        let c = self.rect.center();
        [(p.x - c.x) as f64, (p.y - c.y) as f64]
    }
    pub fn to_lonlat(&self, p: Pos2) -> Option<LonLat> {
        if self.paper_rect().is_some_and(|rect| !rect.contains(p)) {
            return None;
        }
        match self.kind {
            ViewKind::Flat => self.cam.screen_to_lonlat(self.d(p)),
            ViewKind::Globe => self.projection?.pick(self.d(p)),
        }
    }
    fn paper_rect(&self) -> Option<Rect> {
        let [x, y] = self.paper?.half_extents();
        let a = self.to_screen(LonLat::new(-x, y))?;
        let b = self.to_screen(LonLat::new(x, -y))?;
        Some(Rect::from_two_pos(a, b))
    }
    pub fn to_screen(&self, ll: LonLat) -> Option<Pos2> {
        let c = self.rect.center();
        let s = match self.kind {
            ViewKind::Flat => Some(self.cam.lonlat_to_screen(ll)),
            ViewKind::Globe => self.projection?.project(ll),
        }?;
        Some(Pos2::new(c.x + s[0] as f32, c.y + s[1] as f32))
    }
    /// Degrees corresponding to `px` screen pixels at `p`.
    pub fn deg_per_px(&self, p: Pos2, px: f32) -> f64 {
        match (self.to_lonlat(p), self.to_lonlat(p + Vec2::new(px, 0.0))) {
            (Some(a), Some(b)) => geom::geo_dist_deg(a, b).max(1e-9),
            _ => 1.0,
        }
    }
    /// Metres on the ground per screen pixel at the view's middle, on a
    /// planet of radius `radius_km`.
    pub fn metres_per_px(&self, radius_km: f64) -> f64 {
        self.deg_per_px(self.rect.center(), 1.0).to_radians() * radius_km * 1000.0
    }

    pub fn px_per_deg(&self) -> f64 {
        match self.kind {
            ViewKind::Flat => self.cam.zoom * std::f64::consts::PI / 180.0,
            ViewKind::Globe => {
                self.globe.px_per_rad(self.rect.width() as f64, self.rect.height() as f64) * std::f64::consts::PI / 180.0
            }
        }
    }
}

#[derive(Default)]
pub struct GlobeInertia {
    velocity: Vec2,
    last_drag: f64,
    dragging: bool,
    surface: Option<(u64, u64, u64)>,
    warm_after: f64,
}

impl GlobeInertia {
    pub fn stop(&mut self) {
        self.velocity = Vec2::ZERO;
        self.dragging = false;
    }

    fn record(&mut self, delta: Vec2, velocity: Vec2, now: f64, speed_limit: f32) {
        if delta != Vec2::ZERO {
            let speed = velocity.length();
            self.velocity = velocity * (speed_limit / speed.max(speed_limit));
            self.last_drag = now;
        }
    }

    fn coast(&mut self, released: bool, held: bool, now: f64, dt: f32) -> Vec2 {
        if held || (released && now - self.last_drag > 0.10) || self.velocity.length_sq() < 12.0 * 12.0 {
            self.stop();
            return Vec2::ZERO;
        }
        let decay = (-dt.clamp(0.0, 0.05) / 0.115).exp();
        let step = self.velocity * (0.115 * (1.0 - decay));
        self.velocity *= decay;
        step
    }

    fn detail(&mut self, ctx: &egui::Context, surface: (u64, u64, u64), moving: bool) -> GlobeDetail {
        let (now, held) = ctx.input(|i| (i.time, i.pointer.any_down()));
        if self.surface != Some(surface) {
            self.surface = Some(surface);
            self.warm_after = now + 0.12;
        }
        if moving {
            return GlobeDetail::Moving;
        }
        if held {
            return GlobeDetail::Full;
        }
        if now < self.warm_after {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(self.warm_after - now));
            return GlobeDetail::Full;
        }
        GlobeDetail::Prewarm
    }
}

/// The zoom of one point of wheel travel (40 points a notch: about 17 %).
const WHEEL_ZOOM: f64 = 0.004;

struct MapCallback(
    FrameData, Option<(map_perf::Trace, Option<u64>)>, ViewKind, Option<map_render::gpu::GlassPatch>,
);

struct GlassCallback(u32);

impl egui_wgpu::CallbackTrait for GlassCallback {
    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut egui_wgpu::wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        if let Some(gpu) = resources.get::<MapGpu>() {
            gpu.paint_glass(pass, self.0);
        }
    }
}

impl egui_wgpu::CallbackTrait for MapCallback {
    fn prepare(
        &self,
        device: &egui_wgpu::wgpu::Device,
        queue: &egui_wgpu::wgpu::Queue,
        _sd: &egui_wgpu::ScreenDescriptor,
        enc: &mut egui_wgpu::wgpu::CommandEncoder,
        res: &mut egui_wgpu::CallbackResources,
    ) -> Vec<egui_wgpu::wgpu::CommandBuffer> {
        let _measurement = self.1.as_ref().map(|(trace, frame)| trace.span("绘制回调",
            if self.2 == ViewKind::Flat { "二维绘制准备 · ms" } else { "球体绘制准备 · ms" }, *frame));
        if let Some(gpu) = res.get_mut::<MapGpu>() {
            gpu.prepare(device, queue, enc, &self.0);
            if let Some(patch) = self.3 {
                let _glass = self.1.as_ref().map(|(trace, frame)| trace.span("绘制回调", "工作室毛玻璃 · ms", *frame));
                gpu.prepare_glass(device, queue, enc, &self.0, patch);
            }
        }
        vec![]
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut egui_wgpu::wgpu::RenderPass<'static>, res: &egui_wgpu::CallbackResources) {
        let _measurement = self.1.as_ref().map(|(trace, frame)| trace.span("绘制回调",
            if self.2 == ViewKind::Flat { "二维命令编码 · ms" } else { "球体命令编码 · ms" }, *frame));
        if let Some(gpu) = res.get::<MapGpu>() {
            gpu.paint(pass, self.0.view_id);
        }
    }
}

impl App {
    /// Zooming with the wheel, a trackpad or a pinch, with the pointer at the
    /// offset `at` (px from the view's centre): turns of a mouse wheel go
    /// through the spring, a trackpad's own smooth steps straight to the
    /// camera. Whether the globe moved.
    fn zoom_input(&mut self, ui: &egui::Ui, kind: ViewKind, at: [f64; 2], size: Vec2) -> bool {
        let (wheel, pad, pinch) = ui.input(|i| {
            let (mut wheel, mut pad) = (0.0f64, 0.0f64);
            for e in &i.events {
                let egui::Event::MouseWheel { unit, delta, source, modifiers, .. } = e else { continue };
                // (with Ctrl it is a zoom gesture, which egui hands over below)
                if modifiers.ctrl || modifiers.command {
                    continue;
                }
                let points = f64::from(match unit {
                    egui::MouseWheelUnit::Line => delta.y * 40.0,
                    egui::MouseWheelUnit::Point => delta.y,
                    egui::MouseWheelUnit::Page => delta.y * i.viewport_rect().height(),
                });
                let smooth = match source {
                    egui::MouseWheelSource::Trackpad | egui::MouseWheelSource::Momentum => true,
                    _ => matches!(unit, egui::MouseWheelUnit::Point) && points.abs() < 8.0,
                };
                if smooth {
                    pad += points;
                } else {
                    wheel += points;
                }
            }
            (wheel, pad, f64::from(i.zoom_delta()))
        });
        let direct = (pad * 0.0025).exp() * pinch;
        if wheel == 0.0 && direct == 1.0 {
            return false;
        }
        self.fit_flight = false;
        // (a zoom of one's own ends a flight, whichever way it is made)
        self.motion.cancel_flight(kind);
        match kind {
            ViewKind::Flat => {
                if direct != 1.0 {
                    self.cam2d.zoom_at(at, direct);
                    self.motion.seen_flat(&self.cam2d);
                }
                if wheel != 0.0 {
                    self.motion.zoom_flat((wheel * WHEEL_ZOOM).exp(), at);
                }
                self.nav_touched = true;
                false
            }
            ViewKind::Globe => {
                self.globe_inertia.stop();
                if direct != 1.0 {
                    self.globe.zoom_at(at, direct, f64::from(size.x), f64::from(size.y));
                    self.motion.seen_globe(&self.globe);
                }
                if wheel != 0.0 {
                    self.motion.zoom_globe((wheel * WHEEL_ZOOM).exp(), at);
                }
                true
            }
        }
    }

    fn line_styles(&self, ppp: f32, detail: crate::map_detail::Detail) -> [LineStyle; map_render::gpu::LINE_CLASSES] {
        let s = &self.doc.style;
        let ls = |c: [u8; 4], w: f32| LineStyle { color: rgba(c), width: w * ppp };
        // the ranks' borders, told apart at any scale: a province's is drawn
        // stronger the closer one looks, nearer the countries' colour; those
        // below are finer and fainter, and give way as the next comes in
        let admin = |rank: usize, weight: f32| {
            let depth = detail.depth(rank);
            let (mix, grow) = match rank {
                1 => (0.55, 1.0 + 0.95 * depth),
                2 => (0.12, 1.0 + 0.35 * depth),
                _ => (0.0, 1.0 + 0.15 * depth),
            };
            let blend = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * mix) as u8;
            let c = [blend(s.internal[0], s.border[0]), blend(s.internal[1], s.border[1]), blend(s.internal[2], s.border[2]), s.internal[3]];
            let mut style = ls(c, s.internal_width * weight * grow);
            style.color[3] *= detail.opacity(rank) * [1.0, 0.82, 0.62, 0.5][(rank - 1).min(3)];
            if rank == 1 {
                style.color[3] = (style.color[3] * (1.0 + 0.2 * depth)).min(1.0);
            }
            style
        };
        let border = ls(s.border, s.border_width * (1.0 + 0.5 * detail.depth(0)));
        [
            ls(s.coast, s.coast_width),
            border,
            admin(1, 1.5),
            ls(s.river, s.river_width),
            ls([255, 120, 0, 255], 2.6),
            ls([20, 90, 220, 220], 1.8),
            ls([255, 255, 255, 90], 0.8),
            ls(s.overlay_color, s.overlay_width),
            // land changed hands in a local view
            ls([215, 35, 35, 255], 2.4),
            // the coast bands, widest first
            ls(s.glow_bands()[0], s.coast_glow_width * 2.0),
            ls(s.glow_bands()[1], s.coast_glow_width * 4.0 / 3.0),
            ls(s.glow_bands()[2], s.coast_glow_width * 2.0 / 3.0),
            admin(2, 1.1),
            admin(3, 0.9),
            admin(4, 0.75),
        ]
    }

    pub fn map_view(&mut self, ui: &mut egui::Ui, kind: ViewKind, rect: Rect) {
        self.map_view_with_glass(ui, kind, rect, None);
    }

    pub(crate) fn map_view_with_glass(&mut self, ui: &mut egui::Ui, kind: ViewKind, rect: Rect, glass: Option<Rect>) {
        let _measurement = crate::perf_ui::span("画布", if kind == ViewKind::Flat { "二维画布" } else { "球体画布" });
        let id = ui.scope_id().with(match kind {
            ViewKind::Flat => "flat",
            ViewKind::Globe => "globe",
        });
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        if kind == ViewKind::Flat {
            // keep the whole world in view on resize until the user navigates
            if !self.nav_touched && (rect.size() - self.last_flat_rect.size()).length() > 1.0 {
                self.fit_pending = true;
            }
            self.last_flat_rect = rect;
        }
        if self.fit_pending && kind == ViewKind::Flat {
            let bounds = if let Some(paper) = self.doc.paper {
                paper.bounds()
            } else if let Some((view, [lon, lat])) = self.doc.home_view
                .filter(|view| view.valid() && view.projection == self.cam2d.proj && view.central_meridian == self.cam2d.lon0)
                .and_then(|view| view.flat_extent.map(|extent| (view, extent)))
            {
                let min_lat = (view.globe_latitude - lat * 0.5).max(-90.0);
                let max_lat = (view.globe_latitude + lat * 0.5).min(90.0);
                let project = |lon, lat| self.cam2d.proj.forward_deg(lon, lat);
                let (x, y) = (project(-lon * 0.5, min_lat), project(lon * 0.5, max_lat));
                let half_width = project(lon * 0.5, 0.0_f64.clamp(min_lat, max_lat))[0];
                [-half_width, x[1], half_width, y[1]]
            } else {
                self.cam2d.proj.bounds()
            };
            let mut whole = self.cam2d;
            whole.fit_bounds(rect.width() as f64, rect.height() as f64, bounds);
            if std::mem::take(&mut self.fit_smoothly) {
                let now = ui.input(|i| i.time);
                self.motion.fly_flat(&self.cam2d, whole.center, whole.zoom, f64::from(rect.width()), now);
                self.fit_flight = true;
            } else {
                self.cam2d = whole;
                self.fit_flight = false;
            }
            self.nav_touched = false;
            if self.doc.paper.is_some() || self.layout == crate::app::Layout::Flat || self.layout == crate::app::Layout::Split {
                self.fit_pending = false;
            }
        }
        if self.fit_pending && self.layout == crate::app::Layout::Globe {
            self.fit_pending = false;
            self.fit_smoothly = false;
        }
        let mut vg = ViewGeom::new(kind, rect, self.cam2d, self.globe);
        // (turned by hand or coasting; zooming alone is `globe_zooming`)
        let mut globe_moving = false;
        let mut globe_zooming = false;

        // navigation: turns of the wheel and the zoom buttons are paid off
        // smoothly, and a flight goes on (`zoom_motion`)
        if resp.hovered() {
            let at = vg.d(resp.hover_pos().unwrap_or(rect.center()));
            globe_zooming |= self.zoom_input(ui, kind, at, rect.size());
        }
        {
            let (now, dt) = ui.input(|i| (i.time, f64::from(i.stable_dt)));
            let moving = match kind {
                ViewKind::Flat => {
                    let moving = self.motion.advance_flat(&mut self.cam2d, f64::from(rect.width()), now, dt);
                    // (a flight to the whole map leaves it fitting the window)
                    self.fit_flight &= moving;
                    self.nav_touched |= moving && !self.fit_flight;
                    moving
                }
                ViewKind::Globe => self.motion.advance_globe(&mut self.globe, [f64::from(rect.width()), f64::from(rect.height())], now, dt),
            };
            if moving {
                globe_zooming |= kind == ViewKind::Globe;
                ui.ctx().request_repaint();
            }
        }
        // a drag on the selected river, route or area moves it instead of the map
        let environment_pick = self.environment_ui.picking;
        let climate_pick = !environment_pick && self.climate_ui.open && self.climate_ui.picking;
        let moving = !environment_pick && !climate_pick && !self.land_move.active && (self.curve_drag(&resp, &vg) || self.move_drag(&resp, &vg));
        let nav = resp.dragged_by(egui::PointerButton::Secondary)
            || resp.dragged_by(egui::PointerButton::Middle)
            || (resp.dragged_by(egui::PointerButton::Primary) && (self.space_pan || (matches!(self.tool, crate::view::Tool::Select) && !moving && !self.land_move.active)));
        if resp.hovered() && ui.input(|i| i.key_down(egui::Key::Space)) && !ui.ctx().egui_wants_keyboard_input() {
            ui.ctx().set_cursor_icon(if self.space_pan { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }
        // A move can arrive in the same batch as the release event. egui
        // clears dragged_by on that frame, but the globe still needs the
        // last motion before inertia can take over.
        let globe_release = kind == ViewKind::Globe && self.globe_inertia.dragging && resp.drag_stopped();
        if kind == ViewKind::Globe {
            self.globe_inertia.dragging = nav;
        }
        if nav || globe_release {
            // (grabbing the map ends a flight, not the zoom a wheel owes)
            self.motion.cancel_flight(kind);
            let d = if globe_release { ui.input(|i| i.pointer.delta()) } else { resp.drag_delta() };
            match kind {
                ViewKind::Flat => {
                    self.cam2d.pan_px([d.x as f64, d.y as f64]);
                    self.nav_touched = true;
                }
                ViewKind::Globe => {
                    globe_moving = true;
                    self.globe.rotate_px([d.x as f64, d.y as f64], rect.width() as f64, rect.height() as f64);
                    let speed_limit = (self.globe.px_per_rad(rect.width() as f64, rect.height() as f64) * 2.0) as f32;
                    ui.input(|i| self.globe_inertia.record(d, i.pointer.velocity(), i.time, speed_limit.clamp(30.0, 1300.0)));
                    if globe_release {
                        // A deliberate stop before release should not coast.
                        if ui.input(|i| i.pointer.any_down() || i.time - self.globe_inertia.last_drag > 0.10) {
                            self.globe_inertia.stop();
                        }
                        ui.ctx().request_repaint();
                    }
                },
            }
        } else if kind == ViewKind::Globe {
            let step = ui.input(|i| self.globe_inertia.coast(resp.drag_stopped(), i.pointer.any_down() || i.pointer.any_pressed(), i.time, i.stable_dt));
            if step != Vec2::ZERO {
                globe_moving = true;
                self.globe.rotate_px([step.x as f64, step.y as f64], rect.width() as f64, rect.height() as f64);
                ui.ctx().request_repaint();
            }
        }
        // (the panning, the coasting and the trackpad's own zooming of this frame)
        match kind {
            ViewKind::Flat => self.motion.seen_flat(&self.cam2d),
            ViewKind::Globe => self.motion.seen_globe(&self.globe),
        }
        vg = ViewGeom::new(kind, rect, self.cam2d, self.globe);
        vg.paper = self.doc.paper;

        let hover_ll = resp.hover_pos().and_then(|p| vg.to_lonlat(p));
        if resp.hovered() {
            self.cursor = hover_ll;
        }
        // a press that began with Space held pans; the tool does not see it
        if environment_pick && !self.space_pan {
            if resp.clicked_by(egui::PointerButton::Primary) {
                if let Some(point) = hover_ll { self.environment_pick(point); }
            }
        } else if climate_pick && !self.space_pan {
            if resp.clicked_by(egui::PointerButton::Primary) {
                if let Some(point) = hover_ll { self.climate_pick(point); }
            }
        } else if (globe_moving || globe_zooming) && self.pending.is_none() {
            // Picking successively exposed faces would rebuild their hover
            // outlines while the user is only moving the camera.
            self.hover_face = None;
        } else if !self.space_pan {
            if self.land_move.active {
                self.land_move_input(&resp, &vg, hover_ll);
            } else {
                self.tool_input(&resp, &vg, hover_ll);
            }
        }
        // the select tool's context menu (other tools use the right button)
        if self.tool == Tool::Select && !self.land_move.active {
            resp.context_menu(|ui| self.canvas_menu(ui));
        }

        // GPU paint
        let ppp = ui.ctx().pixels_per_point();
        let (w, h) = (rect.width() * ppp, rect.height() * ppp);
        let dense_globe = kind == ViewKind::Globe && (self.scene.vertex_count() >= 420_000 || self.scene.line_count() >= 100_000);
        // turning a big globe moves every name each frame; only then does it
        // show plain ones (a zoom moves them all too, but it is over in a
        // moment, and names coming and going is what it must not do)
        let light_overlays = dense_globe && globe_moving && self.pending.is_none();
        globe_moving |= globe_zooming;
        let globe_detail = if dense_globe && self.pending.is_none() && globe_raster_zoom(self.globe.px_per_rad(w as f64, h as f64)) {
            self.globe_inertia.detail(ui.ctx(), (self.scene.geometry_gen, self.scene.color_gen, self.glow.0), globe_moving)
        } else {
            GlobeDetail::Full
        };
        let styles = self.line_styles(ppp, self.map_detail(&vg));
        let mut c = self.cam2d;
        c.zoom *= ppp as f64;
        // close up, the part of the map around the view, built on the CPU
        let close = self.close_frame(kind, &c, w, h, &styles);
        let uniform = match (&close, kind) {
            (Some(close), _) => close.uniform,
            (None, ViewKind::Flat) => ViewUniform::for_2d(&c, w, h, &styles),
            (None, ViewKind::Globe) => ViewUniform::for_globe(&self.globe, self.scene.lon0(), w, h, &styles),
        };
        let dark = ui.visuals().dark_mode;
        let patch = glass.filter(|panel| panel.intersects(rect)).map(|panel| map_render::gpu::GlassPatch {
            bounds: [
                (panel.left() - rect.left()) / rect.width(),
                (panel.top() - rect.top()) / rect.height(),
                (panel.right() - rect.left()) / rect.width(),
                (panel.bottom() - rect.top()) / rect.height(),
            ],
            pixels_per_point: ppp,
            dark,
            backdrop: crate::studio_ui::glass_backdrop(dark),
        });
        let data = FrameData {
            view_id: kind as u32,
            uniform,
            geometry: self.scene.chunks().clone(),
            colors: (self.scene.color_gen, self.scene.colors.clone()),
            overlay: close.as_ref().map_or_else(|| self.overlay.clone(), |close| close.overlay.clone()),
            hover_overlay: close.as_ref().map_or_else(|| self.hover_overlay.clone(), |close| close.hover.clone()),
            glow: self.glow.clone(),
            graticule: self.graticule && vg.paper.is_none(),
            draw_overlay: !light_overlays,
            underlays: self.underlay_frames(kind, &c, &self.globe, w, h),
            geometry_gen: self.scene.geometry_gen,
            globe_detail,
            local: close.map(|close| close.local),
        };
        let painter = ui.painter_at(rect);
        if !self.paint_studio_canvas(&painter, rect, vg.paper_rect()) {
            painter.rect_filled(rect, 0.0, Color32::from_gray(40));
        }
        let painter = if let Some(board) = vg.paper_rect() {
            painter.rect_stroke(board, 0.0, Stroke::new(1.0, Color32::from_gray(100)), egui::StrokeKind::Outside);
            let clipped = board.intersect(rect);
            if !clipped.is_positive() { return; }
            painter.with_clip_rect(clipped)
        } else { painter };
        painter.add(egui_wgpu::Callback::new_paint_callback(rect, MapCallback(data, crate::perf_ui::context(), kind, patch)));
        self.draw_land_move(&painter, &vg);
        self.draw_geographic_guides(&painter, &vg);
        let t_ov = std::time::Instant::now();
        // the names of a dense globe, from along the land to plain ones while
        // it moves and back, each over a seventh of a second
        let plain = ui.ctx().animate_bool_with_time(egui::Id::unique(("globe-plain-names", kind as u32)), light_overlays, 0.14);
        if plain > 0.0 {
            self.draw_globe_navigation(&painter, &vg, plain);
        }
        if plain >= 1.0 {
            // nothing more: the rest is too dear to draw while it turns
        } else {
            let mut faded = painter.clone();
            faded.multiply_opacity(1.0 - plain);
            self.draw_overlays(&faded, &vg, if globe_moving { None } else { hover_ll });
            self.draw_selection(&painter, &vg);
            self.draw_reshape(&painter, &vg);
            self.draw_river_marks(&painter, &vg, hover_ll);
            self.draw_curve_overlay(&painter, &vg, hover_ll);
            self.draw_area_handles(&painter, &vg, hover_ll);
            self.draw_lasso(&painter, &vg);
            self.draw_urban_draft(&painter, &vg, hover_ll);
            self.draw_draft(&painter, &vg, hover_ll);
            self.draw_sketch(&painter, &vg);
            self.draw_urban_measure(&painter, &vg, hover_ll);
            self.draw_measure(&painter, &vg, hover_ll);
            self.draw_underlay_marks(&painter, &vg);
        }
        self.sketch_card(ui.ctx(), &vg);
        self.relief_legend(ui.ctx(), &vg);
        if self.prof.is_some() {
            eprintln!("OVERLAYS {} {:.2}", if vg.kind == ViewKind::Flat { "flat" } else { "globe" }, t_ov.elapsed().as_secs_f32() * 1000.0);
            if globe_moving {
                eprintln!("GLOBE MOVING {globe_detail:?}");
            }
        }
        if kind == ViewKind::Globe && self.layout == crate::app::Layout::Split {
            let (point, align) = if self.studio.foreground {
                (rect.right_top() + Vec2::new(-11.0, 7.0), egui::Align2::RIGHT_TOP)
            } else {
                (rect.left_top() + Vec2::new(8.0, 6.0), egui::Align2::LEFT_TOP)
            };
            let ink = self.studio_canvas_ink().unwrap_or(Color32::from_gray(230));
            painter.text(point, align, crate::i18n::tr("三维球体"), egui::FontId::proportional(13.0), ink);
        }
        self.draw_book_points(&painter,&vg);
        if patch.is_some() {
            // Use the map viewport even when the map itself is clipped to a paper board.
            ui.painter_at(rect).add(egui_wgpu::Callback::new_paint_callback(rect, GlassCallback(kind as u32)));
        }
    }

    /// The names a dense globe shows while it moves (`strength`: how far it
    /// has taken over from the names laid along the land).
    fn draw_globe_navigation(&self, painter: &egui::Painter, vg: &ViewGeom, strength: f32) {
        // Keep the map readable without recomputing curved labels or
        // projecting every detailed feature while the camera moves.
        if self.doc.style.show_labels {
            let [r, g, b, a] = self.doc.style.label;
            let ink = Color32::from_rgba_unmultiplied(r, g, b, a).gamma_multiply(strength);
            let shade = map_core::doc::halo_for(self.doc.style.label)[0];
            let halo = Color32::from_rgba_unmultiplied(shade, shade, shade, 150).gamma_multiply(strength);
            let style = self.doc.style.label_type(map_core::label_type::Tier::Country);
            let font = egui::FontId::new(13.0, self.font_family(style.font, style.bold));
            let mut taken: Vec<Rect> = Vec::new();
            for (id, path) in &self.labels {
                let Some(entity) = self.doc.entities.get(id) else { continue };
                let Some(center) = vg.to_screen(path.middle()).filter(|p| vg.rect.contains(*p)) else { continue };
                let galley = painter.layout_no_wrap(entity.name.clone(), font.clone(), ink);
                let area = Rect::from_center_size(center, galley.size()).expand(3.0);
                if taken.iter().any(|r| r.intersects(area)) {
                    continue;
                }
                let pos = center - galley.size() * 0.5;
                for offset in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
                    painter.add(egui::epaint::TextShape::new(pos + offset, galley.clone(), ink).with_override_text_color(halo));
                }
                painter.galley(pos, galley, ink);
                taken.push(area);
                if taken.len() >= 40 {
                    break;
                }
            }
        }
        if strength >= 0.99 {
            self.draw_furniture(painter, vg);
        }
    }

    /// Where the view is, once the names that say it have gone by: the
    /// units its middle lies in, from the country down.
    fn draw_place_line(&self, painter: &egui::Painter, vg: &ViewGeom, detail: crate::map_detail::Detail) {
        use crate::label_fade::Name;
        if !detail.graded() || !self.doc.style.show_labels || self.doc.active_is_shares() {
            return;
        }
        let view = vg.kind.index();
        let owner = vg.to_lonlat(vg.rect.center()).and_then(|at| self.doc.owner.get(&self.doc.topo.face_at(at)).copied());
        let mut fades = self.label_fades.borrow_mut();
        let mut names: Vec<String> = Vec::new();
        if let Some(owner) = owner {
            let mut lineage: Vec<_> = self.doc.ancestors(owner).collect();
            lineage.reverse();
            // down to the rank that is on the map itself
            let deepest = (1..lineage.len()).rev().find(|r| detail.visible(*r)).unwrap_or(0);
            names = lineage.iter().take(deepest.max(1)).filter_map(|id| self.doc.entities.get(id).map(|e| e.name.clone())).collect();
            if lineage.first().is_none_or(|c| fades.shown(view, Name::Country(*c))) {
                names.clear();
            }
        }
        let opacity = fades.offer(view, Name::Place, if names.is_empty() { 0.0 } else { detail.opacity(1) }, false);
        if fades.moving() {
            painter.ctx().request_repaint();
        }
        if opacity < 0.01 || names.is_empty() {
            return;
        }
        let dark = painter.ctx().global_style().visuals.dark_mode;
        let (paper, ink) = if dark { (Color32::from_black_alpha(150), Color32::from_gray(235)) } else { (Color32::from_white_alpha(205), Color32::from_gray(40)) };
        let text = painter.layout_no_wrap(names.join("  ›  "), egui::FontId::proportional(13.0), ink);
        let at = vg.rect.right_bottom() - text.size() - Vec2::new(20.0, 16.0);
        painter.rect_filled(Rect::from_min_size(at, text.size()).expand2(Vec2::new(9.0, 5.0)), 6.0, paper.gamma_multiply(opacity));
        painter.add(egui::epaint::TextShape::new(at, text, ink).with_override_text_color(ink.gamma_multiply(opacity)));
    }

    fn tool_input(&mut self, resp: &egui::Response, vg: &ViewGeom, ll: Option<LonLat>) {
        use egui::PointerButton::{Primary, Secondary};
        let tol = resp.hover_pos().map(|p| vg.deg_per_px(p, 8.0)).unwrap_or(0.5);
        if resp.clicked() && self.book_ui.pick.is_some() {
            if let Some(p)=ll {
                let feature=resp.interact_pointer_pos().and_then(|at|self.feature_at(at,vg));
                if self.book_pick(p,tol,feature){return;}
            }
        }
        // hover face (for highlighting)
        self.hover_face = match (self.tool, ll) {
            (Tool::Select | Tool::Assign | Tool::MergeFaces, Some(p)) if resp.hovered() => {
                Some(self.doc.topo.face_at(p)).filter(|f| *f != BACKGROUND || self.doc.background_kind() == FaceKind::Land)
                    .filter(|f| self.tool != Tool::Select || self.doc.owner.get(f)
                        .is_none_or(|owner| self.map_detail(vg).owner(&self.doc, *owner) == *owner))
            }
            _ => None,
        };
        if self.tool == Tool::Align {
            return self.align_input(resp, vg, ll);
        }
        if self.tool == Tool::Sketch {
            return self.sketch_input(resp, vg, ll);
        }
        if self.tool == Tool::Label {
            return self.label_input(resp, vg);
        }
        if self.tool == Tool::Symbol {
            return self.symbol_input(resp, vg);
        }
        if self.tool == Tool::Measure {
            return self.measure_input(resp, vg, ll);
        }
        // anchors and handles of a curve: double-click, right-click
        if matches!(self.tool, Tool::Select | Tool::Pen | Tool::EditVertex) && (self.tool != Tool::Pen || self.pen.is_empty()) && (resp.clicked() || resp.secondary_clicked()) && self.curve_click(resp, vg) {
            return;
        }
        if self.tool == Tool::Pen {
            return self.pen_input(resp, vg);
        }
        if self.tool == Tool::Eyedropper {
            return self.eyedropper_input(resp, vg);
        }
        let Some(p) = ll else { return };
        if self.tool == Tool::EditVertex && (self.river_edit_input(resp, vg, p, tol) || self.area_edit_input(resp, vg, p, tol)) {
            return;
        }
        match self.tool {
            Tool::Select => {
                // a right click selects what is under it too, for its menu
                let picked = resp.clicked() || resp.secondary_clicked();
                // drawn features first (one or several, see `select_ui`)
                let board=map_core::world_book::WorldBook::current(&self.doc);
                if resp.clicked() && self.doc.book.is_some() {
                    if let Some(place)=self.book_place_at(p,tol) {
                        if !self.book_related(place,resp.double_clicked()){self.book_context(place);}
                        return;
                    }
                    if let Some((edge,_,_))=self.doc.topo.nearest_on_edge(p,tol) {
                        if self.book_related(map_core::world_book::Node::Edge(board,edge.0),resp.double_clicked()){return;}
                    }
                }
                if picked && self.select_feature_click(resp, vg) {
                    if resp.clicked() && self.doc.book.is_some() {
                        if let Some(f)=resp.interact_pointer_pos().and_then(|at|self.feature_at(at,vg)) {
                            self.book_related(map_core::world_book::feature(board,f),resp.double_clicked());
                        }
                    }
                    return;
                }
                if picked {
                    self.clear_selection();
                }
                if picked && !self.city_select_click(p, tol, self.map_detail(vg)) {
                    let f = self.doc.topo.face_at(p);
                    self.selected_face = (f != BACKGROUND || self.doc.background_kind() == FaceKind::Land).then_some(f);
                    self.selected = self.doc.owner.get(&f).map(|owner| self.map_detail(vg).owner(&self.doc, *owner));
                    if let Some(e) = self.selected {
                        self.tab = crate::panels::Tab::Countries;
                        let name = self.doc.entities[&e].name.clone();
                        self.set_status(crate::trf!("已选择 {name}"), false);
                    }
                }
                if resp.clicked() && self.doc.book.is_some(){
                    if let Some(e)=self.selected{
                        if self.book_related(map_core::world_book::Node::Entity(board,e.0),resp.double_clicked()){return;}
                    }
                    if let Some(f)=self.selected_face{self.book_related(map_core::world_book::Node::Face(board,f.0),resp.double_clicked());}
                }
            }
            Tool::Hatch => {
                // a click on an outline selects it while nothing is being drawn
                if self.draft.is_empty() && resp.clicked() && !resp.double_clicked() && !resp.triple_clicked() && self.area_select_click(p, tol) {
                    return;
                }
                self.draft_input(resp, vg, p)
            }
            Tool::DrawLand | Tool::DrawLake | Tool::River | Tool::Split | Tool::Redraw | Tool::Lasso => self.draft_input(resp, vg, p),
            Tool::Urban => self.urban_input(resp, vg, p),
            Tool::EditVertex if self.doc.year.is_some() && self.vertex_dated => self.dated_vertex_input(resp, vg, p, tol),
            Tool::EditVertex => {
                if resp.drag_started_by(Primary) {
                    // pick at the press position: by the time a drag is recognised
                    // the pointer may already be several pixels away
                    let origin = resp.ctx.input(|i| i.pointer.press_origin());
                    let p = origin.and_then(|o| vg.to_lonlat(o)).unwrap_or(p);
                    if let Some((v, _)) = self.doc.topo.nearest_vertex(p, tol) {
                        self.begin_pending("移动顶点");
                        self.gestures.vertex = Some(v);
                    } else if let Some((e, seg, q)) = self.doc.topo.nearest_on_edge(p, tol) {
                        self.begin_pending("插入并移动顶点");
                        match self.doc.topo.insert_vertex(e, seg, q) {
                            Ok(v) => {
                                self.gestures.vertex = Some(v);
                                if let Some(pe) = &mut self.pending {
                                    pe.changed = true;
                                }
                            }
                            Err(err) => self.set_status(err, true),
                        }
                    }
                }
                if resp.dragged_by(Primary) {
                    if let Some(v) = self.gestures.vertex {
                        let mut trial = self.doc.clone();
                        match trial.topo.move_vertex(v, p) {
                            Ok(()) => {
                                self.doc = trial;
                                if let Some(pe) = &mut self.pending {
                                    pe.changed = true;
                                }
                                self.status_err = false;
                            }
                            Err(e) => self.set_status(crate::trf!("此位置无效：{e}"), true),
                        }
                    }
                }
                if resp.drag_stopped() && self.gestures.vertex.take().is_some() {
                    self.end_pending();
                }
                if resp.clicked_by(Secondary) {
                    if let Some((v, _)) = self.doc.topo.nearest_vertex(p, tol) {
                        self.edit("删除顶点", |d| d.topo.delete_vertex(v));
                    }
                }
            }
            Tool::Assign => {
                let f = self.doc.topo.face_at(p);
                let land = self.doc.topo.faces[&f].kind == FaceKind::Land;
                // the fill bucket (option, or Shift held): the whole connected patch
                if self.assign_fill || self.press_mods.shift {
                    if resp.clicked_by(Secondary) && land {
                        if let Some(n) = self.edit("取消一片的归属", |d| d.fill(f, None)) {
                            self.set_status(crate::trf!("{n} 个地块成为无主地"), false);
                        }
                    }
                    if resp.clicked() && land {
                        let layer = self.doc.active_layer;
                        let Some(b) = self.brush.filter(|b| self.doc.entities.get(b).is_some_and(|e| e.layer == layer)) else {
                            self.set_status(crate::i18n::tr("请先在“国家”面板选择或新建一个国家作为画笔"), true);
                            return;
                        };
                        let name = self.entity_name(Some(b));
                        if let Some(n) = self.edit("填充领土", |d| d.fill(f, Some(b))) {
                            self.set_status(if n == 0 { crate::trf!("这片土地已属于{name}") } else { crate::trf!("填充：{n} 个相连的地块归属{name}") }, false);
                        }
                    }
                    return;
                }
                if resp.clicked_by(Secondary) && land {
                    self.edit("取消归属", |d| d.assign(f, None));
                }
                let painting = resp.clicked() || resp.dragged_by(Primary);
                if painting && land {
                    let layer = self.doc.active_layer;
                    let Some(b) = self.brush.filter(|b| self.doc.entities.get(b).is_some_and(|e| e.layer == layer)) else {
                        self.set_status(crate::i18n::tr("请先在“国家”面板选择或新建一个国家作为画笔"), true);
                        return;
                    };
                    // on a share layer the brush sets its unit's share
                    let bp = (self.share_pct * 100.0).round() as u16;
                    let needed = if self.doc.active_is_shares() { self.doc.shares(f).get(&b).copied().unwrap_or(0) != bp } else { self.doc.owner.get(&f) != Some(&b) };
                    if needed {
                        if self.pending.is_none() {
                            self.begin_pending("领土分配");
                        }
                        let r = if self.doc.active_is_shares() { self.doc.set_share(f, Some(b), bp) } else { self.doc.assign(f, Some(b)) };
                        match r {
                            Ok(()) => {
                                if let Some(pe) = &mut self.pending {
                                    pe.changed = true;
                                }
                            }
                            Err(e) => self.set_status(e, true),
                        }
                    }
                }
                if resp.clicked() || resp.drag_stopped() {
                    self.end_pending();
                }
            }
            Tool::Align | Tool::Label | Tool::Symbol | Tool::Measure | Tool::Pen | Tool::Eyedropper | Tool::Sketch => {}
            Tool::MergeFaces => {
                if resp.clicked() {
                    let f = self.doc.topo.face_at(p);
                    if f == BACKGROUND {
                        return;
                    }
                    match self.merge_first {
                        None => self.merge_first = Some(f),
                        Some(a) => {
                            self.merge_first = None;
                            self.edit("合并面", |d| d.merge_faces(a, f));
                        }
                    }
                }
            }
            Tool::City => {
                if self.city_input(resp, vg, p, tol) {
                    return;
                }
                if resp.clicked() {
                    let n = self.doc.entities.values().filter(|e| e.kind == EntityKind::City).count() + 1;
                    if let Some(id) = self.edit("添加城市", |d| Ok(d.add_city(p, &format!("城市{n}")))) {
                        self.selected = Some(id);
                        self.tab = crate::panels::Tab::Countries;
                    }
                }
            }
        }
    }

    fn draw_overlays(&self, painter: &egui::Painter, vg: &ViewGeom, hover: Option<LonLat>) {
        // country labels: placed ones, then automatic ones avoiding each other
        self.label_fades.borrow_mut().begin(vg.kind.index(), painter.ctx().input(|i| i.stable_dt));
        let mut taken = crate::label_boxes::LabelBoxes::default();
        let mut names = Vec::new();
        let detail = self.map_detail(vg);
        let marks = self.city_marks(vg, detail);
        let t_a = std::time::Instant::now();
        // drawn features, layer by layer: those in no layer first, then
        // each layer from the bottom of the stack up, with its opacity
        self.draw_urban(painter, vg);
        let mut layers = self.draw_layers.borrow_mut();
        for layer in layers.for_document(&self.doc) {
            let mut p = painter.clone();
            p.set_opacity(layer.pass.opacity);
            self.draw_areas(&p, vg, &mut names, layer);
            self.draw_routes(&p, vg, layer);
            self.draw_annotations(&p, vg, &mut taken, layer);
            self.draw_symbols(&p, vg, &marks, &mut taken, &mut names, layer);
        }
        self.draw_visualization_icons(painter, vg, &mut taken);
        let t_features = t_a.elapsed().as_secs_f32() * 1000.0;
        // a local view's region, the frame of an export
        self.draw_focus(painter, vg);
        self.draw_export_frame(painter, vg);
        self.draw_partition(painter, vg);
        self.draw_roads(painter, vg);
        self.draw_diplomatic_lines(painter, vg);
        let t_b = std::time::Instant::now();
        self.draw_country_labels(painter, vg, &marks, &mut taken);
        self.draw_city_names(painter, vg, &marks, 0..=0, detail, &mut taken);
        self.draw_feature_names(painter, vg, &marks, names, &mut taken);
        let t_countries = t_b.elapsed().as_secs_f32() * 1000.0;
        let t_b = std::time::Instant::now();
        self.draw_line_names(painter, vg, &marks, &mut taken);
        let t_lines = t_b.elapsed().as_secs_f32() * 1000.0;
        self.draw_region_labels(painter, vg, &marks, &mut taken);
        if self.prof.is_some() {
            eprintln!("PARTS features {:.2} line_names {:.2} countries {:.2}", t_features, t_lines, t_countries);
        }
        self.draw_city_marks(painter, &marks);
        self.draw_city_names(painter, vg, &marks, 1..=usize::MAX, detail, &mut taken);
        self.draw_place_line(painter, vg, detail);
        // the scale bar and north arrow
        self.draw_furniture(painter, vg);
        let accent = Color32::from_rgb(230, 80, 20);
        let Some(h) = hover else { return };
        let Some(hs) = vg.to_screen(h) else { return };
        let tol = vg.deg_per_px(hs, 8.0);
        match self.tool {
            Tool::EditVertex => {
                // handles near the cursor
                let radius = vg.deg_per_px(hs, 160.0);
                let mut n = 0;
                for (_, e) in self.doc.topo.edges.iter() {
                    let full = self.doc.topo.edge_full(e);
                    for (i, q) in full.iter().enumerate() {
                        if geom::geo_dist_deg(*q, h) > radius {
                            continue;
                        }
                        if let Some(s) = vg.to_screen(*q) {
                            let node = i == 0 || i + 1 == full.len();
                            let c = if node { Color32::from_rgb(200, 30, 30) } else { Color32::from_rgb(30, 30, 30) };
                            painter.rect_filled(Rect::from_center_size(s, Vec2::splat(if node { 6.0 } else { 4.5 })), 0.0, c);
                            n += 1;
                        }
                    }
                    if n > 4000 {
                        break;
                    }
                }
                if let Some((_, Some((at, plan)))) = &self.gestures.dated_vertex {
                    if let Some(s) = vg.to_screen(*at) {
                        self.paint_plan(painter, vg, plan, s, "松开即应用");
                    }
                }
                let target = match self.gestures.vertex {
                    Some(v) => self.doc.topo.vertex_exists(v).then(|| self.doc.topo.position_of(v)),
                    None => self.doc.topo.nearest_vertex(h, tol).map(|x| x.1),
                };
                if let Some(s) = target.and_then(|t| vg.to_screen(t)) {
                    painter.circle_stroke(s, 7.0, Stroke::new(2.0, accent));
                } else if let Some((_, _, q)) = self.doc.topo.nearest_on_edge(h, tol) {
                    if let Some(s) = vg.to_screen(q) {
                        painter.circle_stroke(s, 5.0, Stroke::new(1.5, Color32::from_rgb(20, 120, 220)));
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod inertia_tests {
    use super::*;

    #[test]
    fn drag_release_decelerates_and_new_input_stops_motion() {
        let mut motion = GlobeInertia::default();
        motion.record(Vec2::new(5.0, 0.0), Vec2::new(550.0, 0.0), 1.0, 1000.0);
        let first = motion.coast(true, false, 1.02, 0.016);
        let next = motion.coast(false, false, 1.04, 0.016);
        assert!(first.x > next.x && next.x > 0.0);
        assert_eq!(motion.coast(false, true, 1.05, 0.016), Vec2::ZERO);
        assert_eq!(motion.coast(false, false, 1.07, 0.016), Vec2::ZERO);
        motion.record(Vec2::new(5.0, 0.0), Vec2::new(550.0, 0.0), 2.0, 1000.0);
        assert_eq!(motion.coast(true, false, 2.3, 0.016), Vec2::ZERO);
    }
}
