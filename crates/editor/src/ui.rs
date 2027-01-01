//! The editor's interface: toolbar, navigator on the left, documents in the middle, inspector on the
//! right, console below. It only needs an egui context, so the same code runs in a window, on a panel
//! floating in a headset, and off screen for screenshots.

use crate::{tr::*, circuit_ui::CircuitDoc, code_ui::CodeDoc, core::*, export_ui::ExportUi, git::{Diff, Git, mark}, inspector, lsp::Lsp, theme::*, viewport::*};
use dumb_engine::*;
use dumb_render::Renderer;
use egui::{Align, Color32, CornerRadius, Frame, Key as K, Layout, Margin, Modifiers, Rect, Response, RichText, Sense, Stroke, Ui, pos2, vec2 as evec2};
use std::{collections::HashMap, path::PathBuf, time::Duration};

pub enum Doc {
    Scene,
    Code(CodeDoc),
    Circuit(CircuitDoc),
    Export,
    Diff(Diff),
}
impl Doc {
    /// Relative to the project folder; empty for documents that are not files.
    pub fn path(&self) -> &str {
        match self {
            Doc::Code(d) => &d.path,
            Doc::Circuit(d) => &d.path,
            _ => "",
        }
    }
    fn dirty(&self, ed: &Editor) -> bool {
        match self {
            Doc::Scene => ed.dirty,
            Doc::Code(d) => d.dirty(),
            Doc::Circuit(d) => d.dirty,
            Doc::Export | Doc::Diff(_) => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Nav {
    Scene,
    Files,
    Changes,
    Issues,
}

#[derive(Clone, PartialEq)]
pub enum Ask {
    Open,
    AddEntity,
    /// A scene to place, below an entity.
    PlaceScene(Option<Entity>),
    AddComponent,
    AddChip([f32; 2]),
}
/// The kinds of files that `EditorUi::open` can show.
pub fn can_open(path: &str) -> bool {
    let ending = path.rsplit('.').next().unwrap_or("");
    CODE.contains(&ending) || path.starts_with("assets/") && ["scene", "circuit", "shader"].contains(&ending)
}
const CODE: [&str; 9] = ["rs", "swift", "toml", "md", "txt", "wgsl", "h", "c", "lang"];

struct Finder {
    ask: Ask,
    query: String,
    at: usize,
}

/// A compiler error or warning with a place in a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    /// Relative to the project.
    pub file: String,
    pub line: usize,
    pub message: String,
    pub error: bool,
    /// Whether it is from a language server, about what is being typed, and not from a build.
    pub live: bool,
}

pub struct EditorUi {
    pub viewport: Viewport,
    pub docs: Vec<Doc>,
    pub tab: usize,
    pub export: ExportUi,
    pub nav: Nav,
    show_nav: bool,
    show_inspector: bool,
    show_debug: bool,
    debug_profile: bool,
    console_filter: String,
    finder: Option<Finder>,
    collapsed: std::collections::HashSet<Entity>,
    renaming: Option<(Entity, String)>,
    /// A path in the project, and its new name so far.
    renaming_file: Option<(String, String)>,
    /// The list should scroll to what is being renamed.
    reveal: bool,
    /// The file or folder that was clicked last.
    picked: Option<String>,
    /// Where in the scene the menu was asked for, and where the next new entity goes.
    pub clicked_at: Option<Vec3>,
    add_at: Option<Vec3>,
    rows: Vec<Row>,
    rows_key: (u32, u32, usize),
    /// Paths in the project. Folders with nothing in them are there too, with a slash at the end.
    files: Vec<String>,
    files_seen: Option<u32>,
    closed_folders: std::collections::HashSet<String>,
    tree_filter: String,
    pub issues: Vec<Issue>,
    pub lsp: Lsp,
    git: Git,
    frame_times: std::collections::VecDeque<f32>,
    /// In a headset there is no viewport: the user is standing in the scene.
    pub immersive: bool,
    /// Set by the toolbar; the host starts or ends the XR session.
    pub want_xr: Option<bool>,
    pub xr_available: bool,
    /// Shows the room behind the scene while editing in a headset that can.
    pub passthrough: bool,
    pub can_passthrough: bool,
    /// The circuit on the board in the headset, which stays there while the panel shows something else.
    circuit: Option<String>,
    /// The board should come to the user.
    pub bring_board: bool,
    confirm_close: Option<usize>,
    /// A file or folder, and what uses it.
    confirm_delete: Option<(String, Vec<String>)>,
    pub confirm_quit: bool,
    pub quit: bool,
    /// The folder with all projects, where the system does not let people choose one.
    pub projects: Option<PathBuf>,
    /// The host should open this one instead.
    pub next_project: Option<PathBuf>,
    /// The lines of the licenses, while they are shown.
    about: Option<Vec<String>>,
}

#[derive(Clone)]
struct Row {
    e: Entity,
    depth: u16,
    children: bool,
}

pub fn card(p: &Palette) -> Frame {
    Frame::new().fill(p.panel).corner_radius(CornerRadius::same(14)).stroke(Stroke::new(1.0, p.line))
}

/// A square button with one of our icons.
pub fn icon_button(ui: &mut Ui, name: &str, on: bool, tip: &str) -> Response {
    let p = palette(ui.ctx());
    let (r, resp) = ui.allocate_exact_size(evec2(28.0, 24.0), Sense::click());
    let resp = resp.on_hover_text(tip);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tip));
    let fill = if resp.is_pointer_button_down_on() {
        p.press
    } else if resp.hovered() {
        p.hover
    } else if on {
        p.field
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(r, 7.0, fill);
    let color = if !ui.is_enabled() { p.faint } else if on { p.accent } else { p.text };
    icon(ui.painter(), r.shrink2(evec2(6.0, 4.0)), name, color);
    resp
}

/// A menu for right-clicks, or for holding a finger or a pinch still.
pub fn context_menu(resp: &Response, f: impl FnOnce(&mut Ui)) {
    resp.context_menu(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        f(ui);
    });
}

/// A line in a menu. Without an icon, the text begins at the edge. Returns whether it was chosen.
pub fn menu_entry(ui: &mut Ui, name: &str, label: &str, keys: &str) -> bool {
    menu_line(ui, name, label, keys).clicked()
}
fn menu_line(ui: &mut Ui, name: &str, label: &str, keys: &str) -> Response {
    let p = palette(ui.ctx());
    // Shortcuts are of no use to a pointer in the air, but larger targets are.
    let air = ui.style().interaction.interact_radius > 8.0;
    let keys = if air { "" } else { keys };
    let color = if !ui.is_enabled() { p.faint } else if name == "trash" { p.red } else { p.text };
    let font = egui::FontId::proportional;
    let label = ui.painter().layout_no_wrap(label.into(), font(12.5), color);
    let keys = ui.painter().layout_no_wrap(keys.into(), font(11.5), p.dim);
    let left = if name.is_empty() { 9.0 } else { 31.0 };
    let wide = left + label.size().x + if keys.size().x > 0.0 { keys.size().x + 24.0 } else { 0.0 } + 9.0;
    let (r, resp) = ui.allocate_at_least(evec2(wide.max(190.0), if air { 31.0 } else { 25.0 }), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label.text()));
    if resp.is_pointer_button_down_on() || resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 7.0, if resp.is_pointer_button_down_on() { p.press } else { p.hover });
    }
    icon(ui.painter(), Rect::from_center_size(r.left_center() + evec2(16.0, 0.0), evec2(14.0, 14.0)), name, if name == "trash" { color } else { p.dim });
    let y = |g: &egui::Galley| r.center().y - g.size().y * 0.5;
    ui.painter().galley(pos2(r.right() - 9.0 - keys.size().x, y(&keys)), keys, p.dim);
    ui.painter().galley(pos2(r.left() + left, y(&label)), label, color);
    resp
}

/// A name being typed in a list, whose first `selected` characters are replaced by typing. Returns whether
/// to take it, once that is decided.
fn name_field(ui: &mut Ui, at: Rect, text: &mut String, selected: usize) -> Option<bool> {
    // On its own, or it would make the row taller.
    let at = at.shrink2(evec2(0.0, 1.5));
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(at));
    row.spacing_mut().interact_size.y = at.height();
    let field = egui::TextEdit::singleline(text).id(egui::Id::unique("new name")).margin(Margin::symmetric(4, 2)).align(egui::Align2::LEFT_CENTER);
    let edit = row.put(at, field);
    edit.request_focus();
    if edit.gained_focus() {
        use egui::text::{CCursor, CCursorRange};
        let mut state = egui::TextEdit::load_state(ui.ctx(), edit.id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(selected))));
        state.store(ui.ctx(), edit.id);
    }
    let (enter, esc) = ui.input(|i| (i.key_pressed(K::Enter), i.key_pressed(K::Escape)));
    (enter || esc || edit.clicked_elsewhere()).then_some(!esc)
}

/// Scrolls a list of rows so that one of them is in the middle.
fn scroll_to_row(area: egui::ScrollArea, row: Option<usize>, height: f32) -> egui::ScrollArea {
    match row {
        Some(i) => area.vertical_scroll_offset((i as f32 * 24.0 - height * 0.5).max(0.0)),
        None => area,
    }
}

/// Buttons grouped on a shared rounded background.
pub fn group<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    let p = palette(ui.ctx());
    Frame::new()
        .fill(p.card)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(3, 2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(f).inner
        })
        .inner
}

pub fn small_caps(ui: &mut Ui, s: &str) {
    let p = palette(ui.ctx());
    ui.label(RichText::new(s).size(10.5).strong().color(p.dim));
}

/// A dialog with a button for `action` and one to cancel. Returns whether to do it, once that is decided.
pub fn confirm(ui: &Ui, title: &str, action: &str, danger: bool, body: impl FnOnce(&mut Ui)) -> Option<bool> {
    let mut done = None;
    let r = egui::Modal::new(egui::Id::unique("ask")).show(ui.ctx(), |ui| {
        let p = palette(ui.ctx());
        ui.set_width(320.0);
        ui.heading(title);
        body(ui);
        ui.add_space(10.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let button = egui::Button::new(RichText::new(action).color(Color32::WHITE)).fill(if danger { p.red } else { p.accent });
            // Nothing is deleted by a key that was meant for something else.
            if ui.add(button).clicked() || !danger && ui.input(|i| i.key_pressed(K::Enter)) {
                done = Some(true);
            }
            if ui.button(t("Cancel")).clicked() {
                done = Some(false);
            }
        });
    });
    done.or(r.should_close().then_some(false))
}

/// Where subsequence `q` matches in `s`: lower is better, `None` if it does not.
pub fn fuzzy(q: &str, s: &str) -> Option<usize> {
    let low = s.to_lowercase();
    let q = q.to_lowercase().replace(' ', "");
    if let Some(i) = low.find(&q) {
        return Some(i + (low.len() - q.len()) / 4);
    }
    let (mut at, mut cost) = (0, 100);
    for c in q.chars() {
        let n = low[at..].find(c)?;
        (at, cost) = (at + n + c.len_utf8(), cost + n);
    }
    Some(cost)
}

impl EditorUi {
    pub fn new(immersive: bool) -> Self {
        EditorUi {
            viewport: Viewport::default(),
            docs: vec![Doc::Scene],
            tab: 0,
            export: ExportUi::default(),
            nav: Nav::Scene,
            show_nav: true,
            show_inspector: true,
            show_debug: true,
            debug_profile: false,
            console_filter: String::new(),
            finder: None,
            collapsed: Default::default(),
            renaming: None,
            renaming_file: None,
            reveal: false,
            picked: None,
            clicked_at: None,
            add_at: None,
            rows: vec![],
            rows_key: (u32::MAX, 0, 0),
            files: vec![],
            files_seen: None,
            closed_folders: Default::default(),
            tree_filter: String::new(),
            issues: vec![],
            lsp: Lsp::default(),
            git: Git::default(),
            frame_times: Default::default(),
            immersive,
            want_xr: None,
            xr_available: false,
            passthrough: setting("passthrough").is_some_and(|v| v == "true"),
            can_passthrough: false,
            circuit: None,
            bring_board: false,
            confirm_close: None,
            confirm_delete: None,
            confirm_quit: false,
            about: None,
            quit: false,
            projects: None,
            next_project: None,
        }
    }

    /// Hides what there is no space for, in points.
    pub fn fit(&mut self, size: egui::Vec2) {
        (self.show_nav, self.show_inspector) = (size.x >= 700.0, size.x >= 700.0);
        self.show_debug = size.y >= 620.0;
    }

    pub fn unsaved(&self, ed: &Editor) -> bool {
        ed.dirty || self.docs.iter().any(|d| d.dirty(ed))
    }

