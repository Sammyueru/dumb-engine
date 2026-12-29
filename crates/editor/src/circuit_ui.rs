//! The circuit graph editor.

use crate::{tr::*, core::*, inspector::{section, spaced, switch}, theme::*, ui::Ask};
use dumb_circuits::{Chip, Graph, Library, Problem, VAR_TYPES, Var, check, compatible, format_value, parse_value};
use dumb_engine::{ChipDef, PinType, Value};
use egui::{Align2, Color32, FontId, Key, Modifiers, PointerButton, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, epaint::CubicBezierShape, pos2, vec2};
use std::{collections::HashMap, path::Path};

/// Pin: chip, name, whether it is an output, type.
#[derive(Clone, Debug)]
struct PinRef {
    chip: u32,
    name: String,
    out: bool,
    ty: PinType,
}

pub struct CircuitDoc {
    pub path: String,
    pub graph: Graph,
    pub dirty: bool,
    saved: String,
    undo: Vec<Graph>,
    redo: Vec<Graph>,
    selected: Vec<u32>,
    /// Of the canvas on screen.
    size: Vec2,
    offset: Vec2,
    zoom: f32,
    wire: Option<PinRef>,
    /// Moving chips: whether the undo step was taken.
    moving: bool,
    problems: Vec<Problem>,
    checked: bool,
    chips: HashMap<String, Option<Chip>>,
    chips_version: (u16, usize),
    new_var: String,
    centered: bool,
    /// A new chip still to be connected to this pin.
    pending: Option<(PinRef, u32)>,
}

const W: f32 = 176.0;
const ROW: f32 = 21.0;
const HEAD: f32 = 28.0;

pub fn pin_color(t: PinType, p: &Palette) -> Color32 {
    match t {
        PinType::Exec => p.text,
        PinType::Bool => p.red,
        PinType::Int => Color32::from_rgb(90, 200, 190),
        PinType::Float => p.green,
        PinType::Vec3 => p.yellow,
        PinType::Color => Color32::from_rgb(240, 130, 200),
        PinType::Quat => p.code.property,
        PinType::Str => Color32::from_rgb(255, 150, 90),
        PinType::Entity => p.accent,
        PinType::Solid => Color32::from_rgb(170, 130, 90),
        PinType::Any => p.dim,
    }
}

impl CircuitDoc {
    pub fn open(ed: &mut Editor, path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(ed.project.root.join(path)).map_err(|e| format!("{path}: {e}"))?;
        Ok(CircuitDoc {
            path: path.into(),
            graph: Graph::parse(&text).map_err(|e| format!("{path}: {e}"))?,
            dirty: false,
            saved: text,
            undo: vec![],
            redo: vec![],
            selected: vec![],
            size: Vec2::ZERO,
            offset: Vec2::ZERO,
            zoom: 1.0,
            wire: None,
            moving: false,
            problems: vec![],
            checked: false,
            chips: HashMap::new(),
            chips_version: (0, 0),
            new_var: String::new(),
            centered: false,
            pending: None,
        })
    }

    pub fn save(&mut self, ed: &mut Editor) -> Result<(), String> {
        let text = self.graph.to_text();
        write_file(&ed.project.root.join(&self.path), &text)?;
        (self.saved, self.dirty) = (text, false);
        // Do not wait for the file watcher: a running game shows the change right away.
        dumb_circuits::reload(&mut ed.app.world, self.path.strip_prefix("assets/").unwrap_or(&self.path));
        Ok(())
    }

    pub fn changed_on_disk(&mut self, root: &Path) {
        let Ok(t) = std::fs::read_to_string(root.join(&self.path)) else { return };
        if t != self.saved
            && !self.dirty
            && let Ok(g) = Graph::parse(&t)
        {
            (self.graph, self.saved, self.checked) = (g, t, false);
        }
    }

