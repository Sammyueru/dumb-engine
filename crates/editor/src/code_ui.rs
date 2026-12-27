//! The text editor: syntax highlighting, line numbers, automatic indentation, build errors in place.

use crate::{tr::*, core::write_file, theme::*, ui::Issue};
use dumb_syntax::{Lang, highlight};
use egui::{Color32, FontId, Frame, Margin, Rect, TextBuffer, Ui, pos2, text::LayoutJob, vec2};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    sync::Arc,
};

pub struct CodeDoc {
    /// Relative to the project.
    pub path: String,
    pub text: String,
    saved: String,
    lang: Lang,
    /// Line to scroll to and put the cursor on.
    pub go_to: Option<usize>,
    conflict: bool,
    cache: Option<(u64, Arc<egui::Galley>)>,
}

const SIZE: f32 = 13.0;

impl CodeDoc {
    pub fn open(root: &Path, path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(root.join(path)).map_err(|e| format!("{path}: {e}"))?;
        let lang = Lang::from_tag(path.rsplit('.').next().unwrap_or(""));
        Ok(CodeDoc { path: path.into(), saved: text.clone(), text, lang, go_to: None, conflict: false, cache: None })
    }
    pub fn dirty(&self) -> bool {
        self.text != self.saved
    }
    pub fn save(&mut self, root: &Path) -> Result<(), String> {
        write_file(&root.join(&self.path), &self.text)?;
        self.saved = self.text.clone();
        self.conflict = false;
        Ok(())
    }
    /// Another program changed the file: follow it, unless that would lose what was typed here.
    pub fn changed_on_disk(&mut self, root: &Path) {
        let Ok(t) = std::fs::read_to_string(root.join(&self.path)) else { return };
        if t == self.saved {
            return;
        }
        if self.dirty() && t != self.text {
            self.conflict = true;
        } else {
            self.text = t.clone();
        }
        self.saved = t;
    }