    /// Opens a project file in the right kind of document.
    pub fn open(&mut self, ed: &mut Editor, path: &str) {
        if let Some(i) = self.docs.iter().position(|d| !path.is_empty() && d.path() == path) {
            self.tab = i;
            return;
        }
        let doc = match (path.rsplit('.').next().unwrap_or(""), path.strip_prefix("assets/")) {
            ("scene", Some(rel)) => {
                if ed.scene != rel {
                    if ed.dirty {
                        let _ = ed.save_scene();
                    }
                    ed.load_scene(rel);
                }
                self.tab = self.docs.iter().position(|d| matches!(d, Doc::Scene)).unwrap_or(0);
                return;
            }
            ("circuit" | "shader", Some(_)) => CircuitDoc::open(ed, path).map(Doc::Circuit),
            (e, _) if CODE.contains(&e) => CodeDoc::open(&ed.project.root, path).map(Doc::Code),
            _ => return,
        };
        match doc {
            Ok(d) => {
                self.docs.push(d);
                self.tab = self.docs.len() - 1;
            }
            Err(e) => ed.log(Level::Error, &e),
        }
    }

    pub fn open_export(&mut self) {
        self.tab = self.docs.iter().position(|d| matches!(d, Doc::Export)).unwrap_or_else(|| {
            self.docs.push(Doc::Export);
            self.docs.len() - 1
        });
    }

    pub fn save(&mut self, ed: &mut Editor, all: bool) {
        for i in 0..self.docs.len() {
            if (all || i == self.tab) && self.docs[i].dirty(ed) {
                let r = match &mut self.docs[i] {
                    Doc::Scene => ed.save_scene(),
                    Doc::Code(d) => d.save(&ed.project.root),
                    Doc::Circuit(d) => d.save(ed),
                    Doc::Export | Doc::Diff(_) => Ok(()),
                };
                if let Err(e) = r {
                    ed.log(Level::Error, &e);
                }
            }
        }
    }

    /// Everything and without questions, also while the game runs.
    pub fn save_now(&mut self, ed: &mut Editor) {
        if ed.dirty && let Err(e) = ed.save_now() {
            ed.log(Level::Error, &e);
        }
        self.save(ed, true);
    }

    // ---- one frame -----------------------------------------------------------------------------