    /// An asset has moved, maybe this one, or a folder if the paths end with a slash. The file on disk was already changed.
    pub fn follow(&mut self, from: &str, to: &str) {
        if let Some(new) = self.path.strip_prefix("assets/").and_then(|p| moved(p, from, to)) {
            self.path = format!("assets/{new}");
        }
        self.saved = follow(&self.saved, from, to);
        for g in self.undo.iter_mut().chain(&mut self.redo).chain([&mut self.graph]) {
            let values = g.nodes.values_mut().flat_map(|n| n.literals.values_mut()).chain(g.vars.iter_mut().map(|v| &mut v.initial));
            values.for_each(|v| *v = follow(v, from, to));
        }
        self.checked = false;
    }

    fn change(&mut self, f: impl FnOnce(&mut Graph)) {
        self.undo.push(self.graph.clone());
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
        self.redo.clear();
        f(&mut self.graph);
        self.touched();
    }
    fn touched(&mut self) {
        (self.dirty, self.checked) = (true, false);
        self.chips.retain(|k, _| !k.starts_with("var."));
        let g = &self.graph;
        self.selected.retain(|s| g.nodes.contains_key(s));
    }

    pub fn step(&mut self, redo: bool) {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        if let Some(g) = from.pop() {
            to.push(std::mem::replace(&mut self.graph, g));
            self.touched();
        }
    }

    pub fn delete_selected(&mut self) {
        let s = std::mem::take(&mut self.selected);
        if !s.is_empty() {
            self.change(|g| s.iter().for_each(|i| g.remove(*i)));
        }
    }

    /// The middle of what is visible, for a new chip.
    pub fn middle(&self) -> [f32; 2] {
        let v = (self.size * 0.5 - self.offset) / self.zoom;
        [v.x, v.y].map(|v| (v / 10.0).round() * 10.0)
    }

    pub fn palette(&self, ed: &Editor) -> Vec<String> {
        let mut v = Library::of(&ed.app.world, &self.path).palette(&ed.app.world, &self.graph);
        if let Some(w) = &self.wire {
            // Only what the loose wire can connect to.
            let lib = Library::of(&ed.app.world, &self.path);
            v.retain(|id| {
                lib.find(&ed.app.world, &self.graph, id).is_some_and(|c| {
                    let pins = if w.out { &c.def.inputs } else { &c.def.outputs };
                    pins.iter().any(|q| if w.out { compatible(w.ty, q.ty) } else { compatible(q.ty, w.ty) })
                })
            });
        }
        v
    }

    /// Adds a chip, and connects it to a wire that was let go over empty space.
    pub fn add(&mut self, id: &str, at: [f32; 2]) {
        let wire = self.wire.take();
        self.change(|g| _ = g.add(id, at));
        let n = *self.graph.nodes.keys().last().unwrap();
        self.selected = vec![n];
        self.pending = wire.map(|w| (w, n));
    }

    fn lookup(&mut self, ed: &Editor) {
        let w = &ed.app.world;
        let version = (w.component_count(), w.resource::<dumb_engine::ChipRegistry>().map_or(0, |r| r.version as usize));
        if version != self.chips_version {
            self.chips_version = version;
            self.chips.clear();
            self.checked = false;
        }
        if self.graph.nodes.values().any(|n| !self.chips.contains_key(&n.chip)) {
            let lib = Library::of(w, &self.path);
            for n in self.graph.nodes.values() {
                if !self.chips.contains_key(&n.chip) {
                    self.chips.insert(n.chip.clone(), lib.find(w, &self.graph, &n.chip));
                }
            }
        }
        if let Some((w, n)) = self.pending.take()
            && let Some(Some(c)) = self.graph.nodes.get(&n).and_then(|x| self.chips.get(&x.chip))
        {
            let pins = if w.out { &c.def.inputs } else { &c.def.outputs };
            if let Some(q) = pins.iter().find(|q| if w.out { compatible(w.ty, q.ty) } else { compatible(q.ty, w.ty) }) {
                let (a, b) = ((w.chip, w.name.as_str()), (n, q.name.as_str()));
                let (from, to) = if w.out { (a, b) } else { (b, a) };
                self.graph.connect(from, to, w.ty == PinType::Exec);
            }
        }
    }

