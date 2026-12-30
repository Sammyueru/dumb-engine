//! Keyboards, as windows report them, and for headsets on Linux as the kernel does.
//!
//! In a headset, no window needs to have the focus, and games there have no window at all. On the Steam Frame
//! that means that gamescope gives the keys to some other program. [`Keyboards`] reads them where they come from.

use dumb_engine::{Input, Key};
use winit::{
    event::{ElementState, KeyEvent},
    keyboard::{Key as Logical, KeyCode, NamedKey, PhysicalKey},
};

/// A key that was pressed or let go.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyPress {
    /// Where it is on the keyboard.
    pub code: Option<KeyCode>,
    /// What it types with the layout and Shift, if anything. This does not look at Ctrl.
    pub text: String,
    pub pressed: bool,
    /// Still pressed.
    pub repeat: bool,
}

impl From<&KeyEvent> for KeyPress {
    fn from(e: &KeyEvent) -> Self {
        let text = match &e.logical_key {
            Logical::Character(s) => s.to_string(),
            Logical::Named(NamedKey::Space) => " ".into(),
            _ => String::new(),
        };
        let code = if let PhysicalKey::Code(c) = e.physical_key { Some(c) } else { None };
        KeyPress { code, text, pressed: e.state == ElementState::Pressed, repeat: e.repeat }
    }
}

impl KeyPress {
    /// For a running game.
    pub fn apply(&self, input: &mut Input) {
        if !self.repeat && let Some(k) = self.code.and_then(|c| Key::from_name(&format!("{c:?}"))) {
            input.keys.set(k as u32, self.pressed);
        }
        if self.pressed {
            input.text += match self.code {
                Some(KeyCode::Backspace) => "\u{8}",
                Some(KeyCode::Enter | KeyCode::NumpadEnter) => "\n",
                _ if [Key::ControlLeft, Key::ControlRight].iter().any(|k| input.key(*k)) => "",
                _ => &self.text,
            };
        }
    }
}

#[cfg(all(target_os = "linux", feature = "xr"))]
pub use linux::Keyboards;

#[cfg(all(target_os = "linux", feature = "xr"))]
mod linux {
    use super::*;
    use std::{
        collections::HashMap,
        fs::File,
        io::Read,
        os::unix::fs::OpenOptionsExt,
        sync::mpsc::{Receiver, Sender, channel},
        time::{Duration, Instant},
    };
    use winit::platform::scancode::PhysicalKeyExtScancode;
    use xkbcommon_dl as xkb;

    /// `struct input_event`: the time, a type, a code and a value.
    const EVENT: usize = 2 * size_of::<usize>() + 8;
    /// The same on all architectures that anyone has a headset for.
    const O_NONBLOCK: i32 = 0o4000;
    /// How often a device is tried that cannot be opened. Rights are set a moment after one appears.
    const TRIES: u8 = 5;

    enum Device {
        Opening(u8),
        Open(File),
        Failed(u8),
    }

    /// All keyboards of this computer, also those that are connected later.
    pub struct Keyboards {
        devices: HashMap<String, Device>,
        opened: (Sender<(String, Option<File>)>, Receiver<(String, Option<File>)>),
        looked: Option<Instant>,
        /// What programs were told is pressed, and on which device.
        held: Vec<(String, u16)>,
        layout: Option<Layout>,
    }

    impl Keyboards {
        /// Nothing unless gamescope runs the session, as on the Steam Frame. On a desktop the window has the
        /// keys, and what is typed into others is none of our business.
        pub fn new() -> Option<Keyboards> {
            let set = |k: &str| std::env::var(k).unwrap_or_default();
            let gamescope = !set("GAMESCOPE_WAYLAND_DISPLAY").is_empty() || set("XDG_CURRENT_DESKTOP").eq_ignore_ascii_case("gamescope");
            gamescope.then(|| Keyboards { devices: HashMap::new(), opened: channel(), looked: None, held: vec![], layout: Layout::new() })
        }

        /// Whether there is one that can be read. If not, keys can still come from a window.
        pub fn any(&self) -> bool {
            self.devices.values().any(|d| matches!(d, Device::Open(_)))
        }

