//! The 3D and 2D scene view: camera, selection, gizmos and drop targets.

use crate::{tr::*, core::*, theme::*};
use dumb_engine::{Color, *};
use dumb_render::{CameraView, Overlay, Renderer};
use egui::{Color32, PointerButton, Pos2, Rect, Sense, Shape, Stroke, pos2, vec2 as evec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Move,
    Rotate,
    Scale,
}

/// The editor's own camera.
#[derive(Clone, Copy, Debug)]
pub struct EditorCamera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub flat: bool,
}
impl EditorCamera {
    pub fn rotation(&self) -> Quat {
        if self.flat { Quat::IDENTITY } else { Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0) }
    }
    pub fn position(&self) -> Vec3 {
        self.target + self.rotation() * Vec3::Z * if self.flat { 100.0 } else { self.distance }
    }
    pub fn view(&self, aspect: f32, background: Color) -> CameraView {
        let c = Camera {
            projection: if self.flat { Projection::Orthographic } else { Projection::Perspective },
            fov: 50.0,
            size: self.distance,
            near: 0.03,
            far: 2000.0,
            background,
            ..Default::default()
        };
        CameraView::from_camera(&c, Affine3A::from_rotation_translation(self.rotation(), self.position()), aspect)
    }
}

/// A gizmo handle: axes 0-2, planes 3-5 (named by their normal), 6 everything.
type Handle = usize;

struct Drag {
    handle: Handle,
    pivot: Affine3A,
    /// Where on the handle the drag began: distance along the axis, or a point.
    along: f32,
    point: Vec3,
    mouse: Pos2,
    start: Vec<(Entity, Affine3A, Transform)>,
}

pub struct Viewport {
    pub camera: EditorCamera,
    pub tool: Tool,
    /// Gizmos follow the object's own axes.
    pub local: bool,
    pub snap: bool,
    pub grid: bool,
    pub colliders: bool,
    /// While playing: look through the game's camera, and send it input.
    pub game_view: bool,
    /// The game gets its input from elsewhere, such as a headset.
    pub asleep: bool,
    pub rect: Rect,
    drag: Option<Drag>,
    /// The view of the previous frame, which is what the pointer is pointing at.
    last: Option<CameraView>,
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport {
            camera: EditorCamera { target: vec3(0.0, 0.7, 0.0), yaw: 0.6, pitch: -0.42, distance: 13.0, flat: false },
            tool: Tool::Move,
            local: false,
            snap: false,
            grid: true,
            colliders: true,
            game_view: true,
            asleep: false,
            rect: Rect::ZERO,
            drag: None,
            last: None,
        }
    }
}

pub const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];

/// Parameter along the line `o + d-t` that is closest to a ray.
pub fn closest_on_line(o: Vec3, d: Vec3, ray: (Vec3, Vec3)) -> f32 {
    let (w, b) = (o - ray.0, d.dot(ray.1));
    let den = d.length_squared() - b * b;
    if den.abs() < 1e-6 { 0.0 } else { (b * ray.1.dot(w) - d.dot(w)) / den }
}
pub fn on_plane(o: Vec3, n: Vec3, ray: (Vec3, Vec3)) -> Option<Vec3> {
    let k = n.dot(ray.1);
    let t = n.dot(o - ray.0) / k;
    (k.abs() > 1e-4 && t > 0.0).then(|| ray.0 + ray.1 * t)
}
pub fn round_to(v: f32, step: f32) -> f32 {
    (v / step).round() * step
}
fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

impl Viewport {
    /// The camera for the current frame.
    pub fn view(&self, ed: &Editor, dark: bool) -> CameraView {
        let aspect = (self.rect.width() / self.rect.height().max(1.0)).max(0.01);
        if self.shows_game(ed) {
            return CameraView::main(&ed.app.world, aspect).unwrap_or_else(|| CameraView { hud: true, ..self.camera.view(aspect, Color::BLACK) });
        }
        let v = if dark { 0.012 } else { 0.62 };
        self.camera.view(aspect, Color::rgb(v, v * 1.06, v * 1.25))
    }
    pub fn shows_game(&self, ed: &Editor) -> bool {
        ed.mode != Mode::Edit && self.game_view
    }

