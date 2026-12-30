//! A keyboard to type on in the headset. OpenXR has no way to ask SteamVR for its own, so this one is
//! drawn like the rest of the interface, which also makes it work with every runtime. On phones it is below the
//! window's interface, since the one of Android only reaches programs written in Java.

use crate::theme::*;
#[cfg(test)]
use dumb_engine::{Vec2, vec2};
use egui::{Align2, Event, FontId, Key, Modifiers, Painter, Pos2, Rect, Stroke, Ui, pos2};

/// Keys with their widths. Longer names are special keys. Each row is `WIDTH` wide.
type Row = &'static [(&'static str, f32)];
const WIDTH: f32 = 11.5;
const NUMBERS: Row = &[("1", 1.0), ("2", 1.0), ("3", 1.0), ("4", 1.0), ("5", 1.0), ("6", 1.0), ("7", 1.0), ("8", 1.0), ("9", 1.0), ("0", 1.0), ("backspace", 1.5)];
const BOTTOM: Row = &[("symbols", 1.5), ("left", 1.0), (" ", 6.0), ("right", 1.0), ("hide", 2.0)];
const LETTERS: [Row; 5] = [
    NUMBERS,
    &[("q", 1.0), ("w", 1.0), ("e", 1.0), ("r", 1.0), ("t", 1.0), ("y", 1.0), ("u", 1.0), ("i", 1.0), ("o", 1.0), ("p", 1.0), ("_", 1.5)],
    &[("a", 1.0), ("s", 1.0), ("d", 1.0), ("f", 1.0), ("g", 1.0), ("h", 1.0), ("j", 1.0), ("k", 1.0), ("l", 1.0), ("enter", 2.5)],
    &[("shift", 1.5), ("z", 1.0), ("x", 1.0), ("c", 1.0), ("v", 1.0), ("b", 1.0), ("n", 1.0), ("m", 1.0), (",", 1.0), (".", 1.0), ("-", 1.0)],
    BOTTOM,
];
const SYMBOLS: [Row; 5] = [
    NUMBERS,
    &[("!", 1.0), ("@", 1.0), ("#", 1.0), ("$", 1.0), ("%", 1.0), ("^", 1.0), ("&", 1.0), ("*", 1.0), ("(", 1.0), (")", 1.0), ("_", 1.5)],
    &[("+", 1.0), ("=", 1.0), ("[", 1.0), ("]", 1.0), ("{", 1.0), ("}", 1.0), ("<", 1.0), (">", 1.0), ("|", 1.0), ("enter", 2.5)],
    &[("`", 1.5), ("~", 1.0), ("\\", 1.0), ("/", 1.0), (":", 1.0), (";", 1.0), ("'", 1.0), ("\"", 1.0), ("?", 1.0), (".", 1.0), ("-", 1.0)],
    BOTTOM,
];

/// Every key with its place, in 0..1.
fn keys(rows: &[Row; 5]) -> impl Iterator<Item = (&'static str, Rect)> {
    let h = 1.0 / rows.len() as f32;
    rows.iter().enumerate().flat_map(move |(y, row)| {
        row.iter().scan(0.0, move |x, (name, w)| {
            let r = Rect::from_min_size(pos2(*x / WIDTH, y as f32 * h), egui::vec2(w / WIDTH, h));
            *x += w;
            Some((*name, r))
        })
    })
}

#[derive(Default)]
pub struct Keyboard {
    /// For the next letter only.
    shift: bool,
    symbols: bool,
    /// The key being held, and when it does its work again.
    held: Option<(&'static str, f64)>,
}

/// Around the keys, in points.
const MARGIN: f32 = 8.0;

impl Keyboard {
    /// Where a letter or special key is, in 0..1 of the whole surface, roughly.
    #[cfg(test)]
    pub fn find(key: &str) -> Option<Vec2> {
        keys(&LETTERS).find(|k| k.0 == key).map(|k| vec2(k.1.center().x, k.1.center().y))
    }