        /// What happened since the last time. Call it every frame. While something other than this program is in
        /// front, `active` is false: then all keys are let go, and what is typed is thrown away.
        pub fn read(&mut self, active: bool) -> Vec<KeyPress> {
            self.find();
            let mut out = vec![];
            let mut buf = [0; EVENT * 64];
            let mut gone = vec![];
            for (name, d) in &mut self.devices {
                let Device::Open(f) = d else { continue };
                loop {
                    match f.read(&mut buf) {
                        // The kernel only gives whole events.
                        Ok(n) if n >= EVENT => parse(&buf[..n], name, &mut self.held, &mut self.layout, active, &mut out),
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        _ => {
                            gone.push(name.clone());
                            break;
                        }
                    }
                }
            }
            for name in gone {
                self.close(&name);
            }
            // Of devices that are gone, and all of them while someone else has the keys.
            let devices = &self.devices;
            self.held.retain(|(name, code)| {
                let stays = active && devices.contains_key(name);
                if !stays {
                    out.push(press(*code, String::new(), 0));
                }
                stays
            });
            out
        }

        /// Closing one can take the kernel longer than there is for a frame.
        fn close(&mut self, name: &str) {
            if let Some(Device::Open(f)) = self.devices.remove(name) {
                std::thread::spawn(move || drop(f));
            }
        }