    pub fn focus(&mut self, ed: &Editor, r: &Renderer) {
        let w = &ed.app.world;
        let Some(e) = ed.selection.first() else { return };
        let a = world_affine(w, *e);
        let ui = w.get::<UiPlace>(*e).map(|p| p.affine(w).transform_vector3((p.size * 0.5).extend(0.0)).length() / a.x_axis.length().max(1e-9));
        let radius = ui.or_else(|| shown_mesh(w, *e).and_then(|m| r.mesh_bounds(m)).map(|b| b.1)).unwrap_or(0.7);
        let scale = a.to_scale_rotation_translation().0.abs().max_element();
        self.camera.target = a.translation.into();
        self.camera.distance = (radius * scale * 3.2).clamp(0.5, 500.0);
    }

    /// Where something dropped into the view should go: on what is under the pointer, or the ground.
    fn drop_point(&self, ed: &Editor, r: &Renderer, p: Pos2) -> Vec3 {
        let Some(view) = self.last else { return self.camera.target };
        let (o, d) = view.ray(self.unit(p));
        let hit = r.pick(&ed.app.world, o, d).map(|(_, t)| o + d * t);
        let flat = || if self.camera.flat { on_plane(Vec3::ZERO, Vec3::Z, (o, d)) } else { on_plane(Vec3::ZERO, Vec3::Y, (o, d)) };
        hit.or_else(flat).filter(|p| p.distance(o) < 200.0).unwrap_or(o + d * 8.0)
    }
    fn unit(&self, p: Pos2) -> Vec2 {
        let v = (p - self.rect.min) / self.rect.size();
        vec2(v.x, v.y)
    }
    fn screen(&self, view: &CameraView, p: Vec3) -> Option<Pos2> {
        let u = view.project(p)?;
        Some(self.rect.min + evec2(u.x, u.y) * self.rect.size())
    }

    /// Lays out the view and handles its input. The image itself is drawn by the host afterwards, into
    /// `texture`. Returns what a menu for the scene can be attached to, unless the game has the mouse, and
    /// the place that was just right-clicked.
    pub fn ui(&mut self, ui: &mut egui::Ui, ed: &mut Editor, r: &Renderer, texture: Option<egui::TextureId>) -> Option<(egui::Response, Option<Vec3>)> {
        let p = palette(ui.ctx());
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.rect = rect;
        if let Some(t) = texture {
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            ui.painter().add(egui::epaint::RectShape::filled(rect, 11.0, Color32::WHITE).with_texture(t, uv));
        }
        let view = self.view(ed, ui.visuals().dark_mode);
        self.last = Some(view);
        if self.shows_game(ed) {
            self.game_input(ui, ed, &resp);
            return None;
        }
        if resp.clicked() || resp.drag_started() {
            resp.request_focus();
            ui.ctx().memory_mut(|m| m.stop_text_input());
        }

        // Dropping files from the navigator.
        if let Some(path) = resp.dnd_release_payload::<String>()
            && let Some(at) = ui.ctx().pointer_interact_pos()
        {
            let at = self.drop_point(ed, r, at);
            add_asset(ed, &path, at);
        }

        self.navigate(ui, &resp);
        let icons = self.markers(ui, ed, &view, &p);
        let busy = !ed.top_selection().is_empty() && self.gizmo(ui, ed, &view, &resp, &p);
        let right = resp.secondary_clicked();
        let at = resp.interact_pointer_pos().unwrap_or_default();
        if resp.clicked() && !busy || right {
            let icon = icons.into_iter().find(|(_, c)| c.distance(at) < 13.0).map(|i| i.0);
            let (o, d) = view.ray(self.unit(at));
            let hit = icon.or_else(|| r.pick(&ed.app.world, o, d).map(|h| owner(&ed.app.world, h.0, &ed.selection)));
            // The menu is for all that is selected.
            if !right || hit.is_none_or(|e| !ed.selection.contains(&e)) {
                ed.select(hit, !right && ui.input(|i| i.modifiers.shift || i.modifiers.command));
            }
        }
        let clicked = right.then(|| self.drop_point(ed, r, at));
        Some((resp, clicked))
    }

