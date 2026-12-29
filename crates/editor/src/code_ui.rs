//! The text editor: syntax highlighting, line numbers, automatic indentation, build errors in place, and
//! what [language servers](crate::lsp) know.

use crate::{
    core::write_file,
    lsp::{Item, List, Lsp, is_word},
    theme::*,
    tr::*,
    ui::{Issue, context_menu, fuzzy, menu_entry},
};
use dumb_syntax::{Lang, highlight};
use egui::{Align2, Color32, FontId, Frame, Id, Key as K, Margin, Modifiers, Popup, PopupKind, Rect, RectAlign, RichText, Sense, TextBuffer, Ui, pos2, text::LayoutJob, vec2};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    sync::Arc,
};

pub struct CodeDoc {
    /// Relative to the project, or absolute for files outside of it, which can only be read.
    pub path: String,
    pub text: String,
    /// Another number for every change of the text.
    pub rev: u32,
    saved: String,
    pub lang: Lang,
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
        Ok(CodeDoc { path: path.into(), saved: text.clone(), text, rev: 0, lang, go_to: None, conflict: false, cache: None })
    }
    fn read_only(&self) -> bool {
        Path::new(&self.path).is_absolute()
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
            self.rev += 1;
        }
        self.saved = t;
    }

    pub fn ui(&mut self, ui: &mut Ui, issues: &[Issue], lsp: &mut Lsp) {
        let p = palette(ui.ctx());
        if self.conflict {
            Frame::new().fill(p.card).corner_radius(10).inner_margin(8).outer_margin(6).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(p.yellow, t("This file was also changed by another program."));
                    if ui.button(t("Use Theirs")).clicked() {
                        self.text = self.saved.clone();
                        self.rev += 1;
                        self.conflict = false;
                    }
                    if ui.button(t("Keep Mine")).clicked() {
                        self.conflict = false;
                    }
                });
            });
        }
        if self.read_only() {
            Frame::new().inner_margin(Margin::symmetric(12, 5)).show(ui, |ui| ui.label(RichText::new(t("Not part of the project, so it can only be read")).color(p.dim)));
        }
        let lines = self.text.bytes().filter(|b| *b == b'\n').count() + 1;
        let gutter = 16.0 + 8.0 * lines.to_string().len().max(3) as f32;
        let mine: Vec<&Issue> = issues.iter().filter(|i| i.file == self.path).collect();
        let (lang, dark, read_only) = (self.lang, ui.visuals().dark_mode, self.read_only());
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
            let id = ui.make_persistent_id("code");
            let focus = ui.memory(|m| m.has_focus(id));
            // The list gets its keys before the text does.
            let keys = lsp.list.as_ref().filter(|l| focus && l.path == self.path && !fitting(l, &self.text, cursor(ui, id)).is_empty()).map(|_| ListKeys::take(ui));
            let mut unchanging = if read_only { self.text.as_str() } else { "" };
            let text: &mut dyn TextBuffer = if read_only { &mut unchanging } else { &mut self.text };
            let edit = egui::TextEdit::multiline(text)
                .id(id)
                .event_filter(egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: keys.is_some() })
                .font(FontId::monospace(SIZE))
                .frame(Frame::new().inner_margin(Margin { left: gutter as i8, right: 20, top: 8, bottom: 40 }))
                .desired_width(f32::INFINITY)
                .min_size(vec2(0.0, view.height()))
                .layouter(&mut layouter);
            let mut out = edit.show(ui);

            if out.response.response.changed() {
                self.rev += 1;
            }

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
                    self.rev += 1;
                    out.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at + indent.len()))));
                    out.state.clone().store(ui.ctx(), id);
                }
            }
            lsp.sync(self);
            self.suggestions(ui, lsp, &out, keys.unwrap_or_default(), view);
            self.explanations(ui, lsp, &out, view);
        });
    }

    /// The list of what could be typed.
    fn suggestions(&mut self, ui: &mut Ui, lsp: &mut Lsp, out: &egui::text_edit::TextEditOutput, keys: ListKeys, view: Rect) {
        let resp = &out.response.response;
        let id = resp.id;
        if !resp.has_focus() || self.read_only() || keys.close {
            lsp.list = None;
            return;
        }
        let at = cursor(ui, id);
        let word = word_before(&self.text, at);
        let wanted = ui.input_mut(|i| i.consume_key(Modifiers::CTRL, K::Space));
        if wanted || resp.changed() {
            let last = |i: &egui::InputState| i.events.iter().rev().find_map(|e| if let egui::Event::Text(t) = e { t.chars().last() } else { None });
            let typed = ui.input(last);
            let number = word.chars().next().is_some_and(|c| c.is_ascii_digit());
            // Also while deleting, but not when that leaves nothing.
            if wanted || !number && !word.is_empty() && (typed.is_some_and(is_word) || lsp.list.is_some()) || word.is_empty() && typed.is_some_and(|c| lsp.is_trigger(self, c)) {
                lsp.suggest(self, at - word.chars().count(), at);
            } else {
                lsp.list = None;
            }
        }
        let Some(list) = lsp.list.as_mut() else { return };
        if list.path != self.path || list.start != at - word.chars().count() {
            lsp.list = None;
            return;
        }
        let n = {
            let items = fitting(list, &self.text, at);
            // With nothing left to add, Enter is for a new line.
            if items.is_empty() || items.len() == 1 && items[0].insert == word {
                return;
            }
            items.len()
        };
        if resp.changed() {
            list.at = 0;
        }
        list.at = (list.at.min(n - 1) + n + keys.down - keys.up.min(n)) % n;
        let mut chosen = keys.accept.then_some(list.at);

        let p = palette(ui.ctx());
        let here = out.galley.pos_from_cursor(egui::text::CCursor::new(list.start)).translate(out.galley_pos.to_vec2());
        if chosen.is_none() && view.intersects(here) {
            const ROW: f32 = 23.0;
            let items = fitting(list, &self.text, at);
            let area = egui::ScrollArea::vertical().max_height(ROW * 9.0).auto_shrink([false, true]);
            let area = if resp.changed() { area.vertical_scroll_offset(0.0) } else { area };
            let popup = Popup::new(id.with("suggestions"), ui.ctx().clone(), here, ui.layer_id()).kind(PopupKind::Popup);
            popup.align(RectAlign::BOTTOM_START).align_alternatives(&[RectAlign::TOP_START]).gap(3.0).width(460.0).open(true).close_behavior(egui::PopupCloseBehavior::IgnoreClicks).show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                area.show_viewport(ui, |ui, seen| {
                    ui.set_height(ROW * n as f32);
                    let top = ui.max_rect().left_top();
                    let row = |i: usize| Rect::from_min_size(top + vec2(0.0, ROW * i as f32), vec2(ui.available_width(), ROW));
                    if keys.up + keys.down > 0 {
                        ui.scroll_to_rect(row(list.at), None);
                    }
                    for i in (seen.top() / ROW) as usize..((seen.bottom() / ROW).ceil() as usize).min(n) {
                        let (item, r) = (items[i], row(i));
                        let resp = ui.interact(r, ui.scope_id().with(i), Sense::click());
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, i == list.at, &item.label));
                        if i == list.at || resp.hovered() {
                            ui.painter().rect_filled(r, 7.0, if i == list.at { p.select } else { p.hover });
                        }
                        let q = ui.painter_at(r.shrink2(vec2(8.0, 0.0)));
                        let name = q.text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, &item.label, FontId::monospace(12.0), p.code.color(item.kind, p.text));
                        // Cut off where it would run into the name.
                        let rest = Rect::from_min_max(pos2(name.right() + 14.0, r.top()), pos2(r.right() - 8.0, r.bottom()));
                        if rest.width() > 30.0 {
                            let g = q.layout_no_wrap(item.detail.clone(), FontId::monospace(11.0), p.dim);
                            let x = rest.left().max(rest.right() - g.size().x);
                            ui.painter_at(rest).galley(pos2(x, r.center().y - g.size().y * 0.5), g, p.dim);
                        }
                        if resp.clicked() {
                            chosen = Some(i);
                        }
                    }
                });
            });
        }
        if let Some(i) = chosen {
            let item = fitting(list, &self.text, at)[i];
            let start = item.start.min(at);
            let mut end = egui::text::CCursor::new(start);
            self.text.delete_char_range(egui::text::CharIndex(start)..egui::text::CharIndex(at));
            self.text.insert_text_at(&mut end, &item.insert, usize::MAX);
            self.rev += 1;
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
            state.store(ui.ctx(), id);
            resp.request_focus();
            lsp.list = None;
        }
    }

    /// What is under the pointer: what it is, and where it comes from.
    fn explanations(&mut self, ui: &mut Ui, lsp: &mut Lsp, out: &egui::text_edit::TextEditOutput, view: Rect) {
        let resp = &out.response.response;
        let text = &self.text;
        let word_at = |pos: egui::Pos2| {
            let near = out.galley.cursor_from_pos(pos - out.galley_pos);
            let w = word_around(text, near.index.0);
            let edge = |i: usize| out.galley.pos_from_cursor(egui::text::CCursor::new(i)).translate(out.galley_pos.to_vec2());
            let r = edge(w.start).union(edge(w.end));
            // To the right of a line, the nearest character is its last one.
            (!w.is_empty() && r.contains(pos)).then_some((w, r))
        };
        let jump = |ui: &Ui| ui.input(|i| i.modifiers.command);
        let pointer = ui.ctx().pointer_hover_pos().filter(|p| resp.hovered() && view.contains(*p));
        let under = pointer.and_then(word_at);
        if under.is_some() && jump(ui) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if let Some((w, _)) = under.as_ref().filter(|_| resp.clicked() && jump(ui)) {
            lsp.find_definition(self, w.start);
        }
        if resp.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, K::F12)) {
            lsp.find_definition(self, cursor(ui, resp.id));
        }
        if matches!(self.lang, Lang::Rust | Lang::Swift) {
            let menu = resp.id.with("menu word");
            if resp.secondary_clicked()
                && let Some(p) = resp.interact_pointer_pos()
            {
                ui.data_mut(|d| d.insert_temp(menu, word_at(p).map(|w| w.0.start)));
            }
            context_menu(resp, |ui| {
                let at = ui.data(|d| d.get_temp::<Option<usize>>(menu)).flatten();
                ui.add_enabled_ui(at.is_some(), |ui| {
                    if menu_entry(ui, "code", t("Go to Definition"), "F12") {
                        lsp.find_definition(self, at.unwrap_or(0));
                    }
                });
            });
        }

        // Explained after resting on it for a moment.
        const REST: f32 = 0.4;
        let quiet = lsp.list.is_none() && !resp.changed() && !resp.context_menu_opened() && !ui.input(|i| i.pointer.any_down());
        let Some((word, place)) = under.filter(|_| quiet) else {
            lsp.hover = None;
            return;
        };
        if lsp.hover.as_ref().is_none_or(|h| h.path != self.path || h.word != word) {
            lsp.hover = None;
            let still = ui.input(|i| i.pointer.time_since_last_movement());
            if still < REST {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32(REST - still));
                return;
            }
            lsp.explain(self, word);
        }
        let Some(text) = lsp.hover.as_ref().and_then(|h| h.text.as_ref()) else { return };
        let popup = Popup::new(resp.id.with("explanation"), ui.ctx().clone(), place, ui.layer_id()).kind(PopupKind::Tooltip);
        popup.align(RectAlign::TOP_START).align_alternatives(&[RectAlign::BOTTOM_START]).gap(4.0).interactable(false).open(true).show(|ui| {
            ui.set_max_width(560.0);
            explanation(ui, text);
        });
    }
}