        fn find(&mut self) {
            while let Ok((name, f)) = self.opened.1.try_recv() {
                if let Some(d) = self.devices.get_mut(&name) {
                    let tries = if let Device::Opening(n) = d { *n } else { 0 };
                    *d = f.map_or(Device::Failed(tries), Device::Open);
                }
            }
            if self.looked.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
                return;
            }
            self.looked = Some(Instant::now());
            let there: Vec<String> = std::fs::read_dir("/dev/input").into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("event")).collect();
            let gone: Vec<String> = self.devices.keys().filter(|k| !there.contains(k)).cloned().collect();
            gone.iter().for_each(|n| self.close(n));
            for name in there {
                let tries = match self.devices.get(&name) {
                    None => 0,
                    Some(Device::Failed(n)) if *n < TRIES => *n,
                    _ => continue,
                };
                self.devices.insert(name.clone(), Device::Opening(tries + 1));
                // This can wait for the device, which may be asleep.
                let tx = self.opened.0.clone();
                std::thread::spawn(move || {
                    let open = || std::fs::OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(format!("/dev/input/{name}")).ok();
                    let keys = std::fs::read_to_string(format!("/sys/class/input/{name}/device/capabilities/key")).unwrap_or_default();
                    let f = is_keyboard(&keys).then(open).flatten();
                    let _ = tx.send((name, f));
                });
            }
        }
    }

    /// From the bits of the keys that a device has, as the kernel writes them: buttons of a mouse or of the
    /// headset itself are not a keyboard.
    pub(super) fn is_keyboard(keys: &str) -> bool {
        let low = keys.split_whitespace().last().and_then(|w| u64::from_str_radix(w, 16).ok()).unwrap_or(0);
        // Enter, A, Z and the space bar.
        [28, 30, 44, 57].iter().all(|b| low >> b & 1 == 1)
    }

    fn press(code: u16, text: String, value: i32) -> KeyPress {
        let code = if let PhysicalKey::Code(c) = PhysicalKey::from_scancode(code as u32) { Some(c) } else { None };
        KeyPress { code, text, pressed: value != 0, repeat: value == 2 }
    }

    pub(super) fn parse(b: &[u8], device: &str, held: &mut Vec<(String, u16)>, layout: &mut Option<Layout>, active: bool, out: &mut Vec<KeyPress>) {
        for e in b.chunks_exact(EVENT) {
            let e = &e[EVENT - 8..];
            let (kind, code, value) = (u16::from_ne_bytes([e[0], e[1]]), u16::from_ne_bytes([e[2], e[3]]), i32::from_ne_bytes([e[4], e[5], e[6], e[7]]));
            // Only keys. 0x100 to 0x15f are the buttons of mice, pens and controllers.
            if kind != 1 || (0x100..0x160).contains(&code) || !(0..=2).contains(&value) {
                continue;
            }
            // The layout has to know of Shift even if it was pressed elsewhere.
            let text = layout.as_mut().map_or(String::new(), |l| l.key(code, value));
            if !active {
                continue;
            }
            let at = held.iter().position(|h| h.0 == device && h.1 == code);
            match (value, at) {
                (0, Some(i)) => drop(held.swap_remove(i)),
                (1, None) => held.push((device.into(), code)),
                (2, Some(_)) => {}
                // Pressed before this program was in front, or lost.
                _ => continue,
            }
            out.push(press(code, text, value));
        }
    }

    /// What keys type. The layout is that of gamescope: `XKB_DEFAULT_LAYOUT` and the like, or else the American one.
    pub(super) struct Layout {
        lib: &'static xkb::XkbCommon,
        context: *mut xkb::xkb_context,
        keymap: *mut xkb::xkb_keymap,
        state: *mut xkb::xkb_state,
        compose: Option<Compose>,
    }
    /// For accents that are typed before their letter.
    struct Compose {
        lib: &'static xkb::XkbCommonCompose,
        table: *mut xkb::xkb_compose_table,
        state: *mut xkb::xkb_compose_state,
    }

    impl Layout {
        pub fn new() -> Option<Layout> {
            let lib = xkb::xkbcommon_option()?;
            // SAFETY: these are called as xkbcommon.h says: names that are null mean the defaults, everything returned is
            // checked before it is used, and `Drop` gives it back. The pointers stay in here.
            unsafe {
                let context = (lib.xkb_context_new)(xkb::xkb_context_flags::XKB_CONTEXT_NO_FLAGS);
                if context.is_null() {
                    return None;
                }
                let mut l = Layout { lib, context, keymap: std::ptr::null_mut(), state: std::ptr::null_mut(), compose: None };
                l.keymap = (lib.xkb_keymap_new_from_names)(context, std::ptr::null(), xkb::xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS);
                if l.keymap.is_null() {
                    return None;
                }
                l.state = (lib.xkb_state_new)(l.keymap);
                if l.state.is_null() {
                    return None;
                }
                l.compose = Compose::new(context);
                Some(l)
            }
        }

        /// `value` is 0 for letting go, 1 for pressing and 2 for a repetition.
        fn key(&mut self, code: u16, value: i32) -> String {
            let lib = self.lib;
            // Those of X are 8 higher than those of the kernel.
            let code = code as u32 + 8;
            // SAFETY: `state` is valid until `Drop`, and any number is allowed as a key code.
            let sym = unsafe {
                let sym = (lib.xkb_state_key_get_one_sym)(self.state, code);
                if value != 2 {
                    let d = if value == 1 { xkb::xkb_key_direction::XKB_KEY_DOWN } else { xkb::xkb_key_direction::XKB_KEY_UP };
                    (lib.xkb_state_update_key)(self.state, code, d);
                }
                sym
            };
            if value == 0 {
                return String::new();
            }
            if let Some(s) = self.compose.as_mut().and_then(|c| c.feed(sym)) {
                return s;
            }
            // SAFETY: a plain function of a number.
            let c = unsafe { (lib.xkb_keysym_to_utf32)(sym) };
            char::from_u32(c).filter(|c| !c.is_control()).map_or(String::new(), String::from)
        }
    }
    impl Drop for Layout {
        fn drop(&mut self) {
            self.compose = None;
            // SAFETY: from the matching functions in `new`, and not used after this. Null is allowed.
            unsafe {
                (self.lib.xkb_state_unref)(self.state);
                (self.lib.xkb_keymap_unref)(self.keymap);
                (self.lib.xkb_context_unref)(self.context);
            }
        }
    }

    impl Compose {
        fn new(context: *mut xkb::xkb_context) -> Option<Compose> {
            let lib = xkb::xkbcommon_compose_option()?;
            let locale = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())).unwrap_or("C".into());
            let locale = std::ffi::CString::new(locale).ok()?;
            // SAFETY: as in `Layout::new`. The context is valid, and the text outlives the call.
            unsafe {
                let table = (lib.xkb_compose_table_new_from_locale)(context, locale.as_ptr(), xkb::xkb_compose_compile_flags::XKB_COMPOSE_COMPILE_NO_FLAGS);
                if table.is_null() {
                    return None;
                }
                let state = (lib.xkb_compose_state_new)(table, xkb::xkb_compose_state_flags::XKB_COMPOSE_STATE_NO_FLAGS);
                let c = Compose { lib, table, state };
                (!state.is_null()).then_some(c)
            }
        }
        /// What was typed, if this key was part of such a sequence.
        fn feed(&mut self, sym: xkb::xkb_keysym_t) -> Option<String> {
            use xkb::xkb_compose_status as S;
            let mut buf = [0u8; 64];
            // SAFETY: `state` is valid until `Drop`, and the buffer is as long as it says.
            unsafe {
                (self.lib.xkb_compose_state_feed)(self.state, sym);
                match (self.lib.xkb_compose_state_get_status)(self.state) {
                    S::XKB_COMPOSE_NOTHING => None,
                    S::XKB_COMPOSE_COMPOSED => {
                        let n = (self.lib.xkb_compose_state_get_utf8)(self.state, buf.as_mut_ptr().cast(), buf.len());
                        (self.lib.xkb_compose_state_reset)(self.state);
                        Some(String::from_utf8_lossy(&buf[..(n.max(0) as usize).min(buf.len() - 1)]).into_owned())
                    }
                    S::XKB_COMPOSE_CANCELLED => {
                        (self.lib.xkb_compose_state_reset)(self.state);
                        Some(String::new())
                    }
                    _ => Some(String::new()),
                }
            }
        }
    }
    impl Drop for Compose {
        fn drop(&mut self) {
            // SAFETY: as for `Layout`.
            unsafe {
                (self.lib.xkb_compose_state_unref)(self.state);
                (self.lib.xkb_compose_table_unref)(self.table);
            }
        }
    }
}

