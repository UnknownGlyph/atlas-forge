//! The plausibility check's window: what in the world is hard to believe,
//! worst first, each finding a click away from its country or city. The
//! fields read as population and output can be chosen, rules switched off,
//! and single findings set aside (for this session: they are not saved).
use crate::app::{App, WorkContext};
use eframe::egui;
use map_core::plausibility::{self, Options, Report, Severity, RULES};
use std::collections::HashSet;

#[derive(Default)]
pub struct PlausibilityUi {
    pub open: bool,
    /// The report and what it was made for: the map, board, year and layer,
    /// the climate shown and the options (any change makes it again, so a
    /// click always goes to what the current report lists).
    report: Option<(Report, WorkContext, Option<usize>, Options)>,
    options: Options,
    /// Findings set aside: rule and subject.
    ignored: HashSet<(&'static str, Option<map_core::EntityId>)>,
    show_ignored: bool,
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
        let options = self.plausibility.options.clone();
        if self.plausibility.report.as_ref().is_none_or(|(_, c, k, o)| (*c, *k) != now || *o != options) {
            self.plausibility.report = Some((plausibility::check_with(&self.doc, &options), now.0, now.1, options));
        }
        let numbers: Vec<(String, String)> = self.doc.fields.values().filter(|f| f.kind == map_core::doc::FieldKind::Number).map(|f| (f.key.clone(), f.name.clone())).collect();
        let mut open = true;
        let mut go: Option<map_core::EntityId> = None;
        let state = &mut self.plausibility;
        egui::Window::new(crate::i18n::tr("合理性检查")).open(&mut open).default_width(440.0).default_height(380.0).show(ctx, |ui| {
            let Some((r, _, _, _)) = &state.report else { return };
            ui.label(r.summary());
            ui.weak(crate::i18n::tr("按地理、人口与经济的经验规律检查人口、经济总量（字段 population 或 pop、gdp）、城市位置与气候；规则和依据写在每一条里。世界可以有意与地球不同，这些只是值得交代的地方。"));
            if !r.climate {
                ui.weak(crate::i18n::tr("还没有气候结果：运行一次行星气候后，也会检查城市与气候是否相称。"));
            }
            ui.weak(crate::trf!("人口：{} 个已填（其中 {} 个为 0），{} 个留空（留空为未知，0 为无人）", r.populated, r.zeros, r.unfilled));
            // which fields are read, which rules are checked
            let (population, gdp) = (r.population_field.clone(), r.gdp_field.clone());
            let mut options = state.options.clone();
            ui.horizontal_wrapped(|ui| {
                let field = |ui: &mut egui::Ui, id: &str, label: &'static str, now: &Option<String>, chosen: &mut Option<String>| {
                    ui.label(crate::i18n::tr(label));
                    let shown = now.as_deref().map_or_else(
                        || crate::i18n::tr("（无）").to_string(),
                        |k| numbers.iter().find(|(key, _)| key == k).map_or(k.to_string(), |(_, n)| n.clone()),
                    );
                    egui::ComboBox::from_id_salt(id).selected_text(shown).show_ui(ui, |ui| {
                        ui.selectable_value(chosen, None, crate::i18n::tr("自动"));
                        for (key, name) in &numbers {
                            ui.selectable_value(chosen, Some(key.clone()), format!("{name}（{key}）"));
                        }
                    });
                };
                field(ui, "plausibility-population", "人口字段", &population, &mut options.population);
                field(ui, "plausibility-gdp", "经济字段", &gdp, &mut options.gdp);
                ui.menu_button(crate::trf!("规则（停用 {}）…", options.skip.len()), |ui| {
                    for (key, _, what) in RULES {
                        let mut on = !options.skip.iter().any(|k| k == key);
                        if ui.checkbox(&mut on, crate::i18n::tr(what)).on_hover_text(key).changed() {
                            if on {
                                options.skip.retain(|k| k != key);
                            } else {
                                options.skip.push(key.to_string());
                            }
                        }
                    }
                });
            });
            state.options = options;
            let ignored = r.findings.iter().filter(|f| state.ignored.contains(&(f.rule, f.subject))).count();
            if ignored > 0 {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.show_ignored, crate::trf!("显示已忽略的 {} 条", ignored));
                    if ui.small_button(crate::i18n::tr("全部恢复")).clicked() {
                        state.ignored.clear();
                    }
                });
            }
            ui.separator();
            let mut toggle: Option<(&'static str, Option<map_core::EntityId>)> = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for f in &r.findings {
                    let set_aside = state.ignored.contains(&(f.rule, f.subject));
                    if set_aside && !state.show_ignored {
                        continue;
                    }
                    let colour = match f.severity {
                        _ if set_aside => ui.visuals().weak_text_color(),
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
                        let (label, tip) = if set_aside { ("恢复", "重新列入这一条") } else { ("忽略", "这一条是有意为之：本次会话中不再列出（不写入工程）") };
                        if ui.small_button(crate::i18n::tr(label)).on_hover_text(crate::i18n::tr(tip)).clicked() {
                            toggle = Some((f.rule, f.subject));
                        }
                    });
                }
            });
            if let Some(k) = toggle {
                if !state.ignored.remove(&k) {
                    state.ignored.insert(k);
                }
            }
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
