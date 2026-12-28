//! Edits any component through its reflected fields.

use crate::{tr::*, core::*, theme::*, ui::*};
use dumb_engine::*;
use egui::{Color32, DragValue, Frame, Margin, Rect, RichText, Sense, Stroke, Ui, vec2 as evec2};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Returns whether the user wants to add a component.
pub fn ui(ui: &mut Ui, ed: &mut Editor, files: &[String]) -> bool {
    let p = palette(ui.ctx());
    let Some(&e) = ed.selection.first().filter(|e| ed.app.world.contains(**e)) else {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(t("No Selection")).size(15.0).color(p.dim));
        });
        return false;
    };
    let generated = ed.app.world.has::<Generated>(e);
    let mut add = false;
    Frame::new().inner_margin(Margin { left: 12, right: 12, top: 10, bottom: 2 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            let mut name = ed.app.world.name(e).to_string();
            let edit = egui::TextEdit::singleline(&mut name).hint_text(t("Name")).font(egui::FontId::proportional(14.0)).desired_width(f32::INFINITY);
            if ui.add(edit).changed() {
                ed.change(t("Rename"), Some(key(e, "name")), |ed| {
                    let value = ed.app.world.intern(&name);
                    ed.app.world.insert(e, Name { value });
                });
            }
        });
        if ed.selection.len() > 1 {
            ui.label(RichText::new(tn("{n} selected; changes apply to all of them", ed.selection.len())).small().color(p.dim));
        }
        // Which file this comes from, for placed scenes and what is in them.
        let w = &ed.app.world;
        let from = instance_of(w, e).map_or(e, |i| i.0);
        if let Some(scene) = w.get::<SceneInstance>(from).map(|s| w.str(s.scene.0).to_string()).filter(|s| !s.is_empty()) {
            ui.horizontal(|ui| {
                let text = if generated { tf("Part of {scene}. Changes stay in this scene.", &[("scene", &scene)]) } else { scene.clone() };
                ui.label(RichText::new(text).small().color(p.dim));
                if ui.small_button(t("Open Scene")).clicked() {
                    ed.open_next = Some(format!("assets/{scene}"));
                }
            });
        }
    });
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.scope(|ui| {
            let mut ids = ed.app.world.components_of(e);
            ids.sort_by_key(|i| (ed.app.world.info(*i).name != "Transform", *i));
            for id in ids {
                let info = ed.app.world.info(id);
                if info.transient || matches!(info.name, "Name" | "Parent") {
                    continue;
                }
                component(ui, ed, e, id, files, &p);
            }
            // Of game code that is not built (yet).
            let unknown = ed.app.world.resource::<UnknownComponents>().and_then(|u| u.0.get(&e)).cloned().unwrap_or_default();
            for l in unknown {
                if l.starts_with('%') {
                    continue; // concerns something inside of a placed scene
                }
                section(ui, &p, |ui| {
                    ui.label(RichText::new(l.split(' ').next().unwrap_or("")).strong());
                    ui.label(RichText::new(t("Unknown until the game code that defines it is built.")).small().color(p.dim));
                });
            }
            ui.add_space(4.0);
            ui.vertical_centered(|ui| {
                add = ui.add(egui::Button::new(t("Add Component")).min_size(evec2(150.0, 28.0))).clicked();
            });
            ui.add_space(12.0);
        });
    });
    add
}

pub fn section<R>(ui: &mut Ui, p: &Palette, f: impl FnOnce(&mut Ui) -> R) -> R {
    let frame = Frame::new().fill(p.card).corner_radius(12).inner_margin(Margin::symmetric(11, 9)).outer_margin(Margin::symmetric(8, 2));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        f(ui)
    }).inner
}

fn key(e: Entity, what: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    (e.to_bits(), what).hash(&mut h);
    h.finish()
}