#[cfg(all(test, target_os = "linux", feature = "xr"))]
mod tests {
    use super::{linux::*, *};

    fn event(kind: u16, code: u16, value: i32) -> Vec<u8> {
        let mut b = vec![0; 2 * size_of::<usize>()];
        b.extend(kind.to_ne_bytes());
        b.extend(code.to_ne_bytes());
        b.extend(value.to_ne_bytes());
        b
    }

    #[test]
    fn keys_of_devices_become_text_and_keys() {
        // Shift down, A down and repeated, both up, Ctrl+C, then a mouse button and noise.
        let all = [(1, 42, 1), (1, 30, 1), (1, 30, 2), (0, 0, 0), (1, 30, 0), (1, 42, 0), (1, 29, 1), (1, 46, 1), (1, 272, 1), (4, 4, 30), (1, 30, 77)];
        let bytes: Vec<u8> = all.iter().flat_map(|e| event(e.0, e.1, e.2)).collect();
        let (mut held, mut out) = (vec![], vec![]);
        // Libraries for layouts may be missing where this runs. Then there are still keys.
        let mut layout = Layout::new();
        let has = layout.is_some();
        parse(&bytes, "event1", &mut held, &mut layout, true, &mut out);
        let codes: Vec<_> = out.iter().map(|k| (k.code.unwrap(), k.pressed, k.repeat)).collect();
        use KeyCode::*;
        assert_eq!(codes, [(ShiftLeft, true, false), (KeyA, true, false), (KeyA, true, true), (KeyA, false, false), (ShiftLeft, false, false), (ControlLeft, true, false), (KeyC, true, false)]);
        assert_eq!(held.len(), 2);

        let mut input = Input::default();
        out.iter().for_each(|k| k.apply(&mut input));
        assert!(input.key(Key::ControlLeft) && input.key(Key::KeyC) && !input.key(Key::KeyA) && input.key_pressed(Key::KeyA));
        if has && std::env::var_os("XKB_DEFAULT_LAYOUT").is_none() {
            assert_eq!(input.text, "AA", "Ctrl+C is not text");
        }

        // While something else is in front, nothing gets through, and a key held since then does not start to count.
        out.clear();
        held.clear();
        parse(&event(1, 30, 1), "event1", &mut held, &mut layout, false, &mut out);
        parse(&[event(1, 30, 2), event(1, 30, 0)].concat(), "event1", &mut held, &mut layout, true, &mut out);
        assert!(out.is_empty() && held.is_empty(), "{out:?}");
    }

    #[test]
    fn buttons_are_not_a_keyboard() {
        assert!(is_keyboard("3f00733fff 0 0 483ffff17aff32d bfd4444600000000 1 130ff38b17d007 ffff7bfad9415fff ffbeffdfffefffff fffffffffffffffe"));
        for other in ["200000000 0 0 0 8000000000000 0", "7cdb000000000000 0 0 0 0", "10000000000000 0", "", "what"] {
            assert!(!is_keyboard(other), "{other}");
        }
    }
}