    fn navigate(&mut self, ui: &egui::Ui, resp: &egui::Response) {
        let (d, scroll, alt, shift, dt, zoom) =
            ui.input(|i| (i.pointer.delta(), i.smooth_scroll_delta, i.modifiers.alt, i.modifiers.shift, i.stable_dt.min(0.05), i.zoom_delta()));
        let (touch, fingers) = ui.input(|i| (i.any_touches(), i.multi_touch()));
        let c = &mut self.camera;
        // One finger looks around and two move, unless they are at a handle.
        let one = touch && fingers.is_none() && self.drag.is_none() && resp.dragged_by(PointerButton::Primary) && !resp.drag_started();
        let d = fingers.map_or(d, |f| f.translation_delta);
        let looking = resp.dragged_by(PointerButton::Secondary);
        let orbit = !c.flat && (alt && resp.dragged_by(PointerButton::Primary) || one);
        let pan = resp.dragged_by(PointerButton::Middle) || c.flat && (looking || one) || shift && looking || fingers.is_some() && self.drag.is_none() && resp.contains_pointer();
        if pan {
            let k = c.distance / self.rect.height().max(1.0) * if c.flat { 1.0 } else { 0.93 };
            c.target += c.rotation() * vec3(-d.x, d.y, 0.0) * k;
        } else if looking || orbit {
            let eye = c.position();
            c.yaw -= d.x * 0.006;
            c.pitch = (c.pitch - d.y * 0.006).clamp(-1.55, 1.55);
            if looking {
                // Turn the head rather than circling the target, and fly with WASD.
                c.target = eye - c.rotation() * Vec3::Z * c.distance;
                let axis = |a, b| ui.input(|i| i.key_down(b) as i32 - i.key_down(a) as i32) as f32;
                let v = vec3(axis(egui::Key::A, egui::Key::D), axis(egui::Key::Q, egui::Key::E), axis(egui::Key::W, egui::Key::S));
                if v != Vec3::ZERO {
                    c.target += c.rotation() * v * dt * (c.distance * 0.8).clamp(2.0, 60.0);
                    ui.ctx().request_repaint();
                }
            }
        }
        if resp.hovered() && (scroll.y != 0.0 || zoom != 1.0) {
            c.distance = (c.distance * (-scroll.y * 0.0022).exp() / zoom).clamp(0.05, 1000.0);
        }
    }

    /// Icons for things that have no shape of their own.
    fn markers(&self, ui: &egui::Ui, ed: &Editor, view: &CameraView, p: &Palette) -> Vec<(Entity, Pos2)> {
        let w = &ed.app.world;
        let mut out = vec![];
        let mut all: Vec<(Entity, Vec3, &str)> = w.query::<(Entity, &GlobalTransform)>().with::<Camera>().iter().map(|(e, g)| (e, g.t, "camera")).collect();
        all.extend(w.query::<(Entity, &GlobalTransform, &Light)>().iter().map(|(e, g, l)| (e, g.t, if l.kind == LightKind::Point { "bulb" } else { "sun" })));
        for (e, at, name) in all {
            if let Some(c) = self.screen(view, at).filter(|c| self.rect.shrink(12.0).contains(*c)) {
                let on = ed.selection.contains(&e);
                let r = Rect::from_center_size(c, evec2(24.0, 24.0));
                ui.painter().add(squircle_shape(r, 8.0, if on { p.accent } else { p.card.gamma_multiply(0.85) }, Stroke::new(1.0, p.line)));
                icon(ui.painter(), r.shrink(4.5), name, if on { Color32::WHITE } else { p.text });
                out.push((e, c));
            }
        }
        out
    }

