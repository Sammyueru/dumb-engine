//! Export presets, and which feature presets they share.

use crate::{tr::*, core::*, inspector::section, theme::*, ui::small_caps};
use dumb_engine::Level;
use dumb_export::{Presets, TARGETS, set_in_section};
use egui::{Color32, Frame, RichText, Sense, Ui, vec2};

#[derive(Default)]
pub struct ExportUi {
    pub preset: String,
    new_name: String,
}

impl ExportUi {
    /// Returns a file to open.
    pub fn ui(&mut self, ui: &mut Ui, ed: &mut Editor) -> Option<&'static str> {
        let p = palette(ui.ctx());
        let presets = match &ed.presets {
            Ok(v) => v.clone(),
            Err(e) => {
                let e = e.clone();
                return section(ui, &p, |ui| {
                    ui.colored_label(p.red, e);
                    ui.button(t("Open export.toml")).clicked().then_some("export.toml")
                });
            }
        };
        if !presets.presets.contains_key(&self.preset) {
            self.preset = presets.presets.keys().next().cloned().unwrap_or_default();
        }
        let mut open = None;
        let mut edit: Option<(String, &str, Option<String>)> = None;
        egui::Panel::left("presets").frame(Frame::new().inner_margin(8)).resizable(false).exact_size(190.0).show(ui, |ui| {
            small_caps(ui, t("EXPORT PRESETS"));
            ui.add_space(4.0);
            for (name, t) in &presets.presets {
                let target = t.get("target").and_then(|t| t.as_str()).or_else(|| None);
                let title = TARGETS.iter().find(|t| Some(t.name) == target).map_or("", |t| t.title);
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                if *name == self.preset {
                    ui.painter().rect_filled(r, 10.0, p.select);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, 10.0, p.card);
                }
                ui.painter().text(r.min + vec2(11.0, 13.0), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(13.0), p.text);
                ui.painter_at(r.shrink(4.0)).text(r.min + vec2(11.0, 29.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(10.5), p.dim);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, *name == self.preset, name));
                if resp.clicked() {
                    self.preset = name.clone();
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.new_name).hint_text(t("New preset")).desired_width(110.0));
                let n = self.new_name.trim().to_string();
                let good = !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') && !presets.presets.contains_key(&n);
                if ui.add_enabled(good, egui::Button::new(t("Add"))).clicked() {
                    edit = Some((format!("preset.{n}"), "target", Some("\"linux-x64\"".into())));
                    self.preset = n;
                    self.new_name.clear();
                }
            });
        });
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.add_space(8.0);
            let Ok(r) = presets.resolve(&self.preset) else { return };
            let sec = format!("preset.{}", self.preset);
            section(ui, &p, |ui| {
                ui.horizontal(|ui| {
                    ui.heading(&self.preset);
                    let title = TARGETS.iter().find(|t| t.name == r.target).map_or("", |t| t.title);
                    egui::ComboBox::from_id_salt("target").width(190.0).selected_text(title).show_ui(ui, |ui| {
                        for t in TARGETS {
                            if ui.selectable_label(t.name == r.target, t.title).clicked() {
                                edit = Some((sec.clone(), "target", Some(format!("{:?}", t.name))));
                            }
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let b = egui::Button::new(RichText::new(t("Export")).color(Color32::WHITE)).fill(p.accent).min_size(vec2(84.0, 28.0));
                        if ui.add_enabled(ed.exporting.is_none(), b).clicked() {
                            ed.export(&self.preset);
                        }
                    });
                });
            });
            section(ui, &p, |ui| {
                small_caps(ui, t("FEATURE PRESETS"));
                ui.label(RichText::new(t("Bundles of settings shared between export presets. Later ones win over earlier ones.")).small().color(p.dim));
                ui.add_space(3.0);
                let list = |t: &toml::Table| -> Vec<String> { t.get("features").and_then(|f| f.as_array()).into_iter().flatten().filter_map(|f| Some(f.as_str()?.to_string())).collect() };
                let mut mine = list(&presets.presets[&self.preset]);
                ui.horizontal_wrapped(|ui| {
                    for f in presets.features.keys() {
                        let on = mine.contains(f);
                        let n = users(&presets, f);
                        let text = RichText::new(f).color(if on { Color32::WHITE } else { p.text });
                        let b = egui::Button::new(text).fill(if on { p.accent } else { p.field }).min_size(vec2(0.0, 26.0));
                        if ui.add(b).on_hover_text(if n.is_empty() { t("Not used yet").to_string() } else { tf("Used by {who}", &[("who", &n.join(", "))]) }).clicked() {
                            if on { mine.retain(|m| m != f) } else { mine.push(f.clone()) }
                            edit = Some((sec.clone(), "features", Some(format!("{mine:?}"))));
                        }
                    }
                });
            });
            section(ui, &p, |ui| {
                small_caps(ui, t("RESULTING SETTINGS"));
                ui.add_space(3.0);
                if r.origin.is_empty() {
                    ui.label(RichText::new(t("All defaults.")).color(p.dim));
                }
                egui::Grid::new("settings").num_columns(3).spacing(vec2(22.0, 5.0)).show(ui, |ui| {
                    for (k, (v, from)) in &r.origin {
                        ui.label(k);
                        ui.label(RichText::new(v.to_string()).monospace().color(p.code.number));
                        let own = *from == self.preset;
                        ui.label(RichText::new(if own { t("this preset").to_string() } else { tf("from {where}", &[("where", from)]) }).small().color(if own { p.accent } else { p.dim }));
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
                if ui.button(t("Edit export.toml")).clicked() {
                    open = Some("export.toml");
                }
            });
            if !ed.export_log.is_empty() {
                section(ui, &p, |ui| {
                    small_caps(ui, t("PROGRESS"));
                    for l in &ed.export_log {
                        ui.label(RichText::new(l).monospace().size(11.5));
                    }
                });
            }
        });
        if let Some((section, key, value)) = edit {
            let f = ed.project.root.join("export.toml");
            let text = std::fs::read_to_string(&f).unwrap_or_default();
            let text = set_in_section(&text, &section, key, value.as_deref());
            match write_file(&f, &text) {
                Ok(()) => ed.presets = Presets::load(&ed.project.root),
                Err(e) => ed.log(Level::Error, &e),
            }
        }
        open
    }
}

fn users(p: &Presets, f: &str) -> Vec<String> {
    let uses = |t: &toml::Table| t.get("features").and_then(|l| l.as_array()).is_some_and(|l| l.iter().any(|x| x.as_str() == Some(f)));
    p.presets.iter().chain(&p.features).filter(|(_, t)| uses(t)).map(|(n, _)| n.clone()).collect()
}