fn component(ui: &mut Ui, ed: &mut Editor, e: Entity, id: u16, files: &[String], p: &Palette) {
    let info = ed.app.world.info(id).clone();
    // What was changed about a placed scene. `Some(None)` means the component was added here.
    let changed_here = ed.app.world.has::<Generated>(e).then(|| ed.overridden(e, id));
    let open_id = ui.scope_id().with(("closed", info.name));
    let mut closed = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    section(ui, p, |ui| {
        ui.horizontal(|ui| {
            let (r, resp) = ui.allocate_exact_size(evec2((ui.available_width() - 30.0).max(40.0), 20.0), Sense::click());
            let ic = component_icon_of(info.name, p);
            icon(ui.painter(), Rect::from_center_size(r.left_center() + evec2(8.0, 0.0), evec2(15.0, 15.0)), ic.0, ic.1);
            let title = ui.painter().text(r.left_center() + evec2(23.0, 0.0), egui::Align2::LEFT_CENTER, spaced(info.split_name().1), egui::FontId::proportional(13.0), p.text);
            let note = if changed_here == Some(None) { t("added here") } else { info.split_name().0 };
            ui.painter_at(r).text(title.right_center() + evec2(7.0, 0.5), egui::Align2::LEFT_CENTER, note, egui::FontId::proportional(10.5), p.dim);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, true, info.name));
            if resp.clicked() {
                closed = !closed;
                ui.data_mut(|d| d.insert_temp(open_id, closed));
            }
            let (r, resp) = ui.allocate_exact_size(evec2(22.0, 20.0), Sense::click());
            icon(ui.painter(), r.shrink(3.0), "dots", if resp.hovered() { p.text } else { p.faint });
            egui::Popup::menu(&resp).show(|ui| {
                let undo = match &changed_here {
                    Some(None) => true,
                    Some(Some(f)) => !f.is_empty(),
                    None => false,
                };
                if undo && ui.button(t("Revert to Scene")).clicked() {
                    ed.revert(e, id);
                }
                if ui.button(t("Reset")).clicked() {
                    apply(ed, &tf("Reset {what}", &[("what", &info.name)]), None, id, |b| b.copy_from_slice(&info.default));
                }
                let model = ed.app.world.get::<ModelMesh>(e).is_some_and(|m| m.component == id as u32);
                if model && ui.button(t("Add Joints")).clicked() {
                    match model_bones(&mut ed.app.world, e) {
                        Ok(b) if b.is_empty() => ed.log(Level::Warn, t("This model has no bones")),
                        Ok(_) => ed.change(t("Add Joints"), None, |ed| ed.app.world.add_joints(e)),
                        Err(m) => ed.log(Level::Error, &m),
                    }
                }
                if info.name != "Transform" && ui.button(t("Remove")).clicked() {
                    let all = ed.selection.clone();
                    ed.change(&tf("Remove {what}", &[("what", &info.name)]), None, |ed| all.iter().for_each(|e| _ = ed.app.world.remove_id(*e, id)));
                }
            });
        });
        if closed || info.fields.is_empty() {
            return;
        }
        ui.add_space(3.0);
        for f in info.fields {
            let Some(b) = ed.app.world.get_raw(e, id) else { return };
            let mut b = b[f.offset..f.offset + f.kind.size()].to_vec();
            let here = matches!(&changed_here, Some(Some(l)) if l.contains(&f.name));
            let changed = ui
                .horizontal(|ui| {
                    let w = (ui.available_width() * 0.36).clamp(60.0, 130.0);
                    let (r, _) = ui.allocate_exact_size(evec2(w, 24.0), Sense::hover());
                    if here {
                        ui.painter().rect_filled(Rect::from_min_size(r.left_center() - evec2(7.0, 6.0), evec2(2.5, 12.0)), 1.0, p.accent);
                    }
                    ui.painter_at(r).text(r.left_center(), egui::Align2::LEFT_CENTER, spaced(f.name), egui::FontId::proportional(12.0), if here { p.text } else { p.dim });
                    field(ui, ed, e, &info, f, &mut b, files, p)
                })
                .inner;
            if changed {
                let range = f.offset..f.offset + f.kind.size();
                apply(ed, &tf("Change {what}", &[("what", &spaced(f.name))]), Some(key(e, (id, f.name))), id, |out| out[range.clone()].copy_from_slice(&b));
            }
        }
    });
}

