use crate::*;

macro_rules! keys { ($($k:ident)*) => {
    /// Physical keys, named by their position on a US layout.
    #[allow(clippy::enum_variant_names)]
    #[repr(u8)]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum Key { $($k),* }
    impl Key {
        pub const ALL: &'static [Key] = &[$(Key::$k),*];
        pub const NAMES: &'static [&'static str] = &[$(stringify!($k)),*];
        /// Parses names as winit prints them, ignoring case; `w` is accepted for `KeyW`.
        pub fn from_name(s: &str) -> Option<Key> {
            Self::NAMES.iter().position(|n| n.eq_ignore_ascii_case(s) || n.strip_prefix("Key").is_some_and(|r| r.eq_ignore_ascii_case(s)))
                .map(|i| Self::ALL[i])
        }
    }
} }
keys!(KeyA KeyB KeyC KeyD KeyE KeyF KeyG KeyH KeyI KeyJ KeyK KeyL KeyM KeyN KeyO KeyP KeyQ KeyR KeyS KeyT KeyU
      KeyV KeyW KeyX KeyY KeyZ Digit0 Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Space Enter
      Escape Tab Backspace Delete Insert Home End PageUp PageDown ArrowLeft ArrowRight ArrowUp ArrowDown
      ShiftLeft ShiftRight ControlLeft ControlRight AltLeft AltRight Minus Equal BracketLeft BracketRight
      Backslash Semicolon Quote Comma Period Slash Backquote F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12);