    pub fn ui(&mut self, ui: &mut Ui, ed: &mut Editor, r: &Renderer, texture: Option<egui::TextureId>) {
        let p = palette(ui.ctx());
        ui.painter().rect_filled(ui.max_rect(), 0.0, p.window);
        self.follow_files(ed);
        self.follow_git(ui, ed);
        self.shortcuts(ui, ed, r);

        egui::Panel::top("toolbar").frame(Frame::new().inner_margin(Margin { left: 10, right: 10, top: 8, bottom: 4 })).show_separator_line(false).show(ui, |ui| self.toolbar(ui, ed));
        let gap = |m: Margin| card(&p).outer_margin(m);
        if self.show_nav {
            let frame = gap(Margin { left: 8, right: 3, top: 4, bottom: 8 });
            egui::Panel::left("navigator").frame(frame).default_size(236.0).size_range(170.0..=460.0).show_separator_line(false).show(ui, |ui| self.navigator(ui, ed));
        }
        if self.show_inspector {
            let frame = gap(Margin { left: 3, right: 8, top: 4, bottom: 8 });
            egui::Panel::right("inspector").frame(frame).default_size(292.0).size_range(230.0..=480.0).show_separator_line(false).show(ui, |ui| self.inspector(ui, ed));
        }
        let sides = (if self.show_nav { 3 } else { 8 }, if self.show_inspector { 3 } else { 8 });
        if self.show_debug {
            let frame = gap(Margin { left: sides.0, right: sides.1, top: 3, bottom: 8 });
            egui::Panel::bottom("debug").frame(frame).resizable(true).default_size(150.0).size_range(80.0..=600.0).show_separator_line(false).show(ui, |ui| self.debug_area(ui, ed, r));
        }
        let frame = gap(Margin { left: sides.0, right: sides.1, top: 4, bottom: if self.show_debug { 3 } else { 8 } }).fill(p.canvas);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| self.center(ui, ed, r, texture));
        if !(self.immersive && self.finds_chips()) {
            self.finder_ui(ui, ed);
        }
        self.dialogs(ui, ed);
        if !ui.input(|i| i.pointer.any_down()) && ui.memory(|m| m.focused().is_none()) {
            ed.end_merge();
        }
    }

    /// Reacts to what happened outside: changed files and new build results.
    fn follow_files(&mut self, ed: &mut Editor) {
        if let Some(f) = ed.open_next.take() {
            self.open(ed, &f);
        }
        for f in std::mem::take(&mut ed.changed_files) {
            self.lsp.changed_on_disk(&f);
            for d in &mut self.docs {
                match d {
                    Doc::Code(d) if ed.project.root.join(&d.path) == f => d.changed_on_disk(&ed.project.root),
                    Doc::Circuit(d) if ed.project.root.join(&d.path) == f => d.changed_on_disk(&ed.project.root),
                    _ => {}
                }
            }
        }
        if self.files_seen != Some(ed.files_version) {
            self.files_seen = Some(ed.files_version);
            self.files = dumb_export::walk(&ed.project.root).into_iter().filter(|f| !f.starts_with("dist/") && !f.starts_with("code/target/") && !f.ends_with("Cargo.lock")).collect();
            self.files.extend(empty_folders(&ed.project.root));
            self.files.sort();
        }
        self.issues = ed.build_results().filter_map(|(_, r)| r.as_ref().err()).flat_map(|e| parse_issues(e, &ed.project.root)).collect();
        self.lsp.update(ed, self.docs.iter().filter_map(|d| if let Doc::Code(d) = d { Some(d) } else { None }));
        // The compiler knows better.
        let built = self.issues.len();
        for i in self.lsp.issues() {
            if !self.issues[..built].iter().any(|b| (&b.file, b.line) == (&i.file, i.line)) {
                self.issues.push(i.clone());
            }
        }
        if let Some((path, line)) = self.lsp.go_to.take() {
            self.open_at(ed, &path, line);
        }
    }

    fn follow_git(&mut self, ui: &Ui, ed: &mut Editor) {
        // One of the two interfaces is enough, as with the servers.
        if !self.lsp.paused {
            self.git.update(ed, ui.ctx(), self.show_nav && self.nav == Nav::Changes);
        }
        if let Some((name, text)) = self.git.show.take() {
            // One is enough, or they would pile up.
            let doc = Doc::Diff(Diff::new(name, text));
            match self.docs.iter().position(|d| matches!(d, Doc::Diff(_))) {
                Some(i) => (self.docs[i], self.tab) = (doc, i),
                None => {
                    self.docs.push(doc);
                    self.tab = self.docs.len() - 1;
                }
            }
        }
        if let Some(save) = self.git.wants_save() {
            if save {
                self.save(ed, true);
            }
            self.git.go(ed);
        }
    }

    fn open_at(&mut self, ed: &mut Editor, path: &str, line: usize) {
        self.open(ed, path);
        if let Some(Doc::Code(d)) = self.docs.get_mut(self.tab).filter(|d| d.path() == path) {
            d.go_to = Some(line);
        }
    }

    fn shortcuts(&mut self, ui: &mut Ui, ed: &mut Editor, r: &Renderer) {
        let hit = |ui: &Ui, m: Modifiers, k: K| ui.input_mut(|i| i.consume_key(m, k));
        const CMD: Modifiers = Modifiers::COMMAND;
        if hit(ui, CMD, K::S) {
            self.save(ed, true);
        }
        if hit(ui, CMD, K::P) || hit(ui, CMD.plus(Modifiers::SHIFT), K::O) {
            self.ask(Ask::Open);
        }
        if hit(ui, CMD, K::R) {
            if ed.mode == Mode::Edit { ed.play() } else { ed.stop() }
        }
        if hit(ui, CMD, K::Num0) {
            self.show_nav = !self.show_nav;
        }
        if hit(ui, CMD, K::W) && self.tab > 0 {
            self.close(ed, self.tab);
        }
        #[cfg(feature = "docs")]
        if hit(ui, Modifiers::NONE, K::F1)
            && let Err(e) = crate::help::open()
        {
            ed.log(Level::Error, &e);
        }
        // Everything below belongs to whoever is typing, or to the running game.
        let game = self.viewport.shows_game(ed) && ed.mode == Mode::Play;
        if ui.ctx().text_edit_focused() || self.finder.is_some() || game {
            return;
        }
        if hit(ui, Modifiers::NONE, K::F2) {
            if self.nav == Nav::Files {
                if let Some(path) = self.picked.clone().filter(|p| !is_fixed(p)) {
                    self.rename_path(&path, true);
                }
            } else if let Some(&e) = ed.selection.first() {
                self.rename_entity(ed, e, true);
            }
        }
        if !matches!(self.docs.get(self.tab), Some(Doc::Scene)) {
            return;
        }
        if hit(ui, CMD.plus(Modifiers::SHIFT), K::Z) || hit(ui, CMD, K::Y) {
            ed.redo();
        }
        if hit(ui, CMD, K::Z) {
            ed.undo();
        }
        if hit(ui, CMD, K::D) {
            ed.duplicate();
        }
        if hit(ui, CMD, K::A) {
            ed.selection = ed.app.world.query::<Entity>().without::<Generated>().iter().collect();
        }
        if hit(ui, CMD.plus(Modifiers::SHIFT), K::L) {
            self.ask(Ask::AddEntity);
        }
        if hit(ui, Modifiers::NONE, K::Delete) || hit(ui, Modifiers::NONE, K::Backspace) {
            ed.delete_selection();
        }
        let events = ui.input(|i| i.events.clone());
        for e in events {
            match e {
                egui::Event::Copy if !ed.selection.is_empty() => ui.ctx().copy_text(ed.copy()),
                egui::Event::Cut if !ed.selection.is_empty() => {
                    ui.ctx().copy_text(ed.copy());
                    ed.delete_selection();
                }
                egui::Event::Paste(t) => drop(ed.paste(&t)),
                _ => {}
            }
        }
        // While flying, WASD and friends move the camera.
        if ui.input(|i| i.pointer.secondary_down()) {
            return;
        }
        for (k, t) in [(K::W, Tool::Move), (K::E, Tool::Rotate), (K::R, Tool::Scale)] {
            if hit(ui, Modifiers::NONE, k) {
                self.viewport.tool = t;
            }
        }
        if hit(ui, Modifiers::NONE, K::F) {
            self.viewport.focus(ed, r);
        }
        // In the headset this only hides the keyboard.
        if !self.immersive && !ui.ctx().any_popup_open() && hit(ui, Modifiers::NONE, K::Escape) {
            ed.selection.clear();
        }
    }

    // ---- toolbar -------------------------------------------------------------------------------

    fn toolbar(&mut self, ui: &mut Ui, ed: &mut Editor) {
        let p = palette(ui.ctx());
        ui.horizontal(|ui| {
            group(ui, |ui| {
                if icon_button(ui, "sidebar_left", self.show_nav, t("Navigator (Ctrl+0)")).clicked() {
                    self.show_nav = !self.show_nav;
                }
            });
            group(ui, |ui| {
                let playing = ed.mode == Mode::Play;
                let tip = if playing { k("Pause") } else { k("Play (Ctrl+R)") };
                if icon_button(ui, if playing { "pause" } else { "play" }, ed.mode != Mode::Edit, t(tip)).clicked() {
                    ed.play();
                }
                ui.add_enabled_ui(ed.mode != Mode::Edit, |ui| {
                    if icon_button(ui, "stop", false, t("Stop and restore the scene (Ctrl+R)")).clicked() {
                        ed.stop();
                    }
                });
            });
            self.file_menu(ui, ed);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                group(ui, |ui| {
                    if icon_button(ui, "sidebar_right", self.show_inspector, t("Inspector")).clicked() {
                        self.show_inspector = !self.show_inspector;
                    }
                    if icon_button(ui, "panel_bottom", self.show_debug, t("Console")).clicked() {
                        self.show_debug = !self.show_debug;
                    }
                });
                group(ui, |ui| {
                    if self.can_passthrough && icon_button(ui, "room", self.passthrough, t("Show the room around you")).clicked() {
                        self.passthrough = !self.passthrough;
                        save_setting("passthrough", &self.passthrough.to_string());
                    }
                    if self.xr_available || self.immersive {
                        let tip = if self.immersive { k("Leave the headset") } else { k("Edit in the headset") };
                        if icon_button(ui, "headset", self.immersive, t(tip)).clicked() {
                            self.want_xr = Some(!self.immersive);
                        }
                    }
                    if icon_button(ui, "export", false, t("Export")).clicked() {
                        self.open_export();
                    }
                    if icon_button(ui, "plus", false, t("Add an entity (Ctrl+Shift+L)")).clicked() {
                        self.ask(Ask::AddEntity);
                    }
                });
                // The activity capsule takes the space in between.
                let w = (ui.available_width() - 16.0).clamp(0.0, 520.0);
                let spare = ui.available_width() - w;
                ui.add_space(spare * 0.5);
                if w > 180.0 {
                    self.activity(ui, ed, w, &p);
                }
            });
        });
    }

    fn activity(&mut self, ui: &mut Ui, ed: &Editor, w: f32, p: &Palette) {
        let (r, resp) = ui.allocate_exact_size(evec2(w, 28.0), Sense::click());
        ui.painter().rect_filled(r, 10.0, if resp.hovered() { p.field } else { p.card });
        let errors = self.issues.iter().filter(|i| i.error && !i.live).count();
        let (dot, right) = match (ed.activity(), ed.mode) {
            (Some(a), _) => (p.yellow, a),
            (_, Mode::Play) => (p.green, t("Running").into()),
            (_, Mode::Pause) => (p.yellow, t("Paused").into()),
            _ if errors > 0 => (p.red, tn("Build failed - {n} errors", errors)),
            _ if ed.build_results().any(|(_, r)| r.is_err()) => (p.red, t("Build failed").into()),
            _ if self.lsp.busy() => (p.yellow, t("Analyzing code").into()),
            _ => {
                let times: Vec<String> = ed.build_results().filter_map(|(n, r)| Some(format!("{n} {}", nice_time(*r.as_ref().ok()?)))).collect();
                (p.green, if times.is_empty() { t("Ready").into() } else { tf("Ready - built {times}", &[("times", &times.join(", "))]) })
            }
        };
        let busy = ed.activity().is_some();
        let q = ui.painter_at(r.shrink2(evec2(12.0, 0.0)));
        let font = egui::FontId::proportional(12.0);
        q.text(r.left_center() + evec2(12.0, 0.0), egui::Align2::LEFT_CENTER, format!("{}  >  {}", ed.project.manifest.name, ed.scene.rsplit('/').next().unwrap_or("")), font.clone(), p.text);
        let g = q.layout_no_wrap(right, font, p.dim);
        let x = (r.right() - 12.0 - g.size().x).max(r.center().x - 40.0);
        q.galley(pos2(x, r.center().y - g.size().y * 0.5), g, p.dim);
        let pulse = if busy { 0.55 + 0.45 * (ui.input(|i| i.time) * 4.0).sin() as f32 } else { 1.0 };
        q.circle_filled(pos2(x - 11.0, r.center().y), 3.6, dot.gamma_multiply(pulse));
        if busy {
            ui.ctx().request_repaint_after(Duration::from_millis(60));
        }
        if resp.clicked() {
            if errors > 0 { self.nav = Nav::Issues } else { self.show_debug = true }
        }
    }

    fn file_menu(&mut self, ui: &mut Ui, ed: &mut Editor) {
        let entry = |ui: &mut Ui, s: &str, keys: &str| menu_entry(ui, "", s, keys);
        for menu in [k("File"), k("Edit"), k("View"), k("Help")] {
            ui.menu_button(RichText::new(t(menu)), |ui| {
                match menu {
                    "File" => {
                        if entry(ui, t("Open Quickly..."), "Ctrl+P") {
                            self.ask(Ask::Open);
                        }
                        if entry(ui, t("Save All"), "Ctrl+S") {
                            self.save(ed, true);
                        }
                        if let Some(all) = &self.projects {
                            ui.separator();
                            for p in crate::host::projects(all) {
                                let name = p.file_name().unwrap_or_default().to_string_lossy();
                                if ui.radio(p == ed.project.root, name).clicked() && p != ed.project.root {
                                    self.next_project = Some(p);
                                }
                            }
                            if entry(ui, t("New Project"), "") {
                                match crate::host::new_project(all) {
                                    Ok(p) => self.next_project = Some(p),
                                    Err(e) => ed.log(Level::Error, &e),
                                }
                            }
                        }
                        ui.separator();
                        for (label, kind) in [(k("New Scene"), "scene"), (k("New Circuit"), "circuit"), (k("New Shader Circuit"), "shader"), (k("New Rust File"), "rs"), (k("New Swift File"), "swift")] {
                            if entry(ui, t(label), "") {
                                self.new_file(ed, kind, None);
                            }
                        }
                        ui.separator();
                        if entry(ui, t("Export..."), "") {
                            self.open_export();
                        }
                        if entry(ui, t("Quit"), "") {
                            self.request_quit(ed);
                        }
                    }
                    "Help" => {
                        #[cfg(feature = "docs")]
                        if entry(ui, t("Documentation"), "F1")
                            && let Err(e) = crate::help::open()
                        {
                            ed.log(Level::Error, &e);
                        }
                        if entry(ui, t("Licenses"), "") {
                            self.about = Some(wrap(&crate::licenses(), 80));
                        }
                    }
                    "Edit" => {
                        let (u, r) = ed.history();
                        let (u, r) = (u.last().map(|s| tf("Undo {what}", &[("what", s)])), r.last().map(|s| tf("Redo {what}", &[("what", s)])));
                        ui.add_enabled_ui(u.is_some(), |ui| entry(ui, u.as_deref().unwrap_or(t("Undo")), "Ctrl+Z").then(|| ed.undo()));
                        ui.add_enabled_ui(r.is_some(), |ui| entry(ui, r.as_deref().unwrap_or(t("Redo")), "Ctrl+Shift+Z").then(|| ed.redo()));
                        ui.separator();
                        ui.add_enabled_ui(!ed.selection.is_empty(), |ui| {
                            if entry(ui, t("Duplicate"), "Ctrl+D") {
                                ed.duplicate();
                            }
                            if entry(ui, t("Delete"), "Del") {
                                ed.delete_selection();
                            }
                        });
                    }
                    _ => {
                        ui.checkbox(&mut self.show_nav, t("Navigator"));
                        ui.checkbox(&mut self.show_inspector, t("Inspector"));
                        ui.checkbox(&mut self.show_debug, t("Console"));
                        ui.separator();
                        ui.checkbox(&mut self.viewport.grid, t("Grid"));
                        ui.checkbox(&mut self.viewport.colliders, t("Colliders of the Selection"));
                        ui.checkbox(&mut self.viewport.game_view, t("Look Through the Game's Camera While Playing"));
                        ui.separator();
                        ui.checkbox(&mut self.lsp.wanted, t("Code Assistance")).changed().then(|| save_setting("assistance", &self.lsp.wanted.to_string()));
                        let mut dark = ui.visuals().dark_mode;
                        if ui.checkbox(&mut dark, t("Dark Mode")).changed() {
                            ui.ctx().set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
                            save_setting("dark", if dark { "true" } else { "false" });
                        }
                        ui.menu_button(t("Language"), |ui| {
                            for l in current().list() {
                                if ui.radio(l.code == current().current(), &l.name).clicked() {
                                    set(&l.code);
                                    save_setting("language", &l.code);
                                }
                            }
                        });
                    }
                };
            });
        }
    }

    pub fn request_quit(&mut self, ed: &Editor) {
        if self.unsaved(ed) { self.confirm_quit = true } else { self.quit = true }
    }

    /// Opens it, or if it is for a certain folder, asks for its name in the list.
    fn new_file(&mut self, ed: &mut Editor, kind: &str, folder: Option<&str>) {
        let root = ed.project.root.clone();
        let (dir, stem, text) = match kind {
            "scene" => ("assets/scenes", "scene", "dumbscene 1\n@1\nName value=\"Camera\"\nTransform position=0,2,8\nCamera\n@2\nName value=\"Sun\"\nTransform rotation=-0.45,0.25,0.13,0.85\nLight\n"),
            "circuit" => ("assets/circuits", "circuit", "dumbcircuit 1\nchip 1 event.start 0,0\n"),
            "shader" => ("assets/shaders", "shader", "dumbcircuit 1\nchip 1 surface.color 0,0\nchip 2 surface.output 260,0\nwire 1.color 2.color\n"),
            "rs" => ("code/src", "module", "use dumb_engine::*;\n"),
            _ => ("swift", "File", "// Compiled together with the other files in this folder.\n"),
        };
        if kind == "swift" && ed.project.swift_sources().is_empty() {
            match ed.project.add_swift() {
                Ok(_) => {
                    ed.files_version += 1;
                    self.follow_files(ed);
                    ed.log(Level::Info, t("Added swift/Game.swift; restart the editor once so that it is watched for changes"));
                    self.open(ed, "swift/Game.swift");
                }
                Err(e) => ed.log(Level::Error, &e),
            }
            return;
        }
        let path = free_path(&root, &format!("{}/{stem}.{kind}", folder.unwrap_or(dir)));
        if let Err(e) = write_file(&root.join(&path), text) {
            return ed.log(Level::Error, &e);
        }
        if kind == "rs" {
            ed.log(Level::Info, &how_to_use(&root, &path));
        }
        ed.files_version += 1;
        if folder.is_some() { self.rename_path(&path, true) } else { self.open(ed, &path) }
    }

    // ---- navigator -----------------------------------------------------------------------------

    fn navigator(&mut self, ui: &mut Ui, ed: &mut Editor) {
        let p = palette(ui.ctx());
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            for (n, i, tip) in [(Nav::Scene, "cube", k("Scene")), (Nav::Files, "folder", k("Files")), (Nav::Changes, "branch", k("Changes")), (Nav::Issues, "warning", k("Issues"))] {
                let resp = icon_button(ui, i, self.nav == n, t(tip));
                if n == Nav::Changes && self.git.count() > 0 {
                    ui.painter().circle_filled(resp.rect.right_top() + evec2(-6.0, 5.0), 2.6, p.accent);
                }
                if resp.clicked() {
                    self.nav = n;
                }
            }
        });
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, p.line));
        ui.add_space(4.0);
        if matches!(self.nav, Nav::Scene | Nav::Files) {
            egui::Panel::bottom("nav filter").frame(Frame::new().inner_margin(Margin::symmetric(8, 7))).show_separator_line(false).show(ui, |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.tree_filter).hint_text(t("Filter")).desired_width(f32::INFINITY));
            });
        }
        match self.nav {
            Nav::Scene => self.hierarchy(ui, ed, &p),
            Nav::Files => self.file_tree(ui, ed, &p),
            Nav::Changes => {
                if let Some(f) = self.git.ui(ui, ed, &p) {
                    self.open(ed, &f);
                }
            }
            Nav::Issues => self.issue_list(ui, ed, &p),
        }
    }

    fn rebuild_rows(&mut self, ed: &Editor) {
        let w = &ed.app.world;
        let key = (w.structure_version(), self.rows_key.1, self.collapsed.len());
        if key == self.rows_key && !w.changed_since::<Parent>(self.rows_key.1) {
            return;
        }
        self.rows_key = (key.0, w.version(), key.2);
        let mut kids: HashMap<Entity, Vec<Entity>> = HashMap::new();
        let mut all = w.entities();
        all.sort_by_key(|e| e.index);
        for &e in &all {
            let parent = w.get::<Parent>(e).map(|p| p.entity).filter(|p| w.contains(*p)).unwrap_or(Entity::NONE);
            kids.entry(parent).or_default().push(e);
        }
        self.rows.clear();
        let mut stack: Vec<(Entity, u16)> = kids.get(&Entity::NONE).into_iter().flatten().rev().map(|e| (*e, 0)).collect();
        while let Some((e, depth)) = stack.pop() {
            let c = kids.get(&e);
            self.rows.push(Row { e, depth, children: c.is_some() });
            if !self.collapsed.contains(&e) && depth < 200 {
                stack.extend(c.into_iter().flatten().rev().map(|e| (*e, depth + 1)));
            }
        }
    }

    fn hierarchy(&mut self, ui: &mut Ui, ed: &mut Editor, p: &Palette) {
        self.rebuild_rows(ed);
        let q = self.tree_filter.clone();
        let rows: Vec<Row> = if q.is_empty() { std::mem::take(&mut self.rows) } else { self.rows.iter().filter(|r| fuzzy(&q, ed.app.world.name(r.e)).is_some()).cloned().collect() };
        let area = ui.available_rect_before_wrap();
        ui.spacing_mut().item_spacing.y = 0.0;
        let to = self.renaming.as_ref().filter(|_| self.reveal).and_then(|n| rows.iter().position(|r| r.e == n.0));
        self.reveal &= to.is_none();
        scroll_to_row(egui::ScrollArea::vertical().auto_shrink(false), to, area.height()).show_rows(ui, 24.0, rows.len(), |ui, range| {
            for row in &rows[range] {
                self.entity_row(ui, ed, row, p);
            }
        });
        // The space below the rows: click to deselect, drop to move to the top level.
        let used = rows.len() as f32 * 24.0;
        if used < area.height() {
            let free = Rect::from_min_max(pos2(area.left(), area.top() + used), area.max);
            let resp = ui.interact(free, ui.scope_id().with("empty"), Sense::click());
            if resp.clicked() {
                ed.selection.clear();
            }
            if let Some(e) = resp.dnd_release_payload::<Entity>() {
                ed.reparent(*e, None);
            }
            context_menu(&resp, |ui| {
                if menu_entry(ui, "plus", t("Add Entity..."), "Ctrl+Shift+L") {
                    self.ask(Ask::AddEntity);
                }
            });
        }
        if q.is_empty() {
            self.rows = rows;
        }
    }

    fn entity_row(&mut self, ui: &mut Ui, ed: &mut Editor, row: &Row, p: &Palette) {
        let e = row.e;
        if !ed.app.world.contains(e) {
            return;
        }
        let (r, resp) = ui.allocate_exact_size(evec2(ui.available_width(), 24.0), Sense::click_and_drag());
        let selected = ed.selection.contains(&e);
        let generated = ed.app.world.has::<Generated>(e);
        let body = r.shrink2(evec2(6.0, 0.5));
        if selected {
            ui.painter().rect_filled(body, 7.0, p.select);
        } else if resp.hovered() {
            ui.painter().rect_filled(body, 7.0, p.card);
        }
        let x = body.left() + 6.0 + row.depth.min(12) as f32 * 14.0;
        if row.children {
            let c = Rect::from_center_size(pos2(x + 5.0, r.center().y), evec2(11.0, 11.0));
            let closed = self.collapsed.contains(&e);
            icon(ui.painter(), c, if closed { "chevron" } else { "chevron_down" }, p.dim);
            if ui.interact(c.expand(4.0), resp.id.with("open"), Sense::click()).clicked() && !self.collapsed.remove(&e) {
                self.collapsed.insert(e);
            }
        }
        let (name, color) = entity_icon(&ed.app.world, e, p);
        icon(ui.painter(), Rect::from_center_size(pos2(x + 21.0, r.center().y), evec2(14.0, 14.0)), name, color);
        let at = Rect::from_min_max(pos2(x + 33.0, r.top()), pos2(body.right() - 4.0, r.bottom()));
        if let Some((_, text)) = self.renaming.as_mut().filter(|n| n.0 == e) {
            let all = text.chars().count();
            if let Some(take) = name_field(ui, at, text, all) {
                let (e, text) = self.renaming.take().unwrap();
                if take && !text.trim().is_empty() && text != ed.app.world.name(e) {
                    ed.change(t("Rename"), None, |ed| {
                        let value = ed.app.world.intern(text.trim());
                        ed.app.world.insert(e, Name { value });
                    });
                }
            }
        } else {
            let label = match ed.app.world.name(e) {
                "" => tf("Entity {n}", &[("n", &e.index)]),
                n => n.to_string(),
            };
            let color = if generated { p.dim } else { p.text };
            ui.painter_at(at).text(at.left_center(), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(12.5), color);
        }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, ed.app.world.name(e)));
        if resp.clicked() {
            ed.select(Some(e), ui.input(|i| i.modifiers.command || i.modifiers.shift));
        }
        if resp.double_clicked() {
            self.rename_entity(ed, e, false);
        }
        resp.dnd_set_drag_payload(e);
        if resp.dnd_hover_payload::<Entity>().is_some() || resp.dnd_hover_payload::<String>().is_some_and(|p| p.ends_with(".scene")) {
            ui.painter().rect_stroke(body, 7.0, Stroke::new(1.5, p.accent), egui::StrokeKind::Inside);
        }
        if let Some(d) = resp.dnd_release_payload::<Entity>() {
            ed.reparent(*d, Some(e));
        }
        if let Some(d) = resp.dnd_release_payload::<String>().filter(|p| p.ends_with(".scene")) {
            ed.place_scene(&d, Some(e), Vec3::ZERO);
        }
        if resp.secondary_clicked() && !selected {
            ed.selection = vec![e];
        }
        context_menu(&resp, |ui| self.entity_menu(ui, ed, e, false));
    }

    /// `in_scene` if it was asked for by pointing at the scene rather than the list.
    fn entity_menu(&mut self, ui: &mut Ui, ed: &mut Editor, e: Entity, in_scene: bool) {
        let w = &ed.app.world;
        let generated = w.has::<Generated>(e);
        let placed = w.get::<SceneInstance>(e).map(|s| s.scene.0).filter(|s| *s != Str::EMPTY).map(|s| w.str(s).to_string());
        if menu_entry(ui, "pencil", t("Rename"), "F2") {
            self.rename_entity(ed, e, in_scene);
        }
        if menu_entry(ui, "copy", t("Duplicate"), "Ctrl+D") {
            ed.duplicate();
        }
        ui.separator();
        if menu_entry(ui, "plus", t("Add Child"), "") {
            ed.spawn("Entity", Some(e), Vec3::ZERO, |_, _| {});
        }
        if in_scene {
            self.add_here(ui);
        }
        if menu_entry(ui, "scene", t("Place Scene..."), "") {
            self.ask(Ask::PlaceScene(Some(e)));
        }
        ui.separator();
        if menu_entry(ui, "prefab", t("Save Branch as Scene"), "")
            && let Err(m) = ed.save_branch(e)
        {
            ed.log(Level::Error, &m);
        }
        if let Some(scene) = placed {
            if menu_entry(ui, "folder", t("Open Scene"), "") {
                ed.open_next = Some(format!("assets/{scene}"));
            }
            if !generated && menu_line(ui, "cube", t("Make Local"), "").on_hover_text(t("Turn its contents into ordinary entities of this scene")).clicked() {
                ed.make_local(e);
            }
        }
        ui.separator();
        if menu_entry(ui, "trash", t("Delete"), "Del") {
            ed.delete_selection();
        }
    }

    /// Adds something where the scene was clicked.
    fn add_here(&mut self, ui: &mut Ui) {
        if menu_entry(ui, "plus", t("Add Entity..."), "") {
            let at = self.clicked_at;
            self.ask(Ask::AddEntity);
            self.add_at = at;
        }
    }

    /// For what was clicked in the scene, which is selected by now, or for the empty space there.
    pub fn scene_menu(&mut self, ui: &mut Ui, ed: &mut Editor) {
        match ed.selection.first() {
            Some(&e) => self.entity_menu(ui, ed, e, true),
            None => self.add_here(ui),
        }
    }

    /// With `reveal`, scrolls to it in the list. Not needed when that is where the user is looking.
    fn rename_entity(&mut self, ed: &Editor, e: Entity, reveal: bool) {
        self.renaming = Some((e, ed.app.world.name(e).to_string()));
        (self.renaming_file, self.reveal, self.nav, self.show_nav) = (None, reveal, Nav::Scene, true);
        if reveal {
            self.tree_filter.clear();
            let mut up = e;
            while let Some(p) = ed.app.world.get::<Parent>(up) {
                up = p.entity;
                self.collapsed.remove(&up);
            }
        }
    }
    fn rename_path(&mut self, path: &str, reveal: bool) {
        self.renaming_file = Some((path.into(), path.rsplit('/').next().unwrap_or(path).into()));
        (self.renaming, self.reveal, self.nav, self.show_nav) = (None, reveal, Nav::Files, true);
        self.picked = Some(path.into());
        if reveal {
            self.tree_filter.clear();
            self.closed_folders.retain(|f| f == path || !is_in(path, f));
        }
    }
    /// Whether the list has a name to type, or the finder is open.
    pub fn wants_panel(&self) -> bool {
        self.renaming.is_some() || self.finder.is_some()
    }

    /// Moves a file inside `assets/`, and what is open with it.
    fn move_file(&mut self, ed: &mut Editor, from: &str, folder: &str) {
        match ed.move_file(from, folder) {
            Ok(to) => self.follow_moved(ed, &format!("assets/{from}"), &format!("assets/{to}")),
            Err(e) => ed.log(Level::Error, &e),
        }
    }
    fn rename_file(&mut self, ed: &mut Editor, path: &str, name: &str) {
        match ed.rename_file(path, name) {
            Ok((from, to)) => self.follow_moved(ed, &from, &to),
            Err(e) => {
                ed.log(Level::Error, &e);
                self.show_debug = true;
            }
        }
    }
    /// Open documents and the list stay with files that moved. Folders end with a slash.
    fn follow_moved(&mut self, ed: &Editor, from: &str, to: &str) {
        for d in &mut self.docs {
            match d {
                Doc::Code(d) => {
                    d.path = moved(&d.path, from, to).unwrap_or(std::mem::take(&mut d.path));
                    d.changed_on_disk(&ed.project.root);
                }
                Doc::Circuit(d) => {
                    if let (Some(from), Some(to)) = (from.strip_prefix("assets/"), to.strip_prefix("assets/")) {
                        d.follow(from, to);
                    }
                }
                _ => {}
            }
        }
        if let Some(new) = self.circuit.as_ref().and_then(|c| moved(c, from, to)) {
            self.circuit = Some(new);
        }
        let (a, b) = (from.trim_end_matches('/'), to.trim_end_matches('/'));
        let folders = std::mem::take(&mut self.closed_folders);
        self.closed_folders = folders.into_iter().map(|f| if f == a { b.into() } else { moved(&f, from, to).unwrap_or(f) }).collect();
        self.picked = Some(b.into());
    }
    fn delete_file(&mut self, ed: &mut Editor, path: &str) {
        if let Err(e) = ed.delete_file(path) {
            self.show_debug = true;
            return ed.log(Level::Error, &e);
        }
        let current = self.docs[self.tab].path().to_string();
        self.docs.retain(|d| d.path().is_empty() || !is_in(d.path(), path));
        self.tab = match current.as_str() {
            "" => self.tab.min(self.docs.len() - 1),
            c => self.docs.iter().position(|d| d.path() == c).unwrap_or(0),
        };
        self.picked = None;
    }

    /// What can be made in a folder.
    fn new_menu(&mut self, ui: &mut Ui, ed: &mut Editor, folder: &str) {
        if menu_entry(ui, "folder", t("New Folder"), "") {
            match ed.new_folder(folder) {
                Ok(p) => self.rename_path(&p, true),
                Err(e) => ed.log(Level::Error, &e),
            }
        }
        if is_in(folder, "assets") {
            for (label, icon, kind) in [(k("New Scene"), "scene", "scene"), (k("New Circuit"), "circuit", "circuit"), (k("New Shader Circuit"), "circuit", "shader")] {
                if menu_entry(ui, icon, t(label), "") {
                    self.new_file(ed, kind, Some(folder));
                }
            }
        }
        if is_in(folder, "code/src") && menu_entry(ui, "code", t("New Rust File"), "") {
            self.new_file(ed, "rs", Some(folder));
        }
        if is_in(folder, "swift") && menu_entry(ui, "code", t("New Swift File"), "") {
            self.new_file(ed, "swift", Some(folder));
        }
    }

    fn path_menu(&mut self, ui: &mut Ui, ed: &mut Editor, path: &str, folder: bool) {
        let asset = path.strip_prefix("assets/");
        if folder {
            self.new_menu(ui, ed, path);
        } else {
            if can_open(path) && menu_entry(ui, "file", t("Open"), "") {
                self.open(ed, path);
            }
            if let Some(a) = asset {
                if menu_entry(ui, "plus", t("Add to Scene"), "") {
                    add_asset(ed, a, self.viewport.camera.target);
                }
                if a.ends_with(".scene") && menu_line(ui, "prefab", t("New Inherited Scene"), "").on_hover_text(t("Starts out as this scene and follows its changes")).clicked() {
                    match ed.inherit_scene(a) {
                        Ok(p) => ed.open_next = Some(format!("assets/{p}")),
                        Err(e) => ed.log(Level::Error, &e),
                    }
                }
            }
        }
        // There is no clipboard in the headset.
        if !self.immersive && menu_entry(ui, "text", t("Copy Path"), "") {
            ui.ctx().copy_text(asset.unwrap_or(path).into());
        }
        if is_fixed(path) {
            return;
        }
        ui.separator();
        if menu_entry(ui, "pencil", t("Rename"), "F2") {
            self.rename_path(path, false);
        }
        if asset.is_some() && !folder && menu_entry(ui, "copy", t("Duplicate"), "") {
            match ed.duplicate_file(path) {
                Ok(p) => self.rename_path(&p, true),
                Err(e) => ed.log(Level::Error, &e),
            }
        }
        if menu_entry(ui, "trash", t("Delete..."), "") {
            self.confirm_delete = Some((path.into(), ed.used_by(path)));
        }
    }

    fn file_tree(&mut self, ui: &mut Ui, ed: &mut Editor, p: &Palette) {
        let q = self.tree_filter.clone();
        // (path, name, depth, folder)
        let mut rows: Vec<(String, String, usize, bool)> = vec![];
        let mut open: Vec<&str> = vec![];
        for f in &self.files {
            if !q.is_empty() {
                if !f.ends_with('/') && fuzzy(&q, f).is_some() {
                    rows.push((f.clone(), f.clone(), 0, false));
                }
                continue;
            }
            let parts: Vec<&str> = f.split('/').collect();
            let dirs = &parts[..parts.len() - 1];
            let same = open.iter().zip(dirs).take_while(|(a, b)| a == b).count();
            open.truncate(same);
            let hidden = |n: usize| (1..=n).any(|k| self.closed_folders.contains(&dirs[..k].join("/")));
            for d in same..dirs.len() {
                open.push(dirs[d]);
                if !hidden(d) {
                    rows.push((dirs[..=d].join("/"), dirs[d].into(), d, true));
                }
            }
            if !hidden(dirs.len()) && !f.ends_with('/') {
                rows.push((f.clone(), parts[parts.len() - 1].into(), dirs.len(), false));
            }
        }
        // Folders before files on the top level reads better with only a few files there.
        rows.sort_by_key(|r| r.2 == 0 && !r.3 && q.is_empty());
        let mut dropped = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let area = ui.available_rect_before_wrap();
        let to = self.renaming_file.as_ref().filter(|_| self.reveal).and_then(|n| rows.iter().position(|r| r.0 == n.0));
        self.reveal &= to.is_none();
        scroll_to_row(egui::ScrollArea::vertical().auto_shrink(false), to, area.height()).show_rows(ui, 24.0, rows.len(), |ui, range| {
            for (path, name, depth, folder) in &rows[range] {
                let (r, resp) = ui.allocate_exact_size(evec2(ui.available_width(), 24.0), Sense::click_and_drag());
                let body = r.shrink2(evec2(6.0, 0.5));
                let current = !folder && (self.docs.get(self.tab).is_some_and(|d| d.path() == path) || path.strip_prefix("assets/") == Some(&ed.scene) && self.tab == 0);
                if current {
                    ui.painter().rect_filled(body, 7.0, p.select);
                } else if resp.hovered() {
                    ui.painter().rect_filled(body, 7.0, p.card);
                }
                if !current && self.picked.as_ref() == Some(path) {
                    ui.painter().rect_filled(body, 7.0, p.field);
                }
                let x = body.left() + 6.0 + *depth as f32 * 14.0;
                if *folder {
                    let c = if self.closed_folders.contains(path) { "chevron" } else { "chevron_down" };
                    icon(ui.painter(), Rect::from_center_size(pos2(x + 5.0, r.center().y), evec2(11.0, 11.0)), c, p.dim);
                }
                let (i, c) = if *folder { ("folder", p.accent) } else { file_icon(path, p) };
                icon(ui.painter(), Rect::from_center_size(pos2(x + 21.0, r.center().y), evec2(14.0, 14.0)), i, c);
                if let Some((_, text)) = self.renaming_file.as_mut().filter(|n| n.0 == *path) {
                    let at = Rect::from_min_max(pos2(x + 29.0, r.top()), pos2(body.right() - 4.0, r.bottom()));
                    // The ending stays, so typing replaces only what is before it.
                    let stem = text.rfind('.').filter(|i| *i > 0 && !folder).unwrap_or(text.len());
                    let stem = text[..stem].chars().count();
                    if let Some(take) = name_field(ui, at, text, stem) {
                        let (path, text) = self.renaming_file.take().unwrap();
                        if take && !text.trim().is_empty() {
                            self.rename_file(ed, &path, &text);
                        }
                    }
                    continue;
                }
                let changed = self.git.change(path).filter(|_| !folder).map(|k| mark(k, p));
                let wide = body.with_max_x(body.right() - if changed.is_some() { 20.0 } else { 0.0 });
                ui.painter_at(wide).text(pos2(x + 33.0, r.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(12.5), p.text);
                if let Some((letter, color)) = changed {
                    ui.painter().text(body.right_center() - evec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, letter, egui::FontId::proportional(12.0), color);
                }
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if resp.clicked() {
                    self.picked = Some(path.clone());
                    if !folder {
                        self.open(ed, path);
                    } else if !self.closed_folders.remove(path) {
                        self.closed_folders.insert(path.clone());
                    }
                }
                // Files can be dropped on the folders they are not in already.
                if let Some(to) = path.strip_prefix("assets").filter(|to| *folder && (to.is_empty() || to.starts_with('/'))) {
                    let to = to.trim_start_matches('/');
                    let fits = |f: &String| f.rsplit_once('/').map_or("", |f| f.0) != to;
                    if resp.dnd_hover_payload::<String>().is_some_and(|f| fits(&f)) {
                        ui.painter().rect_stroke(body, 7.0, Stroke::new(1.5, p.accent), egui::StrokeKind::Inside);
                    }
                    if let Some(f) = resp.dnd_release_payload::<String>().filter(|f| fits(f)) {
                        dropped = Some((f, to.to_string()));
                    }
                }
                if let Some(a) = path.strip_prefix("assets/").filter(|_| !folder) {
                    resp.dnd_set_drag_payload(a.to_string());
                }
                if resp.secondary_clicked() {
                    self.picked = Some(path.clone());
                }
                context_menu(&resp, |ui| self.path_menu(ui, ed, path, *folder));
            }
        });
        // The space below the rows.
        let used = rows.len() as f32 * 24.0;
        if used < area.height() {
            let free = Rect::from_min_max(pos2(area.left(), area.top() + used), area.max);
            let resp = ui.interact(free, ui.scope_id().with("empty"), Sense::click());
            if resp.clicked() {
                self.picked = None;
            }
            context_menu(&resp, |ui| {
                self.new_menu(ui, ed, "assets");
                for (label, kind) in [(k("New Rust File"), "rs"), (k("New Swift File"), "swift")] {
                    if menu_entry(ui, "code", t(label), "") {
                        self.new_file(ed, kind, None);
                    }
                }
            });
        }
        if let Some((from, to)) = dropped {
            self.move_file(ed, &from, &to);
        }
    }

    fn issue_list(&mut self, ui: &mut Ui, ed: &mut Editor, p: &Palette) {
        if self.issues.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.label(RichText::new(t("No issues")).color(p.dim)));
            return;
        }
        let issues = self.issues.clone();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for i in &issues {
                let r = Frame::new().fill(p.card).corner_radius(9).inner_margin(8).outer_margin(Margin::symmetric(8, 2)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&i.message).color(if i.error { p.red } else { p.yellow }));
                    ui.label(RichText::new(format!("{}:{}", i.file, i.line)).small().color(p.dim));
                });
                if r.response.interact(Sense::click()).clicked() {
                    self.open_at(ed, &i.file, i.line);
                }
            }
        });
    }

    // ---- documents -----------------------------------------------------------------------------

    fn center(&mut self, ui: &mut Ui, ed: &mut Editor, r: &Renderer, texture: Option<egui::TextureId>) {
        let p = palette(ui.ctx());
        self.tab = self.tab.min(self.docs.len() - 1);
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::Panel::top("tabs").frame(Frame::new().inner_margin(Margin { left: 6, right: 6, top: 5, bottom: 4 })).show_separator_line(false).show(ui, |ui| self.tabs(ui, ed, &p));
        let body = ui.available_rect_before_wrap();
        ui.painter().hline(body.x_range(), body.top(), Stroke::new(1.0, p.line));
        let mut tab = std::mem::replace(&mut self.docs[self.tab], Doc::Scene);
        match &mut tab {
            Doc::Scene if self.immersive => self.immersive_home(ui, ed, &p),
            Doc::Scene => {
                // Inset, so that the picture does not paint over the card's rounded corners.
                let view = Frame::new().inner_margin(Margin { left: 4, right: 4, top: 4, bottom: 4 }).show(ui, |ui| self.viewport.ui(ui, ed, r, texture)).inner;
                if let Some((resp, clicked)) = view {
                    self.clicked_at = clicked.or(self.clicked_at);
                    context_menu(&resp, |ui| self.scene_menu(ui, ed));
                }
                self.viewport_bar(ui, ed, &p);
            }
            Doc::Code(d) => d.ui(ui, &self.issues, &mut self.lsp),
            Doc::Diff(d) => d.ui(ui),
            Doc::Circuit(_) if self.immersive => self.board_page(ui, &p),
            Doc::Circuit(d) => {
                if let Some(ask) = d.ui(ui, ed) {
                    self.ask(ask);
                }
            }
            Doc::Export => {
                if let Some(file) = self.export.ui(ui, ed) {
                    self.docs[self.tab] = tab;
                    self.open(ed, file);
                    return;
                }
            }
        }
        self.docs[self.tab] = tab;
    }

    fn tabs(&mut self, ui: &mut Ui, ed: &mut Editor, p: &Palette) {
        let (mut close, mut others) = (None, None);
        egui::ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
            ui.horizontal(|ui | {
                ui.spacing_mut().item_spacing.x = 3.0;
                for i in 0..self.docs.len() {
                    let (name, ic) = match &self.docs[i] {
                        Doc::Scene => (ed.scene.rsplit('/').next().unwrap_or("").to_string(), ("scene", p.accent)),
                        Doc::Export => (t("Export").into(), ("export", p.accent)),
                        Doc::Diff(d) => (d.name.clone(), ("branch", p.accent)),
                        d => (d.path().rsplit('/').next().unwrap_or("").to_string(), file_icon(d.path(), p)),
                    };
                    let font = egui::FontId::proportional(12.0);
                    let g = ui.painter().layout_no_wrap(name.clone(), font, if i == self.tab { p.text } else { p.dim });
                    let (r, resp) = ui.allocate_exact_size(evec2(g.size().x + 52.0, 25.0), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, i == self.tab, &name));
                    if i == self.tab {
                        ui.painter().rect_filled(r, 8.0, p.field);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(r, 8.0, p.card);
                    }
                    icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 15.0, r.center().y), evec2(13.0, 13.0)), ic.0, ic.1);
                    ui.painter().galley(pos2(r.left() + 27.0, r.center().y - g.size().y * 0.5), g, p.text);
                    let x = Rect::from_center_size(pos2(r.right() - 13.0, r.center().y), evec2(12.0, 12.0));
                    let on_x = i > 0 && ui.interact(x.expand(3.0), resp.id.with("close"), Sense::click()).clicked();
                    if self.docs[i].dirty(ed) && !resp.hovered() {
                        icon(ui.painter(), x, "dot", p.dim);
                    } else if i > 0 && (resp.hovered() || i == self.tab) {
                        icon(ui.painter(), x, "close", p.dim);
                    }
                    if on_x || i > 0 && resp.middle_clicked() {
                        close = Some(i);
                    } else if resp.clicked() {
                        self.tab = i;
                    }
                    context_menu(&resp, |ui| {
                        let path = match &self.docs[i] {
                            Doc::Scene => format!("assets/{}", ed.scene),
                            d => d.path().to_string(),
                        };
                        if !path.is_empty() && !is_fixed(&path) && menu_entry(ui, "pencil", t("Rename"), "") {
                            self.rename_path(&path, true);
                        }
                        if i > 0 && menu_entry(ui, "close", t("Close"), if i == self.tab { "Ctrl+W" } else { "" }) {
                            close = Some(i);
                        }
                        if self.docs.len() > 1 + (i > 0) as usize && menu_entry(ui, "close", t("Close Others"), "") {
                            others = Some(i);
                        }
                    });
                }
            });
        });
        if let Some(i) = close {
            self.close(ed, i);
        }
        if let Some(keep) = others {
            // The scene is always there, and what is not saved stays.
            let mut n = 0;
            let mut kept = 0;
            self.tab = 0;
            self.docs.retain(|d| {
                let stays = n == 0 || n == keep || d.dirty(ed);
                if n == keep {
                    self.tab = kept;
                }
                (n, kept) = (n + 1, kept + stays as usize);
                stays
            });
        }
    }

    fn close(&mut self, ed: &Editor, i: usize) {
        if self.docs[i].dirty(ed) {
            self.confirm_close = Some(i);
        } else {
            self.docs.remove(i);
            self.tab = self.tab.min(self.docs.len() - 1);
        }
    }

    /// Tools floating over the viewport.
    fn viewport_bar(&mut self, ui: &mut Ui, ed: &mut Editor, p: &Palette) {
        let v = &mut self.viewport;
        let at = v.rect.left_top() + evec2(10.0, 10.0);
        egui::Area::new(ui.scope_id().with("tools")).fixed_pos(at).order(egui::Order::Middle).fade_in(false).constrain_to(v.rect).show(ui.ctx(), |ui| {
            Frame::new().fill(p.panel).stroke(Stroke::new(1.0, p.line)).corner_radius(11).inner_margin(Margin::symmetric(4, 3)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (tool, i, tip) in [(Tool::Move, "move", k("Move (W)")), (Tool::Rotate, "rotate", k("Rotate (E)")), (Tool::Scale, "scale", k("Scale (R)"))] {
                        if icon_button(ui, i, v.tool == tool, t(tip)).clicked() {
                            v.tool = tool;
                        }
                    }
                    ui.add_space(4.0);
                    ui.toggle_value(&mut v.local, t("Local")).on_hover_text(t("Use the object's own axes"));
                    ui.toggle_value(&mut v.snap, t("Snap")).on_hover_text(t("Move in steps; hold Ctrl to switch briefly"));
                    ui.toggle_value(&mut v.camera.flat, t("2D"));
                    if ed.mode != Mode::Edit {
                        ui.toggle_value(&mut v.game_view, t("Game")).on_hover_text(t("Look through the game's camera and play. Turn off to inspect the running scene."));
                    }
                });
            });
        });
    }

    fn immersive_home(&mut self, ui: &mut Ui, ed: &mut Editor, p: &Palette) {
        let home = |ui: &mut Ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button(t("Undo")).clicked() {
                    ed.undo();
                }
                if ui.button(t("Redo")).clicked() {
                    ed.redo();
                }
                if ui.button(t("Duplicate")).clicked() {
                    ed.duplicate();
                }
                if ui.button(t("Delete")).clicked() {
                    ed.delete_selection();
                }
                if ui.button(t("Save")).clicked() {
                    self.save(ed, true);
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let v = &mut self.viewport;
                for (tool, name) in [(Tool::Move, k("Move")), (Tool::Rotate, k("Rotate")), (Tool::Scale, k("Scale"))] {
                    ui.selectable_value(&mut v.tool, tool, t(name));
                }
                ui.add_space(12.0);
                ui.toggle_value(&mut v.local, t("Local"));
                ui.toggle_value(&mut v.snap, t("Snap"));
            });
            ui.add_space(12.0);
            ui.heading(t("You are inside the scene"));
            ui.add_space(4.0);
            for (what, how) in [
                (k("Select and move"), k("point, then pinch or pull the trigger; or just reach out and grab")),
                (k("Move, rotate or scale along one axis"), k("select, then point at a colored handle and pull it")),
                (k("Push and pull"), k("stick up and down while holding")),
                (k("Right-click"), k("press a stick down, or hold a pinch still")),
                (k("Move or place a file"), k("drag it to another folder, or out into the scene")),
                (k("Resize"), k("hold an object with both hands")),
                (k("Move the world"), k("make a fist or squeeze in empty space")),
                (k("Turn and scale the world"), k("do that with both hands")),
                (k("Undo"), k("A or X, or pinch the middle finger")),
                (k("Bring this panel here"), k("B or Y, or pinch the ring finger")),
            ] {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(t(what)).strong());
                    ui.label(RichText::new(t(how)).color(p.dim));
                });
            }
        };
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| Frame::new().inner_margin(Margin::symmetric(16, 12)).show(ui, home));
    }

    fn inspector(&mut self, ui: &mut Ui, ed: &mut Editor) {
        ui.spacing_mut().item_spacing.y = 5.0;
        if let Some(Doc::Circuit(d)) = self.docs.get_mut(self.tab) {
            d.inspector(ui, ed);
        } else if inspector::ui(ui, ed, &self.files) {
            self.ask(Ask::AddComponent);
        }
        if let Some(f) = ed.open_next.take() {
            self.open(ed, &f);
        }
    }

    // ---- circuits in the headset ---------------------------------------------------------------

    /// Shown on the panel instead of the circuit, which is on the board.
    fn board_page(&mut self, ui: &mut Ui, p: &Palette) {
        Frame::new().inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
            ui.heading(t("The circuit floats beside you"));
            ui.add_space(4.0);
            ui.label(RichText::new(t("Point at it or touch it. Grab it with a fist or by squeezing to move it, and with both hands to resize it.")).color(p.dim));
            ui.add_space(8.0);
            self.bring_board |= ui.button(t("Bring it here")).clicked();
        });
    }

    /// The path of the circuit that belongs on the board: the last one looked at, until it is closed.
    pub fn circuit_on_board(&mut self) -> Option<&str> {
        if let Some(Doc::Circuit(d)) = self.docs.get(self.tab)
            && self.circuit.as_ref() != Some(&d.path)
        {
            self.circuit = Some(d.path.clone());
        }
        if self.board_doc().is_none() {
            self.circuit = None;
        }
        self.board_path()
    }
    pub fn board_path(&self) -> Option<&str> {
        self.circuit.as_deref()
    }
    fn board_doc(&self) -> Option<usize> {
        let path = self.circuit.as_ref()?;
        self.docs.iter().position(|d| matches!(d, Doc::Circuit(c) if c.path == *path))
    }

    /// Whether the panel is about the circuit on the board.
    pub fn looks_at_circuit(&self) -> bool {
        self.board_doc() == Some(self.tab)
    }

    /// The inspector goes back from the chip to the selected entity.
    pub fn leave_circuit(&mut self) {
        if matches!(self.docs.get(self.tab), Some(Doc::Circuit(_))) {
            self.tab = 0;
        }
    }

    pub fn circuit_step(&mut self, redo: bool) {
        if let Some(i) = self.board_doc()
            && let Doc::Circuit(d) = &mut self.docs[i]
        {
            d.step(redo);
        }
    }

    fn finds_chips(&self) -> bool {
        self.finder.as_ref().is_some_and(|f| matches!(f.ask, Ask::AddChip(_)))
    }

    /// The circuit over the scene, which shows through between the chips.
    pub fn board(&mut self, ui: &mut Ui, ed: &mut Editor) {
        let Some(i) = self.board_doc() else { return };
        let p = palette(ui.ctx());
        ui.painter().add(squircle_shape(ui.max_rect().shrink(2.0), 22.0, p.canvas.gamma_multiply(0.35), Stroke::new(1.5, p.line)));
        if ui.input(|i| i.pointer.any_pressed()) {
            self.tab = i; // so the inspector shows its chips
        }
        let mut doc = std::mem::replace(&mut self.docs[i], Doc::Scene);
        let Doc::Circuit(d) = &mut doc else { unreachable!() };
        let mut ask = None;
        let mut save = false;
        Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.horizontal(|ui| {
                group(ui, |ui| {
                    if icon_button(ui, "plus", false, t("Add chip")).clicked() {
                        ask = Some(Ask::AddChip(d.middle()));
                    }
                    if icon_button(ui, "trash", false, t("Delete")).clicked() {
                        d.delete_selected();
                    }
                });
                group(ui, |ui| {
                    if icon_button(ui, "undo", false, t("Undo")).clicked() {
                        d.step(false);
                    }
                    if icon_button(ui, "redo", false, t("Redo")).clicked() {
                        d.step(true);
                    }
                    save = icon_button(ui, "save", d.dirty, t("Save")).clicked();
                });
                ui.label(RichText::new(d.path.rsplit('/').next().unwrap_or("")).size(14.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if group(ui, |ui| icon_button(ui, "close", false, t("Close")).clicked()) {
                        // It stays open on the panel, with its changes.
                        (self.circuit, self.tab) = (None, 0);
                    }
                });
            });
            ask = d.ui(ui, ed).or(ask.take());
            if save && let Err(e) = d.save(ed) {
                ed.log(Level::Error, &e);
            }
        });
        self.docs[i] = doc;
        if let Some(a) = ask {
            self.ask(a);
        }
        if self.finds_chips() {
            self.finder_ui(ui, ed);
        }
    }

    // ---- console and profiler ------------------------------------------------------------------

    pub fn frame_time(&mut self, secs: f32) {
        if self.frame_times.len() == 120 {
            self.frame_times.pop_front();
        }
        self.frame_times.push_back(secs * 1000.0);
    }

    fn debug_area(&mut self, ui: &mut Ui, ed: &mut Editor, r: &Renderer) {
        let p = palette(ui.ctx());
        ui.add_space(5.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            if icon_button(ui, "terminal", !self.debug_profile, t("Console")).clicked() {
                self.debug_profile = false;
            }
            if icon_button(ui, "gauge", self.debug_profile, t("Performance and memory")).clicked() {
                self.debug_profile = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.0);
                if !self.debug_profile {
                    if icon_button(ui, "trash", false, t("Clear")).clicked() {
                        ed.app.world.resource_or_default::<Log>().lines.clear();
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.console_filter).hint_text(t("Filter")).desired_width(140.0));
                }
            });
        });
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, p.line));
        Frame::new().inner_margin(Margin { left: 12, right: 6, top: 5, bottom: 8 }).show(ui, |ui| if self.debug_profile { self.profiler(ui, ed, r, &p) } else { self.console(ui, ed, &p) });
    }

    fn console(&self, ui: &mut Ui, ed: &Editor, p: &Palette) {
        let Some(log) = ed.app.world.resource::<Log>() else { return };
        let q = self.console_filter.to_lowercase();
        let lines: Vec<(Level, &str)> = log.lines.iter().flat_map(|(l, s)| s.lines().map(|s| (*l, s))).filter(|(_, s)| q.is_empty() || s.to_lowercase().contains(&q)).collect();
        ui.spacing_mut().item_spacing.y = 1.0;
        egui::ScrollArea::both().auto_shrink(false).stick_to_bottom(true).show_rows(ui, 16.0, lines.len(), |ui, range| {
            for (l, s) in &lines[range] {
                let c = match l {
                    Level::Info => p.text,
                    Level::Warn => p.yellow,
                    Level::Error => p.red,
                };
                ui.add(egui::Label::new(RichText::new(*s).monospace().size(12.0).color(c)).extend());
            }
        });
    }

    fn profiler(&self, ui: &mut Ui, ed: &Editor, r: &Renderer, p: &Palette) {
        let s = ed.app.world.stats();
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let last = self.frame_times.back().copied().unwrap_or(0.0);
                ui.vertical(|ui| {
                    small_caps(ui, t("FRAME"));
                    ui.label(RichText::new(format!("{last:.2} ms")).size(17.0));
                    let (g, _) = ui.allocate_exact_size(evec2(200.0, 50.0), Sense::hover());
                    let top = self.frame_times.iter().copied().fold(16.7, f32::max);
                    let w = g.width() / 120.0;
                    for (i, t) in self.frame_times.iter().enumerate() {
                        let x = g.left() + i as f32 * w;
                        let bar = Rect::from_min_max(pos2(x, g.bottom() - g.height() * t / top), pos2(x + w - 0.4, g.bottom()));
                        ui.painter().rect_filled(bar, 0.0, if *t > 16.7 { p.yellow } else { p.accent });
                    }
                });
                ui.add_space(20.0);
                let table = |ui: &mut Ui, title: &'static str, rows: &[(&str, String)]| {
                    ui.vertical(|ui| {
                        small_caps(ui, t(title));
                        egui::Grid::new(title).spacing(evec2(14.0, 2.0)).show(ui, |ui| {
                            for (k, v) in rows {
                                ui.label(RichText::new(*k).color(p.dim));
                                ui.label(RichText::new(v).monospace().size(12.0));
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(20.0);
                };
                table(ui, k("MEMORY"), &[
                    (t("Process"), resident().map_or("?".into(), bytes)),
                    (t("Components"), bytes(s.chunk_bytes as u64)),
                    (t("Entities"), s.entities.to_string()),
                    (t("Chunks"), tf("{n} ({shared} shared with undo)", &[("n", &s.chunks), ("shared", &s.shared_chunks)])),
                ]);
                table(ui, k("RENDERER"), &[(t("Instances"), r.stats.instances.to_string()), (t("Draw calls"), r.stats.draws.to_string()), (t("Triangles"), r.stats.triangles.to_string())]);
                let mut s: Vec<_> = ed.app.schedule.timings().map(|(_, n, d)| (n, d)).collect();
                s.sort_by_key(|t| std::cmp::Reverse(t.1));
                let s: Vec<(&str, String)> = s.into_iter().take(5).map(|(n, d)| (n, nice_time(d))).collect();
                table(ui, k("SYSTEMS"), &s);
            });
        });
    }

    // ---- finder and dialogs --------------------------------------------------------------------

    pub fn ask(&mut self, ask: Ask) {
        self.finder = Some(Finder { ask, query: String::new(), at: 0 });
        self.add_at = None;
    }

    fn finder_ui(&mut self, ui: &mut Ui, ed: &mut Editor) {
        let Some(mut f) = self.finder.take() else { return };
        let p = palette(ui.ctx());
        // (what is matched and shown, detail, icon, what it stands for)
        let items: Vec<(String, String, (&str, Color32), String)> = match &f.ask {
            Ask::Open => {
                let files = self.files.iter().filter(|f| !f.ends_with('/')).map(|f| (f.rsplit('/').next().unwrap().to_string(), f.clone(), file_icon(f, &p), f.clone()));
                let ents = ed.app.world.query::<(Entity, &Name)>().iter().map(|(e, n)| (ed.app.world.str(n.value).to_string(), tf("Entity {n}", &[("n", &e.index)]), entity_icon(&ed.app.world, e, &p), format!("entity {}", e.to_bits()))).collect::<Vec<_>>();
                files.chain(ents).collect()
            }
            Ask::AddEntity => ENTITIES.iter().map(|(n, i)| (t(n).to_string(), String::new(), (*i, p.accent), n.to_string())).collect(),
            Ask::PlaceScene(_) => {
                let open = format!("assets/{}", ed.scene);
                let scenes = self.files.iter().filter(|f| f.starts_with("assets/") && f.ends_with(".scene") && **f != open);
                scenes.map(|f| (f.rsplit('/').next().unwrap().trim_end_matches(".scene").to_string(), f.clone(), file_icon(f, &p), f["assets/".len()..].to_string())).collect()
            }
            Ask::AddComponent => {
                let w = &ed.app.world;
                let has = ed.selection.first().map(|e| w.components_of(*e)).unwrap_or_default();
                (0..w.component_count()).filter(|i| !has.contains(i) && !w.info(*i).transient).map(|i| {
                    let n = w.info(i).name;
                    (n.to_string(), w.info(i).fields.iter().map(|f| f.name).collect::<Vec<_>>().join(", "), component_icon(n, &p), n.to_string())
                }).collect()
            }
            Ask::AddChip(_) => match self.docs.get(self.tab) {
                Some(Doc::Circuit(d)) => d.palette(ed).into_iter().map(|id| (id.clone(), String::new(), ("circuit", p.code.property), id)).collect(),
                _ => return,
            },
        };
        let mut found: Vec<(usize, &(String, String, (&str, Color32), String))> = items.iter().filter_map(|i| Some((fuzzy(&f.query, &i.0).or_else(|| fuzzy(&f.query, &i.1).map(|n| n + 50))?, i))).collect();
        if !f.query.is_empty() {
            found.sort_by_key(|x| x.0);
        }
        found.truncate(200);

        let (up, down, enter, esc) = ui.input_mut(|i| {
            (i.consume_key(Modifiers::NONE, K::ArrowUp), i.consume_key(Modifiers::NONE, K::ArrowDown), i.consume_key(Modifiers::NONE, K::Enter), i.consume_key(Modifiers::NONE, K::Escape))
        });
        f.at = (f.at + down as usize).saturating_sub(up as usize).min(found.len().saturating_sub(1));
        let mut chosen = enter.then(|| found.get(f.at).map(|x| x.1.clone())).flatten();
        let mut keep = !esc && !enter;
        let screen = ui.ctx().content_rect();
        let width = 520f32.min(screen.width() - 40.0);
        let frame = card(&p).shadow(egui::Shadow { offset: [0, 10], blur: 40, spread: 0, color: Color32::from_black_alpha(130) }).corner_radius(18).inner_margin(8);
        let area = egui::Area::new(egui::Id::unique("finder")).order(egui::Order::Foreground).fixed_pos(pos2(screen.center().x - width * 0.5, screen.top() + screen.height() * 0.16));
        let r = area.show(ui.ctx(), |ui| {
            frame.show(ui, |ui| {
                ui.set_width(width);
                let hint = match f.ask {
                    Ask::Open => k("Open quickly"),
                    Ask::AddEntity => k("Add entity"),
                    Ask::PlaceScene(_) => k("Place scene"),
                    Ask::AddComponent => k("Add component"),
                    Ask::AddChip(_) => k("Add chip"),
                };
                let e = ui.add(egui::TextEdit::singleline(&mut f.query).hint_text(t(hint)).font(egui::FontId::proportional(18.0)).frame(Frame::new().inner_margin(8)).desired_width(f32::INFINITY));
                if e.changed() {
                    f.at = 0;
                }
                e.request_focus();
                ui.spacing_mut().item_spacing.y = 1.0;
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for (i, (_, item)) in found.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(evec2(ui.available_width(), 28.0), Sense::click());
                        if i == f.at {
                            ui.painter().rect_filled(r, 9.0, p.select);
                            if up || down {
                                resp.scroll_to_me(None);
                            }
                        } else if resp.hovered() {
                            ui.painter().rect_filled(r, 9.0, p.card);
                        }
                        icon(ui.painter(), Rect::from_center_size(r.left_center() + evec2(18.0, 0.0), evec2(15.0, 15.0)), item.2.0, item.2.1);
                        let t = ui.painter().text(r.left_center() + evec2(34.0, 0.0), egui::Align2::LEFT_CENTER, &item.0, egui::FontId::proportional(13.0), p.text);
                        ui.painter_at(r.shrink(4.0)).text(t.right_center() + evec2(10.0, 0.0), egui::Align2::LEFT_CENTER, &item.1, egui::FontId::proportional(11.0), p.dim);
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &item.0));
                        if resp.clicked() {
                            chosen = Some((*item).clone());
                        }
                    }
                });
            });
        });
        if ui.input(|i| i.pointer.any_pressed()) && ui.ctx().pointer_latest_pos().is_some_and(|c| !r.response.rect.contains(c)) {
            keep = false;
        }
        match chosen {
            Some(c) => self.found(ed, &f.ask, &c.3),
            None if keep => self.finder = Some(f),
            None => {}
        }
    }

    fn found(&mut self, ed: &mut Editor, ask: &Ask, name: &str) {
        match ask {
            Ask::Open => match name.strip_prefix("entity ").and_then(|i| i.parse().ok()) {
                Some(i) => ed.selection = vec![Entity::from_bits(i)],
                None => self.open(ed, name),
            },
            Ask::AddEntity => {
                let at = self.add_at;
                if name == "Scene" {
                    self.ask(Ask::PlaceScene(None));
                    self.add_at = at;
                    return;
                }
                add_entity(ed, name, at.unwrap_or(if self.immersive { Vec3::ZERO } else { self.viewport.camera.target }));
            }
            Ask::PlaceScene(parent) => {
                let at = if parent.is_some() { Vec3::ZERO } else { self.add_at.unwrap_or(self.viewport.camera.target) };
                ed.place_scene(name, *parent, at);
            }
            Ask::AddComponent => {
                ed.add_component(name);
            }
            Ask::AddChip(at) => {
                if let Some(Doc::Circuit(d)) = self.docs.get_mut(self.tab) {
                    d.add(name, *at);
                }
            }
        }
    }

    fn dialogs(&mut self, ui: &mut Ui, ed: &mut Editor) {
        if let Some(lines) = &self.about {
            let r = egui::Modal::new(egui::Id::unique("about")).show(ui.ctx(), |ui| {
                ui.set_width(640.0);
                ui.heading("Dumb Engine");
                // There are thousands of lines, so only those in view are laid out.
                let h = ui.text_style_height(&egui::TextStyle::Monospace);
                egui::ScrollArea::vertical().max_height(420.0).auto_shrink(false).show_rows(ui, h, lines.len(), |ui, rows| {
                    for l in &lines[rows] {
                        ui.add(egui::Label::new(egui::RichText::new(l).monospace()).extend());
                    }
                });
                ui.add_space(6.0);
                ui.vertical_centered(|ui| ui.button(t("Close")).clicked()).inner
            });
            if r.inner || r.should_close() {
                self.about = None;
            }
        }
        if let Some((path, users)) = &self.confirm_delete {
            let title = tf("Delete {file}?", &[("file", &path.rsplit('/').next().unwrap_or(""))]);
            let done = confirm(ui, &title, t("Delete"), true, |ui| {
                ui.label(tf("It goes to {folder} in the project, where you can get it back.", &[("folder", &TRASH)]));
                if !users.is_empty() {
                    let p = palette(ui.ctx());
                    let more = if users.len() > 4 { ", ..." } else { "" };
                    ui.colored_label(p.yellow, tf("Used by {who}", &[("who", &format!("{}{more}", users[..users.len().min(4)].join(", ")))]));
                }
            });
            if let Some(delete) = done
                && let Some((path, _)) = self.confirm_delete.take()
                && delete
            {
                self.delete_file(ed, &path);
            }
        }
        if self.confirm_close.is_none() && !self.confirm_quit {
            return;
        }
        let what = match self.confirm_close {
            Some(i) => tf("Save the changes to {file}?", &[("file", &self.docs[i].path().rsplit('/').next().unwrap_or(""))]),
            None => t("Save your changes before quitting?").into(),
        };
        let mut done = None;
        egui::Modal::new(egui::Id::unique("confirm")).show(ui.ctx(), |ui| {
            ui.set_width(300.0);
            ui.heading(what);
            ui.label(t("They are lost otherwise."));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button(t("Don't Save")).clicked() {
                    done = Some(Some(false));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let p = palette(ui.ctx());
                    if ui.add(egui::Button::new(RichText::new(t("Save")).color(Color32::WHITE)).fill(p.accent)).clicked() {
                        done = Some(Some(true));
                    }
                    if ui.button(t("Cancel")).clicked() {
                        done = Some(None);
                    }
                });
            });
        });
        if let Some(save) = done {
            let close = self.confirm_close.take();
            let quit = std::mem::take(&mut self.confirm_quit);
            if save == Some(true) {
                self.save(ed, true);
            }
            if save.is_some() {
                if let Some(i) = close {
                    self.docs.remove(i);
                    self.tab = self.tab.min(self.docs.len() - 1);
                }
                // Never quit if saving failed.
                self.quit = quit && (save == Some(false) || !self.unsaved(ed));
            }
        }
    }
}