    fn check(&mut self, ed: &mut Editor) {
        if !self.checked {
            self.checked = true;
            let lib = Library::of(&ed.app.world, &self.path);
            self.problems = check(&mut ed.app.world, &lib, &self.graph);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, ed: &mut Editor) -> Option<Ask> {
        let p = palette(ui.ctx());
        self.lookup(ed);
        self.check(ed);
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.size = rect.size();
        let paint = ui.painter_at(rect.shrink2(vec2(2.0, 3.0)));
        if !self.centered && rect.width() > 50.0 {
            self.centered = true;
            let b = self.graph.nodes.values().fold(Rect::NOTHING, |r, n| r.union(Rect::from_min_size(pos2(n.pos[0], n.pos[1]), vec2(W, 90.0))));
            if b.is_positive() {
                self.zoom = (rect.width() / (b.width() + 80.0)).min(rect.height() / (b.height() + 80.0)).clamp(0.45, 1.0);
                self.offset = rect.size() * 0.5 - b.center().to_vec2() * self.zoom;
            }
        }

        // Pan and zoom.
        let (scroll, zoom, mouse, cmd) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.latest_pos().unwrap_or_default(), i.modifiers.command));
        if resp.hovered() {
            let k = if zoom != 1.0 { zoom } else { (scroll.y * 0.0025).exp() };
            let k = (self.zoom * k).clamp(0.2, 2.0) / self.zoom;
            let m = mouse - rect.min;
            self.offset = m - (m - self.offset) * k;
            self.zoom *= k;
        }
        if resp.dragged_by(PointerButton::Middle) || resp.dragged_by(PointerButton::Secondary) || resp.dragged_by(PointerButton::Primary) && self.wire.is_none() {
            self.offset += resp.drag_delta();
        }
        let z = self.zoom;
        let origin = rect.min + self.offset;
        let to_screen = |a: [f32; 2]| origin + vec2(a[0], a[1]) * z;
        let to_graph = |q: Pos2| {
            let v = (q - origin) / z;
            [(v.x / 10.0).round() * 10.0, (v.y / 10.0).round() * 10.0]
        };

        // Dots.
        let step = if z < 0.5 { 80.0 } else { 40.0 } * z;
        let first = vec2((origin.x - rect.min.x).rem_euclid(step), (origin.y - rect.min.y).rem_euclid(step));
        let mut y = rect.top() + first.y;
        while y < rect.bottom() {
            let mut x = rect.left() + first.x;
            while x < rect.right() {
                paint.circle_filled(pos2(x, y), 1.0, p.line);
                x += step;
            }
            y += step;
        }

        // Where everything is.
        let mut pins: Vec<(PinRef, Pos2)> = vec![];
        let mut boxes: Vec<(u32, Rect)> = vec![];
        for (id, n) in &self.graph.nodes {
            let at = to_screen(n.pos);
            let def = self.chips.get(&n.chip).and_then(|c| c.as_ref()).map(|c| &c.def);
            let rows = def.map_or(1, |d| d.inputs.len().max(d.outputs.len()));
            boxes.push((*id, Rect::from_min_size(at, vec2(W, HEAD + rows as f32 * ROW + 7.0) * z)));
            let mut pin = |i: usize, name: &str, ty: PinType, out: bool| {
                let q = at + vec2(if out { W } else { 0.0 }, HEAD + ROW * (i as f32 + 0.5)) * z;
                pins.push((PinRef { chip: *id, name: name.into(), out, ty }, q));
            };
            match def {
                Some(d) => {
                    d.inputs.iter().enumerate().for_each(|(i, q)| pin(i, &q.name, q.ty, false));
                    d.outputs.iter().enumerate().for_each(|(i, q)| pin(i, &q.name, q.ty, true));
                }
                None => {
                    // Unknown chip: keep its wires visible.
                    for w in &self.graph.wires {
                        if w.from.0 == *id {
                            pin(0, &w.from.1, PinType::Any, true);
                        }
                        if w.to.0 == *id {
                            pin(0, &w.to.1, PinType::Any, false);
                        }
                    }
                }
            }
        }
        let place = |chip: u32, name: &str, out: bool| pins.iter().find(|(q, _)| q.chip == chip && q.out == out && q.name == name);