    /// Draws the gizmo and applies drags. Returns whether the pointer is on it.
    fn gizmo(&mut self, ui: &egui::Ui, ed: &mut Editor, view: &CameraView, resp: &egui::Response, p: &Palette) -> bool {
        let top = ed.top_selection();
        let frame = match &self.drag {
            Some(d) if self.tool != Tool::Move => d.pivot,
            _ => world_affine(&ed.app.world, top[0]),
        };
        let (_, rot, at) = frame.to_scale_rotation_translation();
        let rot = if self.local || self.tool == Tool::Scale { rot } else { Quat::IDENTITY };
        let Some(center) = self.screen(view, at) else { return false };
        let right: Vec3 = view.world.transform_vector3(Vec3::X);
        let per_unit = self.screen(view, at + right).map_or(1.0, |q| q.distance(center)).max(1e-3);
        let len = 92.0 / per_unit;
        let axes = AXES.map(|a| rot * a);
        let forward: Vec3 = view.world.transform_vector3(Vec3::NEG_Z);
        let usable = |i: usize| match self.tool {
            // Handles pointing at the camera cannot be dragged sensibly.
            Tool::Rotate => !self.camera.flat || i == 2,
            _ => axes[i].dot(forward).abs() < 0.97,
        };
        let colors = [Color32::from_rgb(255, 92, 92), Color32::from_rgb(108, 214, 98), Color32::from_rgb(82, 150, 255)];
        let mouse = ui.ctx().pointer_latest_pos().unwrap_or_default();
        // Fingers are thick, and have moved a bit once this is a drag.
        let reach = if ui.input(|i| i.any_touches()) { 24.0 } else { 0.0 };

        // Screen shapes of all handles.
        let mut lines: Vec<(Handle, Vec<Pos2>)> = vec![];
        for i in (0..3).filter(|i| usable(*i)) {
            if self.tool == Tool::Rotate {
                let (u, v) = (axes[(i + 1) % 3], axes[(i + 2) % 3]);
                let ring = |k: i32| {
                    let (s, c) = (k as f32 / 64.0 * std::f32::consts::TAU).sin_cos();
                    at + (u * c + v * s) * len * 0.9
                };
                // Only the half facing the camera, so rings do not hide each other.
                let mut run = vec![];
                for k in 0..=64 {
                    let q = ring(k);
                    let front = self.camera.flat || (q - at).dot(forward) < 0.12 * len;
                    match self.screen(view, q).filter(|_| front) {
                        Some(s) => run.push(s),
                        None if run.len() > 1 => lines.push((i, std::mem::take(&mut run))),
                        None => run.clear(),
                    }
                }
                if run.len() > 1 {
                    lines.push((i, run));
                }
            } else if let Some(tip) = self.screen(view, at + axes[i] * len) {
                lines.push((i, vec![center + (tip - center) * 0.16, tip]));
            }
        }
        let mut quads: Vec<(Handle, Vec<Pos2>)> = vec![];
        if self.tool == Tool::Move {
            for i in (0..3).filter(|i| axes[*i].dot(forward).abs() > 0.2) {
                let (u, v) = (axes[(i + 1) % 3] * len, axes[(i + 2) % 3] * len);
                let q: Vec<Pos2> = [(0.28, 0.28), (0.5, 0.28), (0.5, 0.5), (0.28, 0.5)].iter().filter_map(|(a, b)| self.screen(view, at + u * *a + v * *b)).collect();
                if q.len() == 4 {
                    quads.push((3 + i, q));
                }
            }
        }

        // What the pointer is on. The most specific target wins.
        let mut hover = self.drag.as_ref().map(|d| d.handle);
        if hover.is_none() && resp.hovered() {
            let quad = |q: &[Pos2]| {
                let side = |i: usize| {
                    let (a, b) = (q[i], q[(i + 1) % 4]);
                    (b.x - a.x) * (mouse.y - a.y) - (b.y - a.y) * (mouse.x - a.x) > 0.0
                };
                (1..4).all(|i| side(i) == side(0))
            };
            let near = |l: &[Pos2]| l.windows(2).map(|s| dist_to_segment(mouse, s[0], s[1])).fold(f32::MAX, f32::min);
            if self.tool != Tool::Rotate && center.distance(mouse) < 11.0 + reach * 0.5 {
                hover = Some(6);
            }
            hover = hover.or_else(|| quads.iter().find(|(_, q)| quad(q)).map(|q| q.0)).or_else(|| {
                let best = lines.iter().map(|(h, l)| (*h, near(l))).min_by(|a, b| a.1.total_cmp(&b.1));
                best.filter(|b| b.1 < 8.0 + reach).map(|b| b.0)
            });
        }

        let painter = ui.painter_at(self.rect);
        for (h, q) in quads {
            let c = colors[h - 3];
            painter.add(Shape::convex_polygon(q, c.gamma_multiply(if hover == Some(h) { 0.75 } else { 0.3 }), Stroke::new(1.0, c)));
        }
        for (h, l) in lines {
            let on = hover == Some(h);
            let color = if on { p.yellow } else { colors[h] };
            let stroke = Stroke::new(if on { 3.6 } else { 2.6 }, color);
            let tip = l[l.len() - 1];
            let dir = (tip - l[0]).normalized();
            painter.add(Shape::line(l, stroke));
            match self.tool {
                Tool::Move => {
                    let side = dir.rot90() * 5.0;
                    painter.add(Shape::convex_polygon(vec![tip + dir * 11.0, tip + side, tip - side], color, Stroke::new(1.0, color)));
                }
                Tool::Scale => drop(painter.add(squircle_shape(Rect::from_center_size(tip, evec2(11.0, 11.0)), 3.0, color, Stroke::NONE))),
                Tool::Rotate => {}
            }
        }
        if self.tool != Tool::Rotate {
            let on = hover == Some(6);
            painter.add(squircle_shape(Rect::from_center_size(center, evec2(12.0, 12.0)), 4.0, if on { p.yellow } else { Color32::from_gray(235) }, Stroke::new(1.0, Color32::from_black_alpha(120))));
        }

        // Dragging.
        let ray = view.ray(self.unit(mouse));
        let plane = |h: Handle| if h == 6 { forward } else { axes[h % 3] };
        if resp.drag_started_by(PointerButton::Primary)
            && !ui.input(|i| i.modifiers.alt)
            && let Some(h) = hover
        {
            let w = &ed.app.world;
            self.drag = Some(Drag {
                handle: h,
                pivot: frame,
                along: if h < 3 { closest_on_line(at, axes[h], ray) } else { 0.0 },
                point: on_plane(at, plane(h), ray).unwrap_or(at),
                mouse,
                start: top.iter().map(|e| (*e, world_affine(w, *e), w.get::<Transform>(*e).copied().unwrap_or_default())).collect(),
            });
        }
        if let Some(d) = &self.drag {
            if !ui.input(|i| i.pointer.primary_down()) {
                self.drag = None;
                ed.end_merge();
                return true;
            }
            let snap = self.snap != ui.input(|i| i.modifiers.command);
            let origin: Vec3 = d.pivot.translation.into();
            let h = d.handle;
            let step = |v: f32, s: f32| if snap { round_to(v, s) } else { v };
            let moved = match self.tool {
                Tool::Move => {
                    let by = if h < 3 {
                        axes[h] * step(closest_on_line(origin, axes[h], ray) - d.along, 0.25)
                    } else {
                        let by = on_plane(origin, plane(h), ray).map_or(Vec3::ZERO, |q| q - d.point);
                        if snap { axes.iter().map(|a| *a * round_to(by.dot(*a), 0.25)).sum() } else { by }
                    };
                    Some(Affine3A::from_translation(by))
                }
                Tool::Rotate => on_plane(origin, axes[h], ray).map(|q| {
                    let (a, b) = ((d.point - origin).normalize_or_zero(), (q - origin).normalize_or_zero());
                    let angle = step(a.cross(b).dot(axes[h]).atan2(a.dot(b)), 15f32.to_radians());
                    Affine3A::from_translation(origin) * Affine3A::from_quat(Quat::from_axis_angle(axes[h], angle)) * Affine3A::from_translation(-origin)
                }),
                Tool::Scale => None,
            };
            let factor = if h < 3 { closest_on_line(origin, axes[h], ray) / d.along.max(1e-4) } else { 1.0 + (mouse.x - d.mouse.x) * 0.01 };
            let factor = step(factor, 0.1);
            let label = t([k("Move"), k("Rotate"), k("Scale")][self.tool as usize]);
            let start: Vec<_> = d.start.iter().map(|s| (s.0, s.1, s.2)).collect();
            ed.change(label, Some(0x617a), |ed| {
                let w = &mut ed.app.world;
                for (e, a, t) in start {
                    match moved {
                        Some(m) => set_world_affine(w, e, m * a),
                        None => {
                            if let Some(out) = w.get_mut::<Transform>(e).filter(|_| moved.is_none() && ray.1.is_finite()) {
                                out.scale = if h < 3 { t.scale + AXES[h] * t.scale * (factor - 1.0) } else { t.scale * factor };
                            }
                        }
                    }
                }
            });
            return true;
        }
        hover.is_some()
    }