    pub fn ui(&mut self, ui: &mut Ui, issues: &[Issue]) {
        let p = palette(ui.ctx());
        if self.conflict {
            Frame::new().fill(p.card).corner_radius(10).inner_margin(8).outer_margin(6).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(p.yellow, t("This file was also changed by another program."));
                    if ui.button(t("Use Theirs")).clicked() {
                        self.text = self.saved.clone();
                        self.conflict = false;
                    }
                    if ui.button(t("Keep Mine")).clicked() {
                        self.conflict = false;
                    }
                });
            });
        }
        let lines = self.text.bytes().filter(|b| *b == b'\n').count() + 1;
        let gutter = 16.0 + 8.0 * lines.to_string().len().max(3) as f32;
        let mine: Vec<&Issue> = issues.iter().filter(|i| i.file == self.path).collect();
        let (lang, dark) = (self.lang, ui.visuals().dark_mode);
        let area = egui::ScrollArea::both().auto_shrink(false).id_salt(&self.path);
        area.show(ui, |ui| {
            let left = ui.max_rect().left();
            let cache = &mut self.cache;
            let mut layouter = |ui: &Ui, t: &dyn TextBuffer, _wrap: f32| {
                let mut h = DefaultHasher::new();
                (t.as_str(), dark, ui.ctx().pixels_per_point().to_bits()).hash(&mut h);
                let h = h.finish();
                match cache {
                    Some((k, g)) if *k == h => g.clone(),
                    _ => {
                        let g = ui.fonts_mut(|f| f.layout_job(job(lang, t.as_str(), &p)));
                        *cache = Some((h, g.clone()));
                        g
                    }
                }
            };
            let view = ui.clip_rect();
            let edit = egui::TextEdit::multiline(&mut self.text)
                .id_salt("code")
                .font(FontId::monospace(SIZE))
                .frame(Frame::new().inner_margin(Margin { left: gutter as i8, right: 20, top: 8, bottom: 40 }))
                .lock_focus(true)
                .desired_width(f32::INFINITY)
                .min_size(vec2(0.0, view.height()))
                .layouter(&mut layouter);
            let mut out = edit.show(ui);

            // Line numbers and issues, only for what is visible.
            let g = &out.galley;
            let mut line = 1;
            let cursor = out.cursor_range.map(|c| self.text.chars().take(c.primary.index.0).filter(|c| *c == '\n').count() + 1);
            let mut target = None;
            for row in &g.rows {
                let y = out.galley_pos.y + row.rect().top();
                let r = Rect::from_min_size(pos2(view.left(), y), vec2(view.width(), row.rect().height()));
                if self.go_to == Some(line) {
                    target = Some(r);
                }
                if r.intersects(view) {
                    let here = mine.iter().find(|i| i.line == line);
                    if let Some(i) = here {
                        let c = if i.error { p.red } else { p.yellow };
                        ui.painter().rect_filled(r, 4.0, c.gamma_multiply(0.13));
                        let end = out.galley_pos.x + row.rect().right() + 24.0;
                        ui.painter().text(pos2(end, r.center().y), egui::Align2::LEFT_CENTER, &i.message, FontId::proportional(11.5), c);
                    }
                    let color = if here.is_some_and(|i| i.error) { p.red } else if cursor == Some(line) { p.text } else { p.faint };
                    ui.painter().text(pos2(left + gutter - 12.0, r.center().y), egui::Align2::RIGHT_CENTER, line, FontId::monospace(11.0), color);
                }
                line += row.ends_with_newline as usize;
            }
            if let (Some(r), Some(l)) = (target, self.go_to.take()) {
                ui.scroll_to_rect(r, Some(egui::Align::Center));
                let at: usize = self.text.split_inclusive('\n').take(l - 1).map(|l| l.chars().count()).sum();
                out.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
                out.state.clone().store(ui.ctx(), out.response.response.id);
                out.response.response.request_focus();
            }

            // Continue the indentation on a new line.
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.is_none());
            if enter
                && out.response.response.changed()
                && let Some(c) = out.cursor_range
            {
                let at = c.primary.index.0;
                let indent = indentation(&self.text, at);
                if !indent.is_empty() {
                    self.text.insert_text(&indent, egui::text::CharIndex(at));
                    out.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at + indent.len()))));
                    out.state.store(ui.ctx(), out.response.response.id);
                }
            }
        });
    }
}

/// The white space a line starting at character `at` should have, given the line before it.
fn indentation(text: &str, at: usize) -> String {
    let before: String = text.chars().take(at.saturating_sub(1)).collect();
    let line = before.rsplit('\n').next().unwrap_or("");
    let mut s: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    if line.trim_end().ends_with(['{', '(', '[']) {
        s.push_str("    ");
    }
    s
}

pub fn job(lang: Lang, text: &str, p: &Palette) -> LayoutJob {
    let mut j = LayoutJob { text: text.into(), ..Default::default() };
    j.wrap.max_width = f32::INFINITY;
    let mut at = 0;
    for (end, kind) in highlight(lang, text) {
        let color: Color32 = p.code.color(kind, p.text);
        let format = egui::TextFormat { font_id: FontId::monospace(SIZE), color, line_height: Some(SIZE * 1.5), ..Default::default() };
        j.append_section(at..end, format);
        at = end;
    }
    if text.is_empty() {
        j.append_section(0..0, egui::TextFormat { font_id: FontId::monospace(SIZE), color: p.text, line_height: Some(SIZE * 1.5), ..Default::default() });
    }
    j
}
trait Append {
    fn append_section(&mut self, r: std::ops::Range<usize>, f: egui::TextFormat);
}
impl Append for LayoutJob {
    fn append_section(&mut self, r: std::ops::Range<usize>, format: egui::TextFormat) {
        self.sections.push(egui::text::LayoutSection { leading_space: 0.0, wrap_indent: 0.0, byte_range: r.start.into()..r.end.into(), format });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn indents_like_the_line_above() {
        assert_eq!(super::indentation("  a\n", 4), "  ");
        assert_eq!(super::indentation("fn x() {\n", 9), "    ");
        assert_eq!(super::indentation("é\n", 2), "");
    }
}