const ENTITIES: &[(&str, &str)] = &[
    (k("Empty"), "dots"), (k("Cube"), "cube"), (k("Sphere"), "cube"), (k("Capsule"), "cube"), (k("Cylinder"), "cube"), (k("Plane"), "cube"), (k("Physics Cube"), "box"),
    (k("Physics Sphere"), "box"), (k("Scene"), "scene"), (k("Sprite"), "image"), (k("Text"), "text"), (k("Camera"), "camera"), (k("Sun"), "sun"), (k("Point Light"), "bulb"), (k("Trigger"), "box"),
    ("XR Player", "headset"),
    ("HUD", "panel_bottom"), (k("Spatial Panel"), "headset"), (k("Panel"), "panel_bottom"), (k("List"), "panel_bottom"), (k("Label"), "text"), (k("Button"), "panel_bottom"),
    (k("Toggle"), "panel_bottom"), (k("Slider"), "panel_bottom"), (k("Bar"), "panel_bottom"), (k("Text Field"), "text"), (k("Picture"), "image"),
];

/// Adds something to a user interface: to what is selected if that is part of one, else to a canvas. Makes one if
/// there is none.
fn add_ui(ed: &mut Editor, what: &str, at: Vec3) -> Entity {
    let w = &ed.app.world;
    // Not everything can have things in it.
    let holds = |e: Entity| w.has::<UiCanvas>(e) || w.has::<UiStack>(e) || w.get::<UiPanel>(e).is_some_and(|p| p.fill == UiFill::Surface);
    let mut parent = ed.selection.first().copied().filter(|e| w.has::<UiPlace>(*e));
    while let Some(e) = parent.filter(|e| !holds(*e)) {
        parent = w.get::<Parent>(e).map(|p| p.entity);
    }
    let parent = parent.or_else(|| w.query::<Entity>().with::<UiCanvas>().iter().next());
    ed.spawn(what, parent, at, |w, e| {
        let holder = parent.unwrap_or_else(|| {
            let value = w.intern("HUD");
            let entity = w.spawn((Name { value }, Transform::at(at.x, at.y, at.z), UiCanvas::default()));
            w.insert(e, Parent { entity });
            entity
        });
        let column = w.get::<UiStack>(holder).is_some_and(|s| s.flow == UiFlow::Column);
        let mut place = UiBox { x: if column && what != "Toggle" { UiAlign::Fill } else { UiAlign::Center }, ..Default::default() };
        let words = w.intern(what);
        let text = Text { value: words, size: crate::core::UI_TEXT, ..Default::default() };
        let control = UiPanel { fill: UiFill::Control, ..Default::default() };
        match what {
            "Panel" => {
                place.size = vec2(360.0, 260.0);
                w.insert(e, UiPanel::default());
                w.insert(e, UiStack { padding: 20.0, gap: 12.0, ..Default::default() });
            }
            "List" => {
                place.size = vec2(320.0, 240.0);
                w.insert(e, UiStack::default());
                w.insert(e, UiScroll::default());
            }
            "Label" => {
                place.size.y = 32.0;
                w.insert(e, text);
            }
            "Button" => {
                w.insert(e, control);
                w.insert(e, UiButton::default());
                w.insert(e, text);
            }
            "Toggle" => {
                place.size = vec2(56.0, 32.0);
                w.insert(e, UiToggle::default());
            }
            "Slider" => {
                place.size.y = 28.0;
                w.insert(e, UiSlider::default());
            }
            "Bar" => {
                place.size.y = 14.0;
                w.insert(e, UiBar { value: 0.7, ..Default::default() });
            }
            "Text Field" => {
                w.insert(e, control);
                w.insert(e, UiInput { placeholder: words, ..Default::default() });
                w.insert(e, Text { value: Str::EMPTY, align: TextAlign::Left, ..text });
            }
            _ => {
                place.size = Vec2::splat(120.0);
                w.insert(e, Sprite::default());
            }
        }
        w.insert(e, place);
    })
}