    /// Passes egui's input on to the running game.
    fn game_input(&self, ui: &egui::Ui, ed: &mut Editor, resp: &egui::Response) {
        if self.asleep {
            return;
        }
        if resp.clicked() || resp.drag_started() {
            resp.request_focus();
        }
        let focus = resp.has_focus() && ed.mode == Mode::Play;
        if focus {
            // Otherwise arrow keys and Tab would move the focus to other widgets.
            ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false }));
        }
        let scale = ui.ctx().pixels_per_point();
        let input = ed.app.world.resource_or_default::<Input>();
        input.viewport = vec2(self.rect.width(), self.rect.height()) * scale;
        if !focus {
            input.release_all();
            return;
        }
        ui.input(|i| {
            for e in &i.raw.events {
                match e {
                    egui::Event::Text(s) => input.text += s,
                    egui::Event::Key { key: egui::Key::Backspace, pressed: true, .. } => input.text.push('\u{8}'),
                    egui::Event::Key { key: egui::Key::Enter, pressed: true, .. } => input.text.push('\n'),
                    _ => {}
                }
                match e {
                    egui::Event::Key { key, physical_key, pressed, repeat: false, .. } => {
                        if let Some(k) = game_key(physical_key.unwrap_or(*key)) {
                            input.keys.set(k as u32, *pressed);
                        }
                    }
                    egui::Event::PointerButton { button, pressed, .. } => {
                        let b = match button {
                            PointerButton::Primary => 0,
                            PointerButton::Secondary => 1,
                            PointerButton::Middle => 2,
                            _ => continue,
                        };
                        input.mouse.set(b, *pressed && resp.hovered());
                    }
                    egui::Event::MouseWheel { delta, .. } => input.scroll += vec2(delta.x, delta.y),
                    _ => {}
                }
            }
            for (key, on) in [(Key::ShiftLeft, i.modifiers.shift), (Key::ControlLeft, i.modifiers.ctrl), (Key::AltLeft, i.modifiers.alt)] {
                input.keys.set(key as u32, on);
            }
            if let Some(p) = i.pointer.latest_pos() {
                let p = (p - self.rect.min) * scale;
                input.cursor_delta += vec2(p.x, p.y) - input.cursor;
                input.cursor = vec2(p.x, p.y);
            }
        });
    }

    /// Lines drawn into the scene: grid, selection, colliders, camera frustums.
    pub fn overlay(&self, ed: &Editor, r: &Renderer) -> Overlay {
        let mut o = Overlay::default();
        if !self.shows_game(ed) {
            if self.grid {
                grid(&mut o, &self.camera);
            }
            decorate(&mut o, ed, r, self.colliders);
        }
        o
    }
}