/// A set of held buttons plus this frame's edges.
#[derive(Clone, Copy, Default, Debug)]
pub struct Buttons {
    down: u128,
    pressed: u128,
    released: u128,
}
impl Buttons {
    pub fn set(&mut self, i: u32, on: bool) {
        let b = 1u128 << i;
        if on && self.down & b == 0 {
            self.pressed |= b;
            self.down |= b;
        } else if !on && self.down & b != 0 {
            self.released |= b;
            self.down &= !b;
        }
    }
    pub fn down(&self, i: u32) -> bool {
        self.down >> i & 1 == 1
    }
    pub fn pressed(&self, i: u32) -> bool {
        self.pressed >> i & 1 == 1
    }
    pub fn released(&self, i: u32) -> bool {
        self.released >> i & 1 == 1
    }
    fn end_frame(&mut self) {
        (self.pressed, self.released) = (0, 0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub id: u64,
    pub position: Vec2,
    pub began: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: Vec3,
    pub rotation: Quat,
}
impl Default for Pose {
    fn default() -> Self {
        Pose { position: Vec3::ZERO, rotation: Quat::IDENTITY }
    }
}
impl Pose {
    pub fn affine(&self) -> Affine3A {
        Affine3A::from_rotation_translation(self.rotation, self.position)
    }
    pub fn forward(&self) -> Vec3 {
        self.rotation * Vec3::NEG_Z
    }
}

/// How a hand is being tracked. Gloves and bare hands both arrive as `Hands`: gloves drive the
/// standard OpenXR hand joints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HandSource {
    #[default]
    None,
    Controller,
    Hands,
}

/// OpenXR hand joint order.
pub mod joint {
    pub const PALM: usize = 0;
    pub const WRIST: usize = 1;
    pub const THUMB_TIP: usize = 5;
    pub const INDEX_PROXIMAL: usize = 7;
    pub const INDEX_TIP: usize = 10;
    pub const MIDDLE_PROXIMAL: usize = 12;
    pub const MIDDLE_TIP: usize = 15;
    pub const RING_TIP: usize = 20;
    pub const LITTLE_TIP: usize = 25;
    pub const COUNT: usize = 26;
}

/// One hand, whatever device tracks it. `select` and `grab` are analog 0..1 for both controllers
/// and hands, so game and editor code never needs to care which it is.
#[derive(Clone, Copy, Debug, Default)]
pub struct XrHandState {
    pub source: HandSource,
    /// Where held objects attach.
    pub grip: Pose,
    /// Pointing ray, along -Z.
    pub aim: Pose,
    /// Trigger, or index pinch.
    pub select: f32,
    /// Squeeze, or a closed fist.
    pub grab: f32,
    pub stick: Vec2,
    /// The stick is pressed down. Never with bare hands.
    pub stick_down: bool,
    /// A/X, or middle-finger pinch.
    pub primary: bool,
    /// B/Y, or ring-finger pinch.
    pub secondary: bool,
    pub joints: Option<[Pose; joint::COUNT]>,
}
impl XrHandState {
    pub fn active(&self) -> bool {
        self.source != HandSource::None
    }
    /// The point used for poking UI: the fingertip, or just ahead of a controller.
    pub fn poke(&self) -> Vec3 {
        match &self.joints {
            // Joints that come with a controller are guessed from how it is held.
            Some(j) if self.source == HandSource::Hands => j[joint::INDEX_TIP].position,
            _ => self.aim.position + self.aim.forward() * 0.03,
        }
    }
    /// Fills the analog values from the joints of a tracked hand or glove.
    pub fn from_joints(j: [Pose; joint::COUNT]) -> Self {
        let p = |i: usize| j[i].position;
        // 1 when touching (15 mm between joint centres), 0 from 50 mm apart.
        let pinch = |tip: usize| ((0.05 - p(joint::THUMB_TIP).distance(p(tip))) / 0.035).clamp(0.0, 1.0);
        // Curl: how far the three outer fingertips have come towards the palm.
        let palm = p(joint::PALM);
        let curl = [joint::MIDDLE_TIP, joint::RING_TIP, joint::LITTLE_TIP]
            .iter()
            .map(|&t| ((0.09 - p(t).distance(palm)) / 0.045).clamp(0.0, 1.0))
            .fold(1.0, f32::min);
        // Aim from the index knuckle rather than the fingertip, which moves while pinching.
        let origin = p(joint::INDEX_PROXIMAL);
        let dir = (origin - p(joint::WRIST)).normalize_or(j[joint::PALM].forward());
        let aim = Transform { position: origin, ..Default::default() }.looking_at(origin + dir);
        XrHandState {
            source: HandSource::Hands,
            grip: j[joint::PALM],
            aim: Pose { position: origin, rotation: aim.rotation },
            select: pinch(joint::INDEX_TIP) * (1.0 - curl),
            grab: curl,
            stick: Vec2::ZERO,
            stick_down: false,
            primary: pinch(joint::MIDDLE_TIP) > 0.8 && curl < 0.5,
            secondary: pinch(joint::RING_TIP) > 0.8 && curl < 0.5,
            joints: Some(j),
        }
    }
}

/// XR tracking in tracking space (relative to the `XrOrigin` entity).
#[derive(Clone, Copy, Debug, Default)]
pub struct XrState {
    pub active: bool,
    /// Whether `XrOrigin::passthrough` works on this headset.
    pub can_passthrough: bool,
    pub head: Pose,
    pub hands: [XrHandState; 2],
}

#[derive(Clone, Debug, Default)]
pub struct Input {
    pub keys: Buttons,
    /// 0 left, 1 right, 2 middle.
    pub mouse: Buttons,
    /// In pixels from the top left.
    pub cursor: Vec2,
    pub cursor_delta: Vec2,
    pub scroll: Vec2,
    /// Size of the game view in pixels.
    pub viewport: Vec2,
    pub touches: Vec<Touch>,
    /// What was typed in this frame, for text fields. `\u{8}` takes back a letter, and `\n` is Enter.
    pub text: String,
    pub xr: XrState,
}
impl Input {
    pub fn key(&self, k: Key) -> bool {
        self.keys.down(k as u32)
    }
    pub fn key_pressed(&self, k: Key) -> bool {
        self.keys.pressed(k as u32)
    }
    /// -1, 0 or 1 from a pair of keys.
    pub fn axis(&self, neg: Key, pos: Key) -> f32 {
        self.key(pos) as i32 as f32 - self.key(neg) as i32 as f32
    }
    /// WASD and arrow keys, plus the left XR stick.
    pub fn movement(&self) -> Vec2 {
        let v = vec2(
            self.axis(Key::KeyA, Key::KeyD) + self.axis(Key::ArrowLeft, Key::ArrowRight),
            self.axis(Key::KeyS, Key::KeyW) + self.axis(Key::ArrowDown, Key::ArrowUp),
        );
        (v + self.xr.hands[0].stick).clamp_length_max(1.0)
    }
    pub fn end_frame(&mut self) {
        self.keys.end_frame();
        self.mouse.end_frame();
        (self.cursor_delta, self.scroll) = (Vec2::ZERO, Vec2::ZERO);
        self.touches.iter_mut().for_each(|t| t.began = false);
        self.text.clear();
    }
    /// Lets go of everything, when focus is lost.
    pub fn release_all(&mut self) {
        for i in 0..128 {
            self.keys.set(i, false);
            self.mouse.set(i, false);
        }
        self.touches.clear();
        self.text.clear();
    }
}