pub fn add_entity(ed: &mut Editor, what: &str, at: Vec3) -> Entity {
    let mesh = |w: &mut World, e: Entity, m: &str| {
        let mesh = w.asset(&format!("builtin:{m}"));
        w.insert(e, MeshRenderer { mesh, ..Default::default() });
    };
    match what {
        "Cube" | "Sphere" | "Capsule" | "Cylinder" | "Plane" => ed.spawn(what, None, at, |w, e| mesh(w, e, &what.to_lowercase())),
        "Physics Cube" | "Physics Sphere" => ed.spawn(what, None, at, |w, e| {
            let round = what.ends_with("Sphere");
            mesh(w, e, if round { "sphere" } else { "cube" });
            w.insert(e, Collider { shape: if round { Shape::Sphere } else { Shape::Box }, density: 300.0, ..Default::default() });
            w.insert(e, RigidBody::default());
            w.insert(e, Grabbable::default());
        }),
        "Sprite" => ed.spawn(what, None, at, |w, e| _ = w.insert(e, Sprite::default())),
        "Text" => ed.spawn(what, None, at, |w, e| {
            let value = w.intern("Text");
            w.insert(e, Text { value, ..Default::default() });
        }),
        "Camera" => ed.spawn(what, None, at, |w, e| _ = w.insert(e, Camera::default())),
        "Sun" => ed.spawn(what, None, at + Vec3::Y * 4.0, |w, e| {
            w.insert(e, Light::default());
            w.insert(e, Transform { position: at + Vec3::Y * 4.0, rotation: Quat::from_euler(EulerRot::YXZ, 0.5, -0.9, 0.0), scale: Vec3::ONE });
        }),
        "Point Light" => ed.spawn(what, None, at + Vec3::Y * 2.0, |w, e| _ = w.insert(e, Light { kind: LightKind::Point, ..Default::default() })),
        "HUD" => ed.spawn(what, None, at, |w, e| _ = w.insert(e, UiCanvas::default())),
        "Spatial Panel" => ed.spawn(what, None, at + Vec3::Y * 1.2, |w, e| {
            w.insert(e, UiCanvas { space: UiSpace::Spatial, size: vec2(600.0, 400.0), ..Default::default() });
            w.insert(e, UiPanel::default());
            w.insert(e, UiStack { padding: 24.0, gap: 14.0, ..Default::default() });
            w.insert(e, Grabbable::default());
        }),
        "Panel" | "List" | "Label" | "Button" | "Toggle" | "Slider" | "Bar" | "Text Field" | "Picture" => add_ui(ed, what, at),
        "Trigger" => ed.spawn(what, None, at, |w, e| _ = w.insert(e, Collider { sensor: true, ..Default::default() })),
        "XR Player" => ed.spawn(what, None, Vec3::ZERO, |w, e| {
            w.insert(e, XrOrigin::default());
            for (hand, name) in [(Hand::Left, "Left Hand"), (Hand::Right, "Right Hand")] {
                let (value, m) = (w.intern(name), w.asset("builtin:sphere"));
                w.spawn((Name { value }, Transform::default().with_scale(Vec3::splat(0.06)), Parent { entity: e }, XrHand { hand }, MeshRenderer { mesh: m, ..Default::default() }));
            }
        }),
        _ => ed.spawn("Entity", None, at, |_, _| {}),
    }
}