fn grid(o: &mut Overlay, c: &EditorCamera) {
    let step = 10f32.powf((c.distance * 0.12).log10().ceil()).max(0.1);
    let (u, v) = if c.flat { (Vec3::X, Vec3::Y) } else { (Vec3::X, Vec3::Z) };
    let center = (round_to(c.target.dot(u), step * 10.0), round_to(c.target.dot(v), step * 10.0));
    const N: i32 = 40;
    for i in -N..=N {
        let k = i as f32 * step;
        for (along, across, ca, cc) in [(u, v, center.0, center.1), (v, u, center.1, center.0)] {
            let at = cc + k;
            let major = (at / step).round() as i32 % 10 == 0;
            let color = if at.abs() < step * 0.01 {
                if along == Vec3::X { Color::rgb(0.45, 0.14, 0.14) } else { Color::rgb(0.14, 0.2, 0.5) }
            } else {
                Color([0.45, 0.48, 0.55, if major { 0.3 } else { 0.1 }])
            };
            let end = N as f32 * step;
            o.line(across * at + along * (ca - end), across * at + along * (ca + end), color, false);
        }
    }
}

/// Outlines what is selected. Also used in the headset.
pub fn decorate(o: &mut Overlay, ed: &Editor, r: &Renderer, colliders: bool) {
    let w = &ed.app.world;
    let (sel, col) = (Color::rgb(0.24, 0.61, 1.0), Color::rgb(0.3, 0.85, 0.45));
    for &e in &ed.selection {
        let a = world_affine(w, e);
        let place = |c: Vec3, s: Vec3| a * Affine3A::from_scale_rotation_translation(s, Quat::IDENTITY, c);
        if let Some((c, s)) = r.mesh_box(w, e) {
            o.cube(&place(c, s * 1.01), sel, false);
        }
        if let Some(p) = w.get::<UiPlace>(e) {
            o.cube(&(p.affine(w) * Affine3A::from_scale(p.size.extend(0.0))), sel, true);
        } else if let Some(s) = w.get::<Sprite>(e) {
            o.cube(&place(Vec3::ZERO, s.size.extend(0.0)), sel, false);
        }
        if let Some(c) = w.get::<Camera>(e) {
            let v = CameraView::from_camera(&Camera { far: 3.0, near: 0.2, ..*c }, a, 16.0 / 9.0);
            let p = |x: f32, y: f32, far: bool| {
                let (q, d) = v.ray(vec2(x, y));
                q + d * if far { 1.6 } else { 0.0 }
            };
            let k = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
            for i in 0..4 {
                let (a, b) = (k[i], k[(i + 1) % 4]);
                o.line(p(a.0, a.1, true), p(b.0, b.1, true), sel, false);
                o.line(p(a.0, a.1, false), p(a.0, a.1, true), sel, false);
            }
        }
        if let Some(l) = w.get::<Light>(e) {
            let t: Vec3 = a.translation.into();
            if l.kind == LightKind::Point {
                for q in [Quat::IDENTITY, Quat::from_rotation_y(1.571), Quat::from_rotation_x(1.571)] {
                    o.circle(&Affine3A::from_rotation_translation(q, t), l.range, sel, false);
                }
            } else {
                let d = a.transform_vector3(Vec3::NEG_Z).normalize_or_zero();
                o.line(t, t + d * 2.0, Color::rgb(1.0, 0.8, 0.3), true);
            }
        }
        if !colliders {
            continue;
        }
        if let Some(c) = w.get::<Collider>(e) {
            match c.shape {
                Shape3::Box => o.cube(&place(c.offset, c.size * 1.02), col, false),
                Shape3::Sphere => {
                    for q in [Quat::IDENTITY, Quat::from_rotation_y(1.571), Quat::from_rotation_x(1.571)] {
                        o.circle(&(place(c.offset, Vec3::ONE) * Affine3A::from_quat(q)), c.size.x * 0.505, col, false);
                    }
                }
                Shape3::Capsule => {
                    let (rad, half) = (c.size.x * 0.505, (c.size.y * 0.5 - c.size.x * 0.5).max(0.0));
                    for y in [-half, half] {
                        o.circle(&(place(c.offset + Vec3::Y * y, Vec3::ONE) * Affine3A::from_rotation_x(1.571)), rad, col, false);
                    }
                    for d in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
                        let q = |y: f32| a.transform_point3(c.offset + d * rad + Vec3::Y * y);
                        o.line(q(-half - rad * 0.5), q(half + rad * 0.5), col, false);
                    }
                }
                _ => {}
            }
        }
        if let Some(c) = w.get::<Collider2D>(e) {
            match c.shape {
                Shape2D::Circle => o.circle(&place(c.offset.extend(0.0), Vec3::ONE), c.size.x * 0.5, col, true),
                _ => o.cube(&place(c.offset.extend(0.0), c.size.extend(0.0)), col, true),
            }
        }
    }
}
use dumb_engine::Shape as Shape3;