        // Wires below chips.
        let bezier = |a: Pos2, b: Pos2, c: Color32, w: f32| {
            let d = ((b.x - a.x).abs() * 0.5).clamp(30.0 * z, 160.0 * z);
            CubicBezierShape::from_points_stroke([a, a + vec2(d, 0.0), b - vec2(d, 0.0), b], false, Color32::TRANSPARENT, Stroke::new(w, c))
        };
        for w in &self.graph.wires {
            if let (Some(a), Some(b)) = (place(w.from.0, &w.from.1, true), place(w.to.0, &w.to.1, false)) {
                let live = self.selected.contains(&w.from.0) || self.selected.contains(&w.to.0);
                paint.add(bezier(a.1, b.1, pin_color(a.0.ty, &p).gamma_multiply(if live { 1.0 } else { 0.65 }), if live { 2.8 } else { 2.0 } * z.max(0.6)));
            }
        }

        // Chips.
        let mut moved = None;
        let mut remove = false;
        for (id, r) in &boxes {
            let n = &self.graph.nodes[id];
            let chip = self.chips.get(&n.chip).and_then(|c| c.as_ref());
            let resp = ui.interact(r.intersect(rect), resp.id.with(*id), Sense::click_and_drag());
            let on = self.selected.contains(id);
            let problem = self.problems.iter().find(|q| q.chip == *id);
            let stroke = if on { Stroke::new(2.0, p.accent) } else if problem.is_some() { Stroke::new(1.5, p.red) } else { Stroke::new(1.0, p.line) };
            paint.add(squircle_shape(*r, 11.0 * z, p.card, stroke));
            let tint = category(&n.chip, &p);
            let head = Rect::from_min_size(r.min + Vec2::splat(4.0 * z), vec2(W - 8.0, HEAD - 6.0) * z);
            paint.add(squircle_shape(head, 7.5 * z, tint.gamma_multiply(0.22), Stroke::NONE));
            paint.with_clip_rect(head.intersect(rect)).text(head.left_center() + vec2(8.0 * z, 0.0), Align2::LEFT_CENTER, title(&n.chip), FontId::proportional(12.5 * z), p.text);
            if let Some(c) = chip {
                let small = FontId::proportional(11.0 * z);
                for (i, q) in c.def.inputs.iter().enumerate() {
                    let at = r.min + vec2(11.0, HEAD + ROW * (i as f32 + 0.5)) * z;
                    let t = paint.text(at, Align2::LEFT_CENTER, spaced(&q.name), small.clone(), p.dim);
                    let wired = self.graph.wires.iter().any(|w| w.to.0 == *id && w.to.1 == q.name);
                    if !wired && q.ty != PinType::Exec {
                        let v = n.literals.get(&q.name).cloned().unwrap_or_else(|| format_value(&ed.app.world, q.default));
                        let v = if v.is_empty() && q.ty == PinType::Entity { "self".into() } else if q.default == Value::Nil && v.is_empty() && q.ty != PinType::Any { crate::tr::t("default").into() } else { v };
                        let w = if v.chars().count() > 14 { format!("{}...", v.chars().take(13).collect::<String>()) } else { v };
                        paint.text(t.right_center() + vec2(6.0 * z, 0.0), Align2::LEFT_CENTER, w, FontId::monospace(10.5 * z), p.faint);
                    }
                }
                for (i, q) in c.def.outputs.iter().enumerate() {
                    paint.text(r.min + vec2(W - 11.0, HEAD + ROW * (i as f32 + 0.5)) * z, Align2::RIGHT_CENTER, spaced(&q.name), small.clone(), p.dim);
                }
            }
            if let Some(q) = problem {
                resp.clone().on_hover_text(&q.message);
            }
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Group, true, on, format!("chip {id} {}", n.chip)));
            if resp.clicked() || resp.drag_started_by(PointerButton::Primary) && !on {
                if cmd && resp.clicked() {
                    match self.selected.iter().position(|s| s == id) {
                        Some(i) => drop(self.selected.remove(i)),
                        None => self.selected.push(*id),
                    }
                } else {
                    self.selected = vec![*id];
                }
            }
            if resp.dragged_by(PointerButton::Primary) {
                moved = Some(resp.drag_delta() / z);
            }
            crate::ui::context_menu(&resp, |ui| {
                if crate::ui::menu_entry(ui, "trash", t("Delete"), "Del") {
                    if !self.selected.contains(id) {
                        self.selected = vec![*id];
                    }
                    remove = true;
                }
            });
        }
        if let Some(d) = moved {
            if !self.moving {
                self.undo.push(self.graph.clone());
                self.redo.clear();
                self.moving = true;
            }
            for s in &self.selected {
                if let Some(n) = self.graph.nodes.get_mut(s) {
                    n.pos = [n.pos[0] + d.x, n.pos[1] + d.y];
                }
            }
            self.dirty = true;
        } else if std::mem::take(&mut self.moving) {
            // Line up with the dots.
            self.graph.nodes.values_mut().for_each(|n| n.pos = n.pos.map(|v| (v / 10.0).round() * 10.0));
        }

        // Pins, above the chips so that they can be grabbed.
        let mut connect = None;
        // Further for a pointer held in the air.
        let reach = (13.0 * z.max(0.7)).max(ui.style().interaction.interact_radius * 1.5);
        let near = pins.iter().map(|(q, at)| (q, at.distance(mouse))).filter(|d| d.1 < reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|q| q.0);
        for (q, at) in &pins {
            let c = pin_color(q.ty, &p);
            let hit = ui.interact(Rect::from_center_size(*at, Vec2::splat(18.0 * z)).intersect(rect), resp.id.with((q.chip, &q.name, q.out)), Sense::drag());
            let size = if near.is_some_and(|n| n.chip == q.chip && n.name == q.name && n.out == q.out) { 6.4 } else { 4.8 } * z;
            let used = self.graph.wires.iter().any(|w| if q.out { w.from == (q.chip, q.name.clone()) } else { w.to == (q.chip, q.name.clone()) });
            if q.ty == PinType::Exec {
                let v = vec![*at + vec2(-size, -size), *at + vec2(size * 1.1, 0.0), *at + vec2(-size, size)];
                paint.add(egui::Shape::convex_polygon(v, if used { c } else { p.card }, Stroke::new(1.5, c)));
            } else {
                paint.circle(*at, size, if used { c } else { p.card }, Stroke::new(1.8, c));
            }
            if hit.drag_started_by(PointerButton::Primary) {
                // Taking hold of a connected input picks its wire up.
                let old = self.graph.wires.iter().find(|w| !q.out && w.to == (q.chip, q.name.clone())).cloned();
                self.wire = match old {
                    Some(w) => {
                        let ty = place(w.from.0, &w.from.1, true).map_or(q.ty, |a| a.0.ty);
                        self.undo.push(self.graph.clone());
                        self.graph.wires.retain(|o| *o != w);
                        (self.dirty, self.checked) = (true, false);
                        Some(PinRef { chip: w.from.0, name: w.from.1, out: true, ty })
                    }
                    None => Some(q.clone()),
                };
            }
        }
        let mut ask = None;
        if let Some(w) = self.wire.clone() {
            if let Some((_, at)) = place(w.chip, &w.name, w.out) {
                let (a, b) = if w.out { (*at, mouse) } else { (mouse, *at) };
                let fits = near.is_none_or(|q| q.out != w.out && if w.out { compatible(w.ty, q.ty) } else { compatible(q.ty, w.ty) });
                paint.add(bezier(a, b, if fits { pin_color(w.ty, &p) } else { p.red }, 2.6 * z.max(0.6)));
            }
            if ui.input(|i| i.pointer.any_released()) {
                match near {
                    Some(q) if q.out != w.out => {
                        let (a, b) = if w.out { (&w, q) } else { (q, &w) };
                        if compatible(a.ty, b.ty) {
                            connect = Some((a.clone(), b.clone()));
                        }
                        self.wire = None;
                    }
                    Some(_) => self.wire = None,
                    None if rect.contains(mouse) && !boxes.iter().any(|b| b.1.contains(mouse)) => ask = Some(Ask::AddChip(to_graph(mouse))),
                    None => self.wire = None,
                }
            } else if !ui.input(|i| i.pointer.any_down()) {
                self.wire = None; // the finder was cancelled
            }
        }
        if let Some((a, b)) = connect {
            self.change(|g| g.connect((a.chip, &a.name), (b.chip, &b.name), a.ty == PinType::Exec));
        }
        if resp.clicked() {
            self.selected.clear();
        }
        if resp.double_clicked() || resp.secondary_clicked() {
            ask = Some(Ask::AddChip(to_graph(mouse)));
        }

        if !ui.ctx().text_edit_focused() {
            let hit = |m: Modifiers, k: Key| ui.input_mut(|i| i.consume_key(m, k));
            if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) {
                self.step(true);
            }
            if hit(Modifiers::COMMAND, Key::Z) {
                self.step(false);
            }
            remove |= hit(Modifiers::NONE, Key::Delete) || hit(Modifiers::NONE, Key::Backspace);
        }
        if remove {
            self.delete_selected();
        }

        // Status line.
        let (text, color) = match self.problems.first() {
            Some(q) if q.chip == 0 => (q.message.clone(), p.red),
            Some(q) => (tf("Chip {n}: {message}", &[("n", &q.chip), ("message", &q.message)]), p.red),
            None => (t("Right-click or double-click to add chips. Drag between pins to connect them.").into(), p.dim),
        };
        paint.text(rect.left_bottom() + vec2(14.0, -12.0), Align2::LEFT_BOTTOM, text, FontId::proportional(11.5), color);
        ask
    }

    /// Settings of the selected chip, and the circuit's variables.
    pub fn inspector(&mut self, ui: &mut Ui, ed: &mut Editor) {
        let p = palette(ui.ctx());
        ui.add_space(8.0);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if let [id] = self.selected[..]
                && let Some(n) = self.graph.nodes.get(&id).cloned()
            {
                section(ui, &p, |ui| {
                    ui.label(RichText::new(title(&n.chip)).size(14.0).strong());
                    ui.label(RichText::new(&n.chip).monospace().size(11.0).color(p.dim));
                    let Some(def) = self.chips.get(&n.chip).and_then(|c| c.as_ref()).map(|c| c.def.clone()) else {
                        ui.colored_label(p.red, t("This chip does not exist. Is the game code that defines it built?"));
                        return;
                    };
                    self.literals(ui, ed, id, &n, &def, &p);
                });
            }
            section(ui, &p, |ui| {
                ui.label(RichText::new(t("Variables")).size(13.0).strong());
                let mut vars = self.graph.vars.clone();
                let mut drop_at = None;
                for (i, v) in vars.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(&v.name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::ui::icon_button(ui, "close", false, t("Delete")).clicked() {
                                drop_at = Some(i);
                            }
                            let name = VAR_TYPES.iter().find(|t| t.1 == v.ty).map_or("?", |t| t.0);
                            egui::ComboBox::from_id_salt(("var", i)).width(66.0).selected_text(name).show_ui(ui, |ui| {
                                for (n, t) in VAR_TYPES {
                                    if ui.selectable_label(v.ty == t, n).clicked() {
                                        (v.ty, v.initial) = (t, format_value(&ed.app.world, Value::zero(t)));
                                    }
                                }
                            });
                            literal(ui, ed, v.ty, &mut v.initial, &v.name, &p);
                        });
                    });
                }
                if let Some(i) = drop_at {
                    vars.remove(i);
                }
                if vars != self.graph.vars {
                    self.change(|g| g.vars = vars);
                }
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_var).hint_text(t("New variable")).desired_width(130.0));
                    let name = self.new_var.trim().to_string();
                    let good = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') && !self.graph.vars.iter().any(|v| v.name == name);
                    if ui.add_enabled(good, egui::Button::new(t("Add"))).clicked() {
                        self.change(|g| g.vars.push(Var { name, ty: PinType::Float, initial: "0".into() }));
                        self.new_var.clear();
                    }
                });
            });
        });
    }

    fn literals(&mut self, ui: &mut Ui, ed: &mut Editor, id: u32, n: &dumb_circuits::Node, def: &ChipDef, p: &Palette) {
        for q in def.inputs.iter().filter(|q| q.ty != PinType::Exec) {
            ui.horizontal(|ui| {
                ui.label(RichText::new(spaced(&q.name)).color(p.dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.graph.wires.iter().any(|w| w.to.0 == id && w.to.1 == q.name) {
                        ui.label(RichText::new(t("connected")).color(p.faint));
                        return;
                    }
                    let mut s = n.literals.get(&q.name).cloned().unwrap_or_else(|| format_value(&ed.app.world, q.default));
                    if literal(ui, ed, q.ty, &mut s, &q.name, p) {
                        self.change(|g| drop(g.nodes.get_mut(&id).map(|n| n.literals.insert(q.name.clone(), s))));
                    }
                });
            });
        }
    }
}