/// Changes the bytes of a component on everything selected.
fn apply(ed: &mut Editor, label: &str, key: Option<u64>, id: u16, f: impl Fn(&mut [u8])) {
    let all = ed.selection.clone();
    ed.change(label, key, |ed| {
        for e in all {
            if let Some(b) = ed.app.world.get_raw_mut(e, id) {
                f(b);
            }
        }
    });
}

/// `castShadows`, `cast_shadows` and `MeshRenderer` as words.
pub fn spaced(s: &str) -> String {
    let mut o = String::new();
    let mut last = ' ';
    for c in s.chars() {
        if c == '_' {
            o.push(' ');
        } else {
            if c.is_uppercase() && last.is_lowercase() {
                o.push(' ');
            }
            if o.is_empty() { o.extend(c.to_uppercase()) } else { o.push(c) }
        }
        last = c;
    }
    o
}

fn floats(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_ne_bytes(c.try_into().unwrap())).collect()
}
fn put(b: &mut [u8], v: &[f32]) {
    b.chunks_exact_mut(4).zip(v).for_each(|(c, v)| c.copy_from_slice(&v.to_ne_bytes()));
}

/// A row of number fields with coloured axis letters.
fn numbers(ui: &mut Ui, v: &mut [f32], speed: f32, suffix: &str) -> bool {
    let colors = [Color32::from_rgb(240, 96, 96), Color32::from_rgb(104, 196, 96), Color32::from_rgb(90, 148, 250), Color32::from_rgb(200, 200, 200)];
    let n = v.len() as f32;
    // One allocation for all, so that they line up.
    let (row, _) = ui.allocate_exact_size(evec2(ui.available_width(), 24.0), Sense::hover());
    let w = ((row.width() - 4.0 * (n - 1.0)) / n).max(30.0);
    let mut changed = false;
    for (i, v) in v.iter_mut().enumerate() {
        let r = Rect::from_min_size(row.min + evec2(i as f32 * (w + 4.0), 0.0), evec2(w, 24.0));
        // Finer steps for small numbers.
        let s = speed * (v.abs() * 0.05).clamp(0.2, 20.0);
        changed |= ui.place(r, DragValue::new(v).speed(s).max_decimals(3).suffix(suffix)).changed();
        ui.painter().rect_filled(Rect::from_min_size(r.min + evec2(3.0, 7.0), evec2(2.0, 10.0)), 1.0, colors[i]);
    }
    changed
}

/// Assets that fit a field, judged by its name and component.
fn fits(info: &ComponentInfo, f: &FieldInfo) -> (&'static [&'static str], &'static [&'static str]) {
    match (info.name, f.name) {
        (_, "mesh") => (&["glb", "gltf", "dmesh"], &["builtin:cube", "builtin:sphere", "builtin:capsule", "builtin:cylinder", "builtin:plane", "builtin:quad"]),
        (_, "texture") => (&["png", "jpg", "jpeg", "svg"], &[]),
        (_, "font") => (&["ttf", "otf", "ttc"], &[]),
        ("Circuit", _) => (&["circuit"], &[]),
        ("MeshRenderer", "shader") => (&["shader"], &[]),
        ("SceneInstance", _) => (&["scene"], &[]),
        _ => (&[], &[]),
    }
}

