//! Keys of a real keyboard for the interfaces in the headset, which are not in any window. This does what
//! `egui-winit` does for the desktop.

use dumb_runtime::KeyPress;
use egui::{Event, Key, Modifiers};
use winit::keyboard::KeyCode;

#[derive(Default)]
pub struct Typist {
    /// Shift, Ctrl, Alt and Command, each left and right.
    held: [bool; 8],
}

impl Typist {
    /// Whether the keys held make a shortcut out of letters.
    pub fn command(&self) -> bool {
        self.modifiers().command
    }

    fn modifiers(&self) -> Modifiers {
        let on = |i: usize| self.held[i] || self.held[i + 1];
        let mac = cfg!(target_os = "macos");
        // The right Alt key is for more letters on many layouts.
        Modifiers { alt: self.held[4], ctrl: on(2), shift: on(0), mac_cmd: mac && on(6), command: if mac { on(6) } else { on(2) } }
    }

    /// `clipboard` is asked when something is pasted.
    pub fn events(&mut self, k: &KeyPress, clipboard: impl FnOnce() -> String) -> Vec<Event> {
        use KeyCode::*;
        if let Some(i) = [ShiftLeft, ShiftRight, ControlLeft, ControlRight, AltLeft, AltRight, SuperLeft, SuperRight].iter().position(|c| Some(*c) == k.code) {
            self.held[i] = k.pressed;
            return vec![Event::ModifiersChanged(self.modifiers())];
        }
        let modifiers = self.modifiers();
        let named = k.code.map(|c| format!("{c:?}"));
        let physical_key = named.as_ref().and_then(|n| Key::from_name(n.strip_prefix("Key").or(n.strip_prefix("Digit")).unwrap_or(n)));
        // What the layout says, but where it has other letters, shortcuts are where they are on the American one.
        let key = Key::from_name(&k.text.to_uppercase()).or(physical_key);
        let mut out = vec![];
        if let Some(key) = key {
            let only = modifiers.command && !modifiers.shift && !modifiers.alt;
            match key {
                Key::C if only && k.pressed => return vec![Event::Copy],
                Key::X if only && k.pressed => return vec![Event::Cut],
                Key::V if only && k.pressed => return Some(clipboard()).filter(|t| !t.is_empty()).map(Event::Paste).into_iter().collect(),
                _ => out.push(Event::Key { key, physical_key, pressed: k.pressed, repeat: k.repeat, modifiers }),
            }
        }
        if k.pressed && !k.text.is_empty() && !modifiers.command && !modifiers.ctrl {
            out.push(Event::Text(k.text.clone()));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_shortcuts() {
        let mut t = Typist::default();
        let mut go = |code, text: &str, pressed| t.events(&KeyPress { code: Some(code), text: text.into(), pressed, repeat: false }, || "clip".into());
        assert!(matches!(&go(KeyCode::KeyQ, "a", true)[..], [Event::Key { key: Key::A, physical_key: Some(Key::Q), .. }, Event::Text(s)] if s == "a"), "French");
        assert!(matches!(&go(KeyCode::Backspace, "", true)[..], [Event::Key { key: Key::Backspace, .. }]));
        assert!(matches!(&go(KeyCode::Digit1, "1", false)[..], [Event::Key { key: Key::Num1, pressed: false, .. }]));
        assert!(matches!(&go(KeyCode::ArrowLeft, "", true)[..], [Event::Key { key: Key::ArrowLeft, .. }]));

        go(KeyCode::ControlLeft, "", true);
        assert!(matches!(&go(KeyCode::KeyS, "s", true)[..], [Event::Key { key: Key::S, modifiers, .. }] if modifiers.command), "no text with Ctrl");
        assert!(matches!(&go(KeyCode::KeyV, "v", true)[..], [Event::Paste(s)] if s == "clip"));
        assert!(matches!(&go(KeyCode::KeyC, "\u{441}", true)[..], [Event::Copy]), "Russian");
        go(KeyCode::ControlLeft, "", false);
        go(KeyCode::ShiftRight, "", true);
        assert!(matches!(&go(KeyCode::KeyA, "A", true)[..], [Event::Key { key: Key::A, modifiers, .. }, Event::Text(s)] if s == "A" && modifiers.shift));
        go(KeyCode::ShiftRight, "", false);
        go(KeyCode::AltRight, "", true);
        assert!(matches!(&go(KeyCode::KeyQ, "@", true)[..], [.., Event::Text(s)] if s == "@"));
    }
}