fn component_icon(n: &str, p: &Palette) -> (&'static str, Color32) {
    match n {
        "Camera" => ("camera", p.code.ty),
        "Light" => ("sun", p.yellow),
        "MeshRenderer" => ("cube", p.accent),
        "Sprite" | "SpriteAnimation" => ("image", p.green),
        "Text" => ("text", p.green),
        "Transform" => ("move", p.dim),
        "Circuit" => ("circuit", p.code.property),
        "SceneInstance" => ("prefab", p.accent),
        "XrOrigin" | "XrHand" | "Grabbable" => ("headset", p.code.function),
        n if n.contains("Body") || n.contains("Collider") || n.starts_with("Velocity") => ("box", p.green),
        "UiInput" => ("text", p.accent),
        n if n.starts_with("Ui") => ("panel_bottom", p.accent),
        "Name" | "Parent" => ("dots", p.dim),
        _ => ("code", p.code.attribute),
    }
}
pub fn component_icon_of(n: &str, p: &Palette) -> (&'static str, Color32) {
    component_icon(n, p)
}

fn entity_icon(w: &World, e: Entity, p: &Palette) -> (&'static str, Color32) {
    for n in ["SceneInstance", "Camera", "Light", "XrOrigin", "XrHand", "UiCanvas", "UiInput", "UiButton", "UiToggle", "UiSlider", "UiBar", "UiPanel", "UiStack", "Text", "Sprite", "MeshRenderer", "Collider", "Collider2D"] {
        if w.id_by_name(n).is_some_and(|id| w.has_id(e, id)) {
            return component_icon(n, p);
        }
    }
    ("dots", p.dim)
}