/// The entity to select when something was hit: the outermost placed scene it is in, or itself if
/// something in that scene is selected already.
pub fn owner(w: &World, e: Entity, selection: &[Entity]) -> Entity {
    match instance_of(w, e) {
        Some((i, _)) if !selection.iter().any(|s| *s == i || instance_of(w, *s).is_some_and(|x| x.0 == i)) => i,
        _ => e,
    }
}

/// Adds the right kind of entity for an asset.
pub fn add_asset(ed: &mut Editor, path: &str, at: Vec3) {
    let name = path.rsplit('/').next().unwrap_or(path).split('.').next().unwrap_or(path).to_string();
    let kind = path.rsplit('.').next().unwrap_or("").to_lowercase();
    match kind.as_str() {
        "glb" | "gltf" | "dmesh" => drop(ed.spawn(&name, None, at, |w, e| {
            let mesh = w.asset(path);
            w.insert(e, MeshRenderer { mesh, ..Default::default() });
        })),
        "png" | "jpg" | "jpeg" => drop(ed.spawn(&name, None, at, |w, e| {
            let texture = w.asset(path);
            w.insert(e, Sprite { texture, ..Default::default() });
        })),
        "svg" => {
            // As high as one unit, in the picture's proportions.
            let v = dumb_render::VectorImage::load(&ed.app.world, path).ok().map_or(Vec2::ONE, |v| v.0.size);
            _ = ed.spawn(&name, None, at, |w, e| {
                let texture = w.asset(path);
                w.insert(e, Sprite { texture, size: v / v.y.max(1e-6), ..Default::default() });
            });
        }
        "ttf" | "otf" => drop(ed.spawn(&name, None, at, |w, e| {
            let (font, value) = (w.asset(path), w.intern(&name));
            w.insert(e, Text { font, value, ..Default::default() });
        })),
        "scene" => _ = ed.place_scene(path, None, at),
        "circuit" => {
            if let Some(&e) = ed.selection.first() {
                ed.change(t("Attach circuit"), None, |ed| {
                    let graph = ed.app.world.asset(path);
                    ed.app.world.insert(e, Circuit { graph, enabled: true });
                });
            }
        }
        "shader" => {
            if let Some(&e) = ed.selection.first().filter(|e| ed.app.world.get::<MeshRenderer>(**e).is_some()) {
                ed.change(t("Attach shader"), None, |ed| {
                    let shader = ed.app.world.asset(path);
                    if let Some(m) = ed.app.world.get_mut::<MeshRenderer>(e) {
                        m.shader = shader;
                    }
                });
            }
        }
        _ => {}
    }
}