    /// Draws it and returns what was typed. Keys work when they go down, which suits fingertips.
    pub fn ui(&mut self, ui: &mut Ui) -> Vec<Event> {
        let (mouse, down, pressed, time) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.primary_pressed(), i.time));
        self.draw(ui.painter(), ui.max_rect(), mouse, down, pressed, time)
    }

    fn draw(&mut self, paint: &Painter, all: Rect, mouse: Option<Pos2>, down: bool, pressed: bool, time: f64) -> Vec<Event> {
        let p = palette(paint.ctx());
        paint.add(squircle_shape(all.shrink(1.0), 20.0, p.panel, Stroke::new(1.0, p.line)));
        let inner = all.shrink(MARGIN);
        let mut typed = None;
        for (name, r) in keys(if self.symbols { &SYMBOLS } else { &LETTERS }) {
            let r = Rect::from_min_max(inner.lerp_inside(r.min.to_vec2()), inner.lerp_inside(r.max.to_vec2()));
            let over = mouse.is_some_and(|m| r.contains(m));
            if over && pressed {
                typed = Some(name);
                self.held = Some((name, time + 0.5));
            } else if over
                && down
                && ["backspace", "left", "right"].contains(&name)
                && let Some((_, again)) = self.held.as_mut().filter(|h| h.0 == name && time >= h.1)
            {
                *again = time + 0.07;
                typed = Some(name);
            }
            let on = name == "shift" && self.shift;
            let plain = name.len() == 1;
            let fill = if over && down { p.press } else if over { p.hover } else if plain { p.field } else { p.card };
            paint.add(squircle_shape(r.shrink(2.5), 9.0, fill, Stroke::NONE));
            let color = if on { p.accent } else { p.text };
            let text = |s: &str| _ = paint.text(r.center(), Align2::CENTER_CENTER, s, FontId::proportional(19.0), color);
            match name {
                "symbols" => text(if self.symbols { "abc" } else { "#+=" }),
                _ if !plain => icon(paint, Rect::from_center_size(r.center(), egui::Vec2::splat(20.0)), if name == "hide" { "chevron_down" } else { name }, color),
                _ if self.shift => text(&name.to_uppercase()),
                _ => text(name),
            }
        }
        if !down {
            self.held = None;
        }
        typed.map_or(vec![], |k| self.press(k))
    }

    pub fn press(&mut self, name: &str) -> Vec<Event> {
        let key = match name {
            "shift" => {
                self.shift = !self.shift;
                return vec![];
            }
            "symbols" => {
                (self.symbols, self.shift) = (!self.symbols, false);
                return vec![];
            }
            "backspace" => Key::Backspace,
            "enter" => Key::Enter,
            "left" => Key::ArrowLeft,
            "right" => Key::ArrowRight,
            // Fields let go of the focus with it, and lists to choose from close.
            "hide" => Key::Escape,
            _ => {
                let up = std::mem::take(&mut self.shift);
                return vec![Event::Text(if up { name.to_uppercase() } else { name.into() })];
            }
        };
        [true, false].map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }).into()
    }
}

/// The keyboard at the bottom of a touch screen. It takes its touches out of the input before egui sees them, or
/// the text would lose the focus with each of them.
#[derive(Default)]
pub struct TouchKeys {
    keyboard: Keyboard,
    shown: bool,
    /// A real keyboard is used for the text that has the focus now.
    pub hardware: bool,
    /// Of the whole window, in points.
    screen: Option<Rect>,
    at: Option<Pos2>,
    down: bool,
    pressed: bool,
    typed: Vec<Event>,
}

impl TouchKeys {
    fn rect(&self) -> Option<Rect> {
        let mut r = self.screen.filter(|_| self.shown)?;
        r.min.y = r.max.y - (r.width() * 0.44).min(r.height() * 0.5).min(290.0);
        Some(r)
    }