/// What was pressed while the list was open.
#[derive(Default)]
struct ListKeys {
    up: usize,
    down: usize,
    accept: bool,
    close: bool,
}
impl ListKeys {
    fn take(ui: &Ui) -> Self {
        let n = |k| ui.input_mut(|i| i.count_and_consume_key(Modifiers::NONE, k));
        ListKeys { up: n(K::ArrowUp), down: n(K::ArrowDown), accept: n(K::Enter) + n(K::Tab) > 0, close: n(K::Escape) > 0 }
    }
}

fn cursor(ui: &Ui, id: Id) -> usize {
    egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range()).map_or(0, |r| r.primary.index.0)
}
/// What was typed of the word that the cursor is in or behind.
fn word_before(text: &str, at: usize) -> String {
    let before: Vec<char> = text.chars().take(at).collect();
    let n = before.iter().rev().take_while(|c| is_word(**c)).count();
    before[before.len() - n..].iter().collect()
}
fn word_around(text: &str, at: usize) -> std::ops::Range<usize> {
    let at = at.min(text.chars().count());
    let n = text.chars().skip(at).take_while(|c| is_word(*c)).count();
    at - word_before(text, at).chars().count()..at + n
}
/// The suggestions for what was typed until now, best first.
fn fitting<'a>(list: &'a List, text: &str, at: usize) -> Vec<&'a Item> {
    let word = word_before(text, at).to_lowercase();
    // The server knows best which of those that begin with the word is meant.
    let cost = |i: &Item| if i.filter.to_lowercase().starts_with(&word) { Some(0) } else { fuzzy(&word, &i.filter).map(|c| c + 1) };
    let mut all: Vec<_> = list.items.iter().filter_map(|i| Some((cost(i)?, i))).collect();
    all.sort_by(|(a, i), (b, j)| (a, &i.sort).cmp(&(b, &j.sort)));
    all.into_iter().map(|i| i.1).collect()
}