#[allow(clippy::too_many_arguments)]
fn field(ui: &mut Ui, ed: &mut Editor, e: Entity, info: &ComponentInfo, f: &FieldInfo, b: &mut [u8], files: &[String], p: &Palette) -> bool {
    let wide = ui.available_width();
    let u = |b: &[u8]| u32::from_ne_bytes(b[..4].try_into().unwrap());
    match f.kind {
        FieldKind::F32 => {
            let mut v = floats(b)[0];
            let unit = matches!(f.name, "metallic" | "roughness" | "restitution");
            let changed = if unit {
                ui.spacing_mut().slider_width = (wide - 58.0).max(40.0);
                ui.add(egui::Slider::new(&mut v, 0.0..=1.0).max_decimals(3)).changed()
            } else {
                let speed = (v.abs() * 0.01).max(0.01);
                ui.add_sized([wide, 22.0], DragValue::new(&mut v).speed(speed).max_decimals(4)).changed()
            };
            put(b, &[v]);
            changed
        }
        FieldKind::I32 => {
            let mut v = u(b) as i32;
            let c = ui.add_sized([wide, 22.0], DragValue::new(&mut v).speed(0.1)).changed();
            b.copy_from_slice(&v.to_ne_bytes());
            c
        }
        FieldKind::U32 => {
            let mut v = u(b);
            let c = ui.add_sized([wide, 22.0], DragValue::new(&mut v).speed(0.1)).changed();
            b.copy_from_slice(&v.to_ne_bytes());
            c
        }
        FieldKind::Bool => {
            let mut v = b[0] != 0;
            let c = switch(ui, &mut v, f.name, p);
            b[0] = v as u8;
            c
        }
        FieldKind::Vec2 | FieldKind::Vec3 | FieldKind::Vec4 => {
            let mut v = floats(b);
            let c = numbers(ui, &mut v, 0.05, "");
            put(b, &v);
            c
        }
        FieldKind::Quat => {
            let q = Quat::from_slice(&floats(b)).normalize();
            // What is typed is kept while it still describes the same rotation, since angles jump around
            // when they are calculated back from a quaternion.
            let id = ui.scope_id().with(("euler", e.to_bits(), info.name, f.name));
            let known = ui.data(|d| d.get_temp::<[f32; 3]>(id)).filter(|v| quat(*v).dot(q).abs() > 0.99999);
            let mut v = known.unwrap_or_else(|| {
                let (y, x, z) = q.to_euler(EulerRot::YXZ);
                [x, y, z].map(|a| (a.to_degrees() * 100.0).round() / 100.0 + 0.0)
            });
            let c = numbers(ui, &mut v, 1.0, "°");
            if c {
                ui.data_mut(|d| d.insert_temp(id, v));
                put(b, &quat(v).to_array());
            }
            c
        }
        FieldKind::Color => {
            let mut v: [f32; 4] = floats(b).try_into().unwrap();
            ui.spacing_mut().interact_size = evec2(46.0, 22.0);
            let c = ui.color_edit_button_rgba_unmultiplied(&mut v).changed();
            put(b, &v);
            let hex = Color32::from(egui::Rgba::from_rgb(v[0].min(1.0), v[1].min(1.0), v[2].min(1.0)));
            ui.label(RichText::new(format!("#{:02X}{:02X}{:02X}", hex.r(), hex.g(), hex.b())).monospace().size(11.5).color(p.dim));
            c
        }
        FieldKind::Str => {
            let mut s = ed.app.world.str(Str(u(b))).to_string();
            let c = ui.add(egui::TextEdit::singleline(&mut s).desired_width(f32::INFINITY)).changed();
            if c {
                b.copy_from_slice(&ed.app.world.intern(&s).0.to_ne_bytes());
            }
            c
        }
        FieldKind::Asset => {
            let mut s = ed.app.world.str(Str(u(b))).to_string();
            let before = s.clone();
            let (exts, builtin) = fits(info, f);
            let shown = if s.is_empty() { t("None") } else { s.rsplit(['/', ':']).next().unwrap() }.to_string();
            let circuit = s.ends_with(".circuit") || s.ends_with(".shader");
            if circuit {
                ui.spacing_mut().item_spacing.x = 4.0;
                if icon_button(ui, "circuit", false, t("Open the circuit")).clicked() {
                    ed.open_next = Some(format!("assets/{s}"));
                }
            }
            let r = egui::ComboBox::from_id_salt((info.name, f.name)).width(wide - if circuit { 40.0 } else { 8.0 }).selected_text(shown).height(300.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut s, String::new(), t("None"));
                for n in builtin {
                    ui.selectable_value(&mut s, n.to_string(), n.trim_start_matches("builtin:"));
                }
                for a in files.iter().filter_map(|f| f.strip_prefix("assets/")) {
                    let ext = a.rsplit('.').next().unwrap_or("").to_lowercase();
                    if exts.is_empty() || exts.contains(&ext.as_str()) {
                        ui.selectable_value(&mut s, a.into(), a);
                    }
                }
            });
            if r.response.dnd_hover_payload::<String>().is_some() {
                ui.painter().rect_stroke(r.response.rect, 8.0, Stroke::new(1.5, p.accent), egui::StrokeKind::Inside);
            }
            if let Some(d) = r.response.dnd_release_payload::<String>() {
                s = (*d).clone();
            }
            if s != before {
                b.copy_from_slice(&ed.app.world.intern(&s).0.to_ne_bytes());
            }
            s != before
        }
        FieldKind::Entity => {
            let v = Entity { index: u(b), generation: u(&b[4..]) };
            let mut n = v;
            let label = |w: &World, e: Entity| match w.name(e) {
                _ if !w.contains(e) => t("None").to_string(),
                "" => tf("Entity {n}", &[("n", &e.index)]),
                s => s.to_string(),
            };
            let r = egui::ComboBox::from_id_salt((info.name, f.name)).width(wide - 8.0).selected_text(label(&ed.app.world, v)).show_ui(ui, |ui| {
                ui.selectable_value(&mut n, Entity::NONE, t("None"));
                for o in ed.app.world.entities() {
                    ui.selectable_value(&mut n, o, label(&ed.app.world, o));
                }
            });
            if let Some(d) = r.response.dnd_release_payload::<Entity>() {
                n = *d;
            }
            b[..4].copy_from_slice(&n.index.to_ne_bytes());
            b[4..].copy_from_slice(&n.generation.to_ne_bytes());
            n != v
        }
        FieldKind::Enum(names) => {
            let v = u(b);
            let mut n = v;
            if names.len() <= 3 && names.iter().map(|n| n.len()).sum::<usize>() < 22 {
                segmented(ui, names, &mut n, wide, p);
            } else {
                egui::ComboBox::from_id_salt((info.name, f.name)).width(wide - 8.0).selected_text(*names.get(v as usize).unwrap_or(&"?")).show_ui(ui, |ui| {
                    names.iter().enumerate().for_each(|(i, s)| drop(ui.selectable_value(&mut n, i as u32, *s)));
                });
            }
            b.copy_from_slice(&n.to_ne_bytes());
            n != v
        }
    }
}