    /// The interface gets the space above it.
    pub fn filter(&mut self, input: &mut egui::RawInput) {
        self.screen = input.screen_rect;
        self.pressed = false;
        let Some(r) = self.rect() else { return };
        input.screen_rect.as_mut().unwrap().max.y = r.min.y;
        input.events.retain(|e| match e {
            Event::PointerButton { pos, pressed: true, .. } if r.contains(*pos) => {
                (self.at, self.down, self.pressed) = (Some(*pos), true, true);
                false
            }
            Event::PointerButton { pressed: false, .. } if self.down => {
                (self.at, self.down) = (None, false);
                false
            }
            Event::PointerMoved(pos) if self.down => {
                self.at = Some(*pos);
                false
            }
            Event::PointerMoved(pos) | Event::Touch { pos, .. } => !r.contains(*pos),
            Event::PointerGone => !self.down,
            _ => true,
        });
        input.events.append(&mut self.typed);
    }

    /// After the interface. Returns whether it needs to be drawn again soon.
    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        let editing = ctx.text_edit_focused();
        self.hardware &= editing;
        if let Some(r) = self.rect() {
            let layer = egui::LayerId::new(egui::Order::Debug, egui::Id::unique("keyboard"));
            let paint = Painter::new(ctx.clone(), layer, r);
            paint.rect_filled(r, 0.0, palette(ctx).window);
            self.typed = self.keyboard.draw(&paint, r, self.at, self.down, self.pressed, ctx.input(|i| i.time));
        }
        let shown = editing && !self.hardware;
        let changed = std::mem::replace(&mut self.shown, shown) != shown;
        if !shown {
            (self.at, self.down) = (None, false);
        }
        changed || self.down || !self.typed.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_on_a_touch_screen_keeps_the_focus() {
        let ctx = egui::Context::default();
        let (mut keys, mut text) = (TouchKeys::default(), String::new());
        let mut frame = |events| {
            let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 800.0))), events, ..Default::default() };
            keys.filter(&mut input);
            let mut out = ctx.clone().run_ui(input, |ui| _ = ui.add(egui::TextEdit::singleline(&mut text)));
            keys.show(&ctx);
            out.textures_delta.clear();
            keys.rect()
        };
        let press = |pos, pressed| vec![Event::PointerMoved(pos), Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
        let field = pos2(30.0, 10.0);
        assert_eq!(frame(vec![]), None);
        frame(press(field, true));
        frame(press(field, false));
        let r = frame(vec![]).expect("shown while a text has the focus");
        let key = |k| r.shrink(MARGIN).lerp_inside(egui::vec2(Keyboard::find(k).unwrap().x, Keyboard::find(k).unwrap().y));
        for k in ["h", "i"] {
            frame(press(key(k), true));
            assert!(frame(press(key(k), false)).is_some(), "it stays");
        }
        frame(press(key("hide"), true));
        frame(press(key("hide"), false));
        assert_eq!(frame(vec![]), None);
        assert_eq!(text, "hi");
    }

    #[test]
    fn rows_are_full_and_all_of_ascii_is_there() {
        for rows in [&LETTERS, &SYMBOLS] {
            rows.iter().for_each(|r| assert_eq!(r.iter().map(|k| k.1).sum::<f32>(), WIDTH, "{r:?}"));
        }
        for c in (' '..='~').filter(|c| !c.is_uppercase()) {
            assert!(keys(&LETTERS).chain(keys(&SYMBOLS)).any(|k| k.0 == c.to_string()), "{c:?}");
        }
    }

    #[test]
    fn shift_is_for_one_letter() {
        let mut k = Keyboard::default();
        let text = |v: Vec<Event>| if let [Event::Text(s)] = &v[..] { s.clone() } else { String::new() };
        assert_eq!(["shift", "a", "a"].map(|n| text(k.press(n))), ["", "A", "a"]);
    }
}