/// Markdown, as far as servers use it: code between fences, and paragraphs.
fn explanation(ui: &mut Ui, text: &str) {
    const LINES: usize = 26;
    let p = palette(ui.ctx());
    let mut left = LINES;
    for (i, part) in text.split("```").enumerate() {
        let code = i % 2 == 1;
        let (tag, body) = if code { part.split_once('\n').unwrap_or(("", part)) } else { ("", part) };
        for block in if code { vec![body] } else { body.split("\n\n").collect() } {
            let block = block.trim_matches('\n');
            if block.trim().is_empty() || left == 0 {
                continue;
            }
            let lines: Vec<&str> = block.lines().take(left).collect();
            left -= lines.len();
            if code {
                // Examples in Rust do not have to say so.
                let mut j = job(if tag.is_empty() { Lang::Rust } else { Lang::from_tag(tag.split(',').next().unwrap_or("")) }, &lines.join("\n"), &p);
                j.wrap.max_width = ui.available_width();
                ui.label(j);
            } else if block.trim() == "---" {
                ui.separator();
            } else {
                let plain = lines.join("\n").replace(['`', '*'], "");
                ui.label(RichText::new(plain.trim_start_matches(['#', ' '])).color(p.text));
            }
        }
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

    #[test]
    fn suggestions_with_the_keyboard() {
        use super::*;
        use egui::Event;
        let (mut ed, _t) = crate::core::tests::editor("suggest", false);
        let mut d = CodeDoc::open(&ed.project.root, "code/src/lib.rs").unwrap();
        (d.text, d.go_to) = (String::new(), Some(1));
        let (mut lsp, say, told) = crate::lsp::tests::fake(&mut ed, &d);
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut frame = |d: &mut CodeDoc, lsp: &mut Lsp, events: Vec<Event>| {
            time += 0.02;
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0)));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect, time: Some(time), events, focused: true, ..Default::default() }, |ui| d.ui(ui, &[], lsp));
            out.textures_delta.clear();
        };
        let key = |key| vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
        let mut answer = |d: &CodeDoc, lsp: &mut Lsp| {
            let asked = told.try_iter().filter(|m| m["method"] == "textDocument/completion").last().expect("asked");
            say.send(serde_json::json!({ "id": asked["id"], "result": [{ "label": "spin" }, { "label": "spawn" }, { "label": "other" }] })).unwrap();
            lsp.update(&mut ed, [d].into_iter());
        };
        (0..3).for_each(|_| frame(&mut d, &mut lsp, vec![]));
        for c in ["a", ".", "s"] {
            frame(&mut d, &mut lsp, vec![Event::Text(c.into())]);
        }
        answer(&d, &mut lsp);
        frame(&mut d, &mut lsp, vec![]);
        // Sorted, so the second one is `spin`. What was typed since still counts.
        frame(&mut d, &mut lsp, key(K::ArrowDown));
        frame(&mut d, &mut lsp, key(K::Enter));
        assert_eq!(d.text, "a.spin");
        // The cursor is behind it, and Enter is only Enter again.
        frame(&mut d, &mut lsp, key(K::Enter));
        frame(&mut d, &mut lsp, vec![Event::Text("s".into())]);
        assert_eq!(d.text, "a.spin\ns");
        // Escape closes the list, but typing goes on.
        answer(&d, &mut lsp);
        frame(&mut d, &mut lsp, vec![]);
        frame(&mut d, &mut lsp, key(K::Escape));
        assert!(lsp.list.is_none());
        frame(&mut d, &mut lsp, vec![Event::Text(";".into())]);
        assert_eq!(d.text, "a.spin\ns;");
        // Files from elsewhere stay as they are.
        d.path = if cfg!(windows) { "C:/x.rs" } else { "/x.rs" }.into();
        d.go_to = Some(1);
        (0..3).for_each(|_| frame(&mut d, &mut lsp, vec![]));
        frame(&mut d, &mut lsp, vec![Event::Text("x".into())]);
        assert_eq!(d.text, "a.spin\ns;");
    }

    #[test]
    fn words() {
        use super::{word_around, word_before};
        assert_eq!((word_before("é.spawn", 4).as_str(), word_around("é.spawn(", 4)), ("sp", 2..7));
        assert_eq!((word_before("a.", 2).as_str(), word_around("a. ", 3)), ("", 3..3));
        assert_eq!(word_around("ab", 9), 0..2);
    }
}