/// Breaks lines between words, as far as that is possible, to at most `max` characters.
fn wrap(text: &str, max: usize) -> Vec<String> {
    let mut out = vec![];
    for mut l in text.lines().map(str::trim_end) {
        while let Some((end, _)) = l.char_indices().nth(max) {
            // Not in the indentation, or nothing would be left of the first line.
            let indent = l.len() - l.trim_start().len();
            let at = l.char_indices().take(max + 1).filter(|(i, c)| *c == ' ' && *i > indent).last().map_or(end, |x| x.0);
            out.push(l[..at].trim_end().into());
            l = l[at..].trim_start();
        }
        out.push(l.into());
    }
    out
}

pub fn nice_time(d: Duration) -> String {
    match d.as_secs_f64() {
        s if s >= 1.0 => format!("{s:.1} s"),
        s if s >= 1e-3 => format!("{:.0} ms", s * 1e3),
        s => format!("{:.0} µs", s * 1e6),
    }
}

/// Memory this process occupies.
pub fn resident() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let l = s.lines().find(|l| l.starts_with("VmRSS:"))?;
    Some(l.split_whitespace().nth(1)?.parse::<u64>().ok()? * 1024)
}

/// Finds errors and warnings in compiler output.
pub fn parse_issues(out: &str, root: &std::path::Path) -> Vec<Issue> {
    let mut v: Vec<Issue> = vec![];
    let rel = |f: &str| {
        let f = f.trim();
        let full = if PathBuf::from(f).is_absolute() { PathBuf::from(f) } else { root.join("code").join(f) };
        full.strip_prefix(root).ok().map(|p| p.to_string_lossy().replace('\\', "/"))
    };
    let mut head: Option<(bool, String)> = None;
    for l in out.lines() {
        // rustc: "error[E0001]: message" and then "  --> src/lib.rs:1:2".
        if let Some(rest) = l.trim_start().strip_prefix("--> ") {
            if let Some((error, message)) = head.take() {
                let mut parts = rest.rsplitn(3, ':');
                let (_, line, file) = (parts.next(), parts.next().and_then(|l| l.parse().ok()), parts.next());
                if let (Some(line), Some(file)) = (line, file.and_then(rel)) {
                    v.push(Issue { file, line, message, error, live: false });
                }
            }
        } else if let Some((k, m)) = l.split_once(": ").filter(|(k, _)| k.starts_with("error") || *k == "warning") {
            head = Some((k.starts_with("error"), m.into()));
        } else if let Some((place, error, m)) = l.split_once(": error: ").map(|(a, b)| (a, true, b)).or(l.split_once(": warning: ").map(|(a, b)| (a, false, b))) {
            // swiftc: "/path/File.swift:1:2: error: message"
            let mut parts = place.rsplitn(3, ':');
            let (_, line, file) = (parts.next(), parts.next().and_then(|l| l.parse().ok()), parts.next());
            if let (Some(line), Some(file)) = (line, file.and_then(rel)) {
                let i = Issue { file, line, message: m.into(), error, live: false };
                if !v.contains(&i) {
                    v.push(i);
                }
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything for user interfaces finds its place, in one step that can be undone.
    #[test]
    fn user_interfaces_from_the_menu() {
        let (mut ed, _t) = crate::core::tests::editor("ui", false);
        let count = |ed: &Editor| ed.app.world.query::<Entity>().iter().count();
        let before = count(&ed);
        let button = add_entity(&mut ed, "Button", Vec3::ONE);
        ed.undo();
        assert_eq!(count(&ed), before, "with the canvas that it made");
        ed.redo();
        let parent = |ed: &Editor, e: Entity| ed.app.world.get::<Parent>(e).map(|p| p.entity);
        let canvas = parent(&ed, button).unwrap();
        assert!(ed.app.world.has::<UiCanvas>(canvas) && !ed.app.world.has::<Transform>(button));
        ed.update(0.0);

        // Next to the button and not in it, then in the panel.
        let panel = add_entity(&mut ed, "Panel", Vec3::ZERO);
        ed.update(0.0);
        let all = ["Label", "Toggle", "Slider", "Bar", "Text Field", "Picture", "List"].map(|what| {
            let e = add_entity(&mut ed, what, Vec3::ZERO);
            ed.update(0.0);
            assert!(ed.app.world.has::<UiPlace>(e), "{what}");
            e
        });
        assert_eq!(parent(&ed, panel), Some(canvas));
        assert!(all.iter().all(|e| parent(&ed, *e) == Some(panel)));
        let spatial = add_entity(&mut ed, "Spatial Panel", Vec3::ZERO);
        assert_eq!(ed.app.world.get::<UiCanvas>(spatial).unwrap().space, UiSpace::Spatial);

        // As a scene of its own it keeps its place and its size.
        ed.update(0.0);
        let place = |ed: &Editor, e| ed.app.world.get::<UiPlace>(e).map(|p| (p.min, p.size));
        let old = place(&ed, panel);
        ed.save_branch(panel).unwrap();
        ed.update(0.0);
        let instance = ed.selection[0];
        let root = ed.app.world.query::<(Entity, &Parent)>().iter().find(|(_, p)| p.entity == instance).unwrap().0;
        assert_eq!([place(&ed, instance), place(&ed, root)], [old, old]);

        // The gizmo moves a box in the plane of its canvas.
        let a = dumb_engine::world_affine(&ed.app.world, button);
        let moved = Affine3A::from_translation(vec3(0.1, 0.05, 0.0)) * a;
        dumb_engine::set_world_affine(&mut ed.app.world, button, moved);
        ed.update(0.0);
        assert!(dumb_engine::world_affine(&ed.app.world, button).translation.abs_diff_eq(moved.translation, 1e-4));

        ed.app.world.remove::<Text>(button);
        ed.selection = vec![button];
        ed.add_component("Text");
        assert_eq!(ed.app.world.get::<Text>(button).unwrap().size, crate::core::UI_TEXT);
    }

    #[test]
    fn finds_compiler_errors() {
        let root = std::path::Path::new("/p");
        let rust = "Rust build failed:\nerror[E0425]: cannot find value `x`\n  --> src/lib.rs:12:5\n   |\n12 |  x\nwarning: unused\n --> src/a.rs:3:1\nerror: could not compile `demo`";
        let i = parse_issues(rust, root);
        assert_eq!(i.len(), 2);
        assert_eq!((i[0].file.as_str(), i[0].line, i[0].error), ("code/src/lib.rs", 12, true));
        assert_eq!((i[1].file.as_str(), i[1].line, i[1].error), ("code/src/a.rs", 3, false));
        let i = parse_issues("/p/swift/Game.swift:4:9: error: no such thing", root);
        assert_eq!((i[0].file.as_str(), i[0].line, i[0].message.as_str()), ("swift/Game.swift", 4, "no such thing"));
    }

    #[test]
    fn wraps_between_words() {
        assert_eq!(wrap("one two three\n\n  four", 8), ["one two", "three", "", "  four"]);
        assert_eq!(wrap("abcdefgh ij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("     \u{e9}\u{e9}\u{e9}\u{e9}", 6), ["     \u{e9}", "\u{e9}\u{e9}\u{e9}"]);
        assert!(wrap(&crate::licenses(), 80).iter().all(|l| l.chars().count() <= 80));
    }

    #[test]
    fn fuzzy_prefers_close_matches() {
        assert!(fuzzy("mr", "MeshRenderer").is_some());
        assert!(fuzzy("xyz", "MeshRenderer").is_none());
        assert!(fuzzy("light", "Light").unwrap() < fuzzy("light", "Point Light").unwrap());
        assert_eq!(fuzzy("é", "É").is_some(), true);
    }
}