fn quat(deg: [f32; 3]) -> Quat {
    let [x, y, z] = deg.map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, y, x, z)
}

/// An on/off switch.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str, p: &Palette) -> bool {
    let (r, resp) = ui.allocate_exact_size(evec2(34.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *on, name));
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    ui.painter().rect_filled(r, 10.0, egui::lerp(egui::Rgba::from(p.press)..=egui::Rgba::from(p.accent), t));
    let knob = Rect::from_center_size(egui::pos2(egui::lerp(r.left() + 10.0..=r.right() - 10.0, t), r.center().y), evec2(16.0, 16.0));
    ui.painter().rect_filled(knob, 8.0, Color32::WHITE);
    resp.clicked()
}

/// A few exclusive choices side by side.
pub fn segmented(ui: &mut Ui, names: &[&str], v: &mut u32, width: f32, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(evec2(width, 22.0), Sense::hover());
    ui.painter().rect_filled(r, 8.0, p.field);
    let w = r.width() / names.len() as f32;
    for (i, n) in names.iter().enumerate() {
        let c = Rect::from_min_size(r.min + evec2(w * i as f32, 0.0), evec2(w, r.height()));
        let resp = ui.interact(c, ui.scope_id().with(("seg", i, r.top() as i32)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, *v == i as u32, *n));
        if resp.clicked() {
            *v = i as u32;
        }
        let on = *v == i as u32;
        if on {
            ui.painter().rect_filled(c.shrink(2.0), 6.0, p.press);
        }
        ui.painter().text(c.center(), egui::Align2::CENTER_CENTER, n, egui::FontId::proportional(11.5), if on { p.text } else { p.dim });
    }
}
