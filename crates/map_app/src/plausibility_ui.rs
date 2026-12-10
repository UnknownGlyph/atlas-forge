//! The plausibility check's window: what in the world is hard to believe,
//! worst first, each finding a click away from its country or city.
use crate::app::{App, WorkContext};
use eframe::egui;
use map_core::plausibility::{self, Report, Severity};

#[derive(Default)]
pub struct PlausibilityUi {
    pub open: bool,
    /// The report and what it was made for: the map, board, year and layer,
    /// and the climate shown (any change makes it again, so a click always
    /// goes to what the current report lists).
    report: Option<(Report, WorkContext, Option<usize>)>,
}

impl App {
    pub fn plausibility_open(&mut self) {
        self.plausibility.open = true;
        self.plausibility.report = None;
    }

    pub fn plausibility_window(&mut self, ctx: &egui::Context) {
        if !self.plausibility.open {
            return;
        }
        let now = (self.work_context(), self.doc.climate.as_ref().and_then(|c| c.shown()).map(|s| std::sync::Arc::as_ptr(s) as usize));
        if self.plausibility.report.as_ref().is_none_or(|(_, c, k)| (*c, *k) != now) {
            self.plausibility.report = Some((plausibility::check(&self.doc), now.0, now.1));
        }
        let mut open = true;
        let mut go: Option<map_core::EntityId> = None;
        egui::Window::new(crate::i18n::tr("合理性检查")).open(&mut open).default_width(420.0).default_height(360.0).show(ctx, |ui| {
            let Some((r, _, _)) = &self.plausibility.report else { return };
            ui.label(r.summary());
            ui.weak(crate::i18n::tr("按地理、人口与经济的经验规律检查人口、经济总量（字段 population 或 pop、gdp）、城市位置与气候；规则和依据写在每一条里。世界可以有意与地球不同，这些只是值得交代的地方。"));
            if !r.climate {
                ui.weak(crate::i18n::tr("还没有气候结果：运行一次行星气候后，也会检查城市与气候是否相称。"));
            }
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for f in &r.findings {
                    let colour = match f.severity {
                        Severity::Conflict => egui::Color32::from_rgb(214, 72, 64),
                        Severity::Doubt => egui::Color32::from_rgb(214, 150, 40),
                        Severity::Note => ui.visuals().weak_text_color(),
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(colour, format!("{}·{}", crate::i18n::tr(f.severity.name()), crate::i18n::tr(f.topic.name())));
                        if f.subject.is_some() {
                            if ui.link(&f.text).on_hover_text(crate::i18n::tr("选中并放大到它")).clicked() {
                                go = f.subject;
                            }
                        } else {
                            ui.label(&f.text);
                        }
                    });
                }
            });
        });
        if let Some(e) = go.filter(|e| self.doc.entities.contains_key(e)) {
            self.selected = Some(e);
            self.zoom_to_selection(true);
        }
        if !open {
            self.plausibility.open = false;
            self.plausibility.report = None;
        }
    }
}