/// Edits a value given as text. Returns whether it changed.
fn literal(ui: &mut Ui, ed: &mut Editor, ty: PinType, s: &mut String, name: &str, p: &Palette) -> bool {
    let w = &mut ed.app.world;
    let v = parse_value(w, ty, s).unwrap_or(Value::zero(ty));
    let mut n = v;
    let changed = match &mut n {
        Value::Bool(b) => switch(ui, b, name, p),
        Value::Int(i) => ui.add(egui::DragValue::new(i).speed(0.1)).changed(),
        Value::Float(f) => ui.add(egui::DragValue::new(f).speed(0.02).max_decimals(4)).changed(),
        Value::Vec3(f) => [&mut f.z, &mut f.y, &mut f.x].into_iter().fold(false, |c, f| ui.add_sized([44.0, 22.0], egui::DragValue::new(f).speed(0.05).max_decimals(3)).changed() | c),
        Value::Color(c) => ui.color_edit_button_rgba_unmultiplied(&mut c.0).changed(),
        Value::Str(t) => {
            let mut text = w.str(*t).to_string();
            let c = ui.add(egui::TextEdit::singleline(&mut text).desired_width(120.0)).changed();
            *t = w.intern(&text);
            c
        }
        Value::Entity(_) => {
            ui.label(RichText::new(t("self")).color(p.faint));
            false
        }
        _ => {
            ui.label(RichText::new(t("default")).color(p.faint));
            false
        }
    };
    if changed {
        *s = format_value(w, n);
    }
    changed
}

fn category(id: &str, p: &Palette) -> Color32 {
    match id.split(['.', ':']).next().unwrap_or("") {
        "event" => p.red,
        "flow" | "logic" => p.code.property,
        "math" | "vec" | "random" | "noise" => p.green,
        "get" | "set" | "entity" => p.accent,
        "var" => p.yellow,
        "model" => pin_color(PinType::Solid, p),
        "surface" | "texture" | "color" => Color32::from_rgb(240, 130, 200),
        "physics" => Color32::from_rgb(255, 150, 90),
        _ => p.dim,
    }
}

/// `get:Transform.position` reads as "Get Transform Position", `math.add` as "Add".
fn title(id: &str) -> String {
    let words = |s: &str| spaced(&s.replace('.', " "));
    match id.split_once(':') {
        Some(("var.get", v)) => format!("Get {v}"),
        Some(("var.set", v)) => format!("Set {v}"),
        Some((k, v)) => format!("{} {}", spaced(k), words(v)),
        None => match id.split_once('.') {
            Some(("event", v)) => format!("On {}", words(v)),
            Some((_, v)) => words(v),
            None => words(id),
        },
    }
}