fn game_key(k: egui::Key) -> Option<Key> {
    use egui::Key as K;
    let n = k.name();
    let name = match k {
        K::ArrowUp => "ArrowUp".into(),
        K::ArrowDown => "ArrowDown".into(),
        K::ArrowLeft => "ArrowLeft".into(),
        K::ArrowRight => "ArrowRight".into(),
        _ if n.len() == 1 && n.as_bytes()[0].is_ascii_alphabetic() => format!("Key{n}"),
        _ if n.len() == 1 && n.as_bytes()[0].is_ascii_digit() => format!("Digit{n}"),
        _ => n.to_string(),
    };
    Key::from_name(&name).or_else(|| Key::from_name(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_maths() {
        // A ray passing over x = 2 is closest to the X axis there.
        assert!((closest_on_line(Vec3::ZERO, Vec3::X, (vec3(2.0, 5.0, 1.0), Vec3::NEG_Y)) - 2.0).abs() < 1e-5);
        assert_eq!(on_plane(Vec3::ZERO, Vec3::Y, (vec3(1.0, 2.0, 3.0), Vec3::NEG_Y)), Some(vec3(1.0, 0.0, 3.0)));
        assert_eq!(on_plane(Vec3::ZERO, Vec3::Y, (vec3(1.0, 2.0, 3.0), Vec3::Y)), None);
    }

    #[test]
    fn keys_reach_the_game() {
        for (e, g) in [(egui::Key::W, "W"), (egui::Key::Space, "Space"), (egui::Key::ArrowUp, "ArrowUp"), (egui::Key::Num1, "1")] {
            assert!(game_key(e).is_some(), "{g}");
        }
    }
}
