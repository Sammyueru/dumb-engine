//! Editing from inside the scene, with controllers, gloves or bare hands.
//!
//! [`Hands`] is the interaction logic. It only sees poses and analog values, which are the same for
//! every kind of device, so it is tested without a headset.

use crate::{
    core::*,
    host::{Canvas, Painter},
    keys::Typist,
    tr::*,
    ui::EditorUi,
    viewport,
    xr_gizmo::{By, Gizmo},
    xr_keyboard::Keyboard,
};
use dumb_engine::*;
use dumb_render::*;
use dumb_runtime::KeyPress;
use dumb_xr::{Status, Xr};
use std::time::Instant;

/// What a hand is doing.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
enum Doing {
    #[default]
    Nothing,
    /// Holding an entity, whose transform relative to the hand is kept.
    Entity(Entity, Affine3A),
    World,
    /// Holding a surface, whose transform relative to the hand is kept.
    Surface(usize, Affine3A),
    /// Pressing something on a surface, with the trigger or the stick.
    Click(usize),
    /// Pulling a handle of the gizmo.
    Handle,
}

/// Takes the shaking out of a pointing hand. A slow hand is smoothed and a fast one is followed at once.
/// While the trigger or a pinch closes, the aim stays put, since closing it also turns the hand a bit.
#[derive(Clone, Copy, Default)]
struct Steady {
    raw: Pose,
    shown: Pose,
    live: bool,
    hold: bool,
    /// Moved on purpose since closing.
    loose: bool,
}
impl Steady {
    fn follow(&mut self, aim: &Pose, select: f32, dt: f32) -> Pose {
        if !std::mem::replace(&mut self.live, true) {
            (self.raw, self.shown) = (*aim, *aim);
        }
        // More exact for small angles than the arc cosine of `angle_between`.
        let angle = |a: Quat, b: Quat| 2.0 * (a.inverse() * b).xyz().length();
        let dt = dt.max(1e-3);
        let speed = angle(self.raw.rotation, aim.rotation) / dt / 1.5 + self.raw.position.distance(aim.position) / dt / 0.5;
        self.raw = *aim;
        if select < 0.1 {
            (self.hold, self.loose) = (false, false);
        } else if select > 0.15 && !self.loose {
            self.hold = true;
        }
        if self.hold && (angle(self.shown.rotation, aim.rotation) > 0.02 || self.shown.position.distance(aim.position) > 0.015) {
            (self.hold, self.loose) = (false, true);
        }
        if !self.hold {
            let k = (11.0 * dt + speed).min(1.0);
            self.shown.rotation = self.shown.rotation.slerp(aim.rotation, k);
            self.shown.position = self.shown.position.lerp(aim.position, k);
        }
        self.shown
    }
}

/// Pointer on a surface, in 0..1 from its top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    /// Which surface.
    pub on: usize,
    pub at: Vec2,
    pub down: bool,
    /// The stick is pressed, which is the right button of a mouse.
    pub right: bool,
    /// It is a finger or a pinch, for which holding still is the right button.
    pub touch: bool,
    /// The stick, for scrolling.
    pub scroll: Vec2,
}

/// Something flat that floats and can be pointed at, touched and grabbed.
#[derive(Clone, Copy)]
pub struct Surface {
    /// World from surface. The front looks along +Z.
    pub at: Affine3A,
    /// In metres, at the viewer's own scale.
    pub size: Vec2,
    pub shown: bool,
}
impl Surface {
    /// As the renderer wants it: a transformed unit square.
    fn quad(&self) -> Affine3A {
        self.at * Affine3A::from_scale(self.size.extend(1.0))
    }
    fn uv(&self, p: Vec3) -> Vec2 {
        vec2(p.x / self.size.x + 0.5, 0.5 - p.y / self.size.y)
    }
    /// The opposite of `uv`, on the surface itself.
    fn local(&self, uv: Vec2) -> Vec3 {
        vec3((uv.x - 0.5) * self.size.x, (0.5 - uv.y) * self.size.y, 0.0)
    }
}

/// The editor's panel, which comes along when the user moves.
pub const PANEL: usize = 0;
/// The open circuit. It stands in the scene like the things around it.
pub const BOARD: usize = 1;
/// The keyboard, there while a text is edited. Comes along too.
pub const KEYS: usize = 2;
/// The menu for something in the scene, next to it.
pub const MENU: usize = 3;
const SURFACES: usize = 4;
/// How long a bare hand holds still for a menu, in seconds. Clicks have to be shorter.
const HOLD: f32 = 0.9;
/// How far a hand reaches beyond an object's surface to grab it, in metres of real space.
const REACH: f32 = 0.05;

/// Indices into [`Hands::closed`].
const TRIGGER: usize = 0;
const GRIP: usize = 1;
const STICK: usize = 2;

pub struct Hands {
    /// World from tracking space. Its scale is how large the user is.
    pub origin: Affine3A,
    pub surfaces: [Surface; SURFACES],
    pub snap: bool,
    /// The game has the hands; only the surfaces can be used.
    pub playing: bool,
    pub gizmo: Gizmo,
    pub handle: [Option<usize>; 2],
    doing: [Doing; 2],
    /// Whether the trigger or pinch, the grip or fist, and the stick are closed or pressed.
    closed: [[bool; 3]; 2],
    /// Which of those started what the hand is doing.
    by: [usize; 2],
    /// Where a hand took hold of something it has not moved yet.
    still: [Option<Affine3A>; 2],
    /// For how long, and how far away along the beam that is.
    held: [(f32, f32); 2],
    steady: [Steady; 2],
    /// The surface a fingertip is in front of, and whether it has gone through.
    poke: [Option<(usize, bool)>; 2],
    /// The gizmo is held by the hand itself rather than its beam.
    by_hand: bool,
    /// The hand whose pointer counts.
    lead: usize,
    buttons: [[bool; 2]; 2],
    /// Aim ray end in world space, for drawing.
    pub beams: [Option<(Vec3, Vec3)>; 2],
    pub hover: [Option<Entity>; 2],
    pub pointer: Option<Pointer>,
    /// Undo (false) or redo (true) was asked for while pointing at the circuit.
    pub circuit_step: Option<bool>,
    /// A file from the panel is being dragged, so it can be let go over the scene.
    pub dragging: bool,
    /// Where in the scene it is, once it has left the panel.
    pub drop_at: Option<Vec3>,
    /// It was let go there.
    pub dropped: Option<Vec3>,
    /// A menu was asked for: for what, and where that was pointed at.
    pub menu: Option<(Option<Entity>, Vec3)>,
    /// Something other than the menu was pressed.
    pub pressed_beside: bool,
    placed: bool,
}

impl Default for Hands {
    fn default() -> Self {
        Hands {
            origin: Affine3A::IDENTITY,
            surfaces: [(vec2(1.0, 0.64), true), (vec2(1.5, 0.96), false), (vec2(0.56, 0.245), false), (vec2(0.27, 0.39), false)].map(|(size, shown)| Surface { at: Affine3A::IDENTITY, size, shown }),
            snap: false,
            playing: false,
            gizmo: Gizmo::default(),
            handle: [None; 2],
            doing: Default::default(),
            closed: Default::default(),
            by: [TRIGGER; 2],
            still: [None; 2],
            held: [(0.0, 0.0); 2],
            steady: Default::default(),
            poke: [None; 2],
            by_hand: false,
            lead: 1,
            buttons: Default::default(),
            beams: [None; 2],
            hover: [None; 2],
            pointer: None,
            circuit_step: None,
            dragging: false,
            drop_at: None,
            dropped: None,
            menu: None,
            pressed_beside: false,
            placed: false,
        }
    }
}

/// Finds what a ray hits: entity and distance.
pub type Pick<'a> = &'a dyn Fn(&World, Vec3, Vec3) -> Option<(Entity, f32)>;

/// Uniform scale, rotation about the vertical, and translation that takes two points to two others as
/// closely as possible.
fn two_point(a0: Vec3, b0: Vec3, a1: Vec3, b1: Vec3) -> Affine3A {
    let (d0, d1) = (b0 - a0, b1 - a1);
    let scale = (d1.length() / d0.length().max(1e-4)).clamp(0.02, 50.0);
    let angle = |d: Vec3| d.x.atan2(d.z);
    // Hands above each other say nothing about direction.
    let flat = d0.xz_length().min(d1.xz_length());
    let turn = if flat < 0.05 * d0.length() { 0.0 } else { angle(d1) - angle(d0) };
    let r = Affine3A::from_scale_rotation_translation(Vec3::splat(scale), Quat::from_rotation_y(turn), Vec3::ZERO);
    let (m0, m1) = ((a0 + b0) * 0.5, (a1 + b1) * 0.5);
    Affine3A::from_translation(m1) * r * Affine3A::from_translation(-m0)
}
trait Flat {
    fn xz_length(self) -> f32;
}
impl Flat for Vec3 {
    fn xz_length(self) -> f32 {
        vec2(self.x, self.z).length()
    }
}

impl Hands {
    /// Whether a hand is changing something that the panel shows the numbers of.
    fn edits(&self) -> bool {
        self.doing.iter().any(|d| matches!(d, Doing::Entity(..) | Doing::Handle))
    }

    pub fn scale(&self) -> f32 {
        self.origin.to_scale_rotation_translation().0.x
    }

    /// Puts the panel in front of the user at a comfortable height, facing them.
    pub fn summon(&mut self, head: &Pose) {
        let f = head.forward();
        let dir = vec3(f.x, 0.0, f.z).normalize_or(Vec3::NEG_Z);
        let at = head.position + dir * 0.85 - Vec3::Y * 0.12;
        let turn = Quat::from_rotation_y((-dir.x).atan2(-dir.z)) * Quat::from_rotation_x(-0.12);
        self.surfaces[PANEL].at = self.origin * Affine3A::from_rotation_translation(turn, at);
        self.surfaces[PANEL].shown = true;
    }

    /// Stands the board up facing the user, in the direction of `toward`, but beside the panel rather
    /// than behind it.
    pub fn place_board(&mut self, head: &Pose, toward: Option<Vec3>) {
        const AWAY: f32 = 1.4;
        /// Half the panel's width and half the board's, as angles.
        const APART: f32 = 1.05;
        let inv = self.origin.inverse();
        let to = |p: Vec3| inv.transform_point3(p) - head.position;
        let yaw = |d: Vec3| (-d.x).atan2(-d.z);
        let d = toward.map(to).filter(|d| d.is_finite() && d.xz_length() > 0.05);
        // In front of what runs the circuit. Closer things get a smaller board, of the same apparent size.
        let away = d.map_or(AWAY, |d| (d.xz_length() * 0.8).clamp(0.6, AWAY));
        let mut turn = yaw(d.unwrap_or(head.forward()));
        if self.surfaces[PANEL].shown {
            let panel = yaw(to(self.surfaces[PANEL].at.translation.into()));
            let off = (Quat::from_rotation_y(-panel) * Quat::from_rotation_y(turn)).to_scaled_axis().y;
            if off.abs() < APART {
                turn = panel + if off > 1e-3 { APART } else { -APART };
            }
        }
        let r = Quat::from_rotation_y(turn);
        let at = head.position + r * Vec3::NEG_Z * away - Vec3::Y * 0.1;
        self.surfaces[BOARD].at = self.origin * Affine3A::from_scale_rotation_translation(Vec3::splat(away / AWAY), r, at);
    }

    /// Puts the keyboard below the panel, within reach of the fingers and tilted towards the eyes.
    pub fn place_keys(&mut self, head: &Pose) {
        let f = head.forward();
        let dir = vec3(f.x, 0.0, f.z).normalize_or(Vec3::NEG_Z);
        let turn = Quat::from_rotation_y((-dir.x).atan2(-dir.z)) * Quat::from_rotation_x(-0.7);
        self.surfaces[KEYS].at = self.origin * Affine3A::from_rotation_translation(turn, head.position + dir * 0.55 - Vec3::Y * 0.43);
    }

    /// Puts the menu where something in the scene was pointed at, but within reach. The top left corner is
    /// at that point, as with a mouse.
    pub fn place_menu(&mut self, head: &Pose, at: Vec3) {
        let to = self.origin.inverse().transform_point3(at) - head.position;
        let dir = to.normalize_or(head.forward());
        let away = to.length().clamp(0.45, 0.75);
        let flat = vec3(dir.x, 0.0, dir.z).normalize_or(Vec3::NEG_Z);
        let turn = Quat::from_rotation_y((-flat.x).atan2(-flat.z)) * Quat::from_rotation_x(dir.y.clamp(-0.8, 0.8).asin());
        let s = &mut self.surfaces[MENU];
        let corner = vec3(s.size.x * 0.5, -s.size.y * 0.5, 0.0);
        s.at = self.origin * Affine3A::from_rotation_translation(turn, head.position + dir * away + turn * corner);
        s.shown = true;
    }

    /// Whether the panel is out of sight.
    fn panel_is_away(&self, head: &Pose) -> bool {
        let to = self.origin.inverse().transform_point3(self.surfaces[PANEL].at.translation.into()) - head.position;
        !self.surfaces[PANEL].shown || head.forward().dot(to.normalize_or_zero()) < 0.5
    }

    /// One frame of interaction. Returns a haptic pulse for each hand that touched something new.
    pub fn update(&mut self, xr: &XrState, before: &XrState, ed: &mut Editor, pick: Pick, dt: f32) -> [bool; 2] {
        let mut buzz = [false; 2];
        if !self.placed && xr.active {
            self.placed = true;
            self.summon(&xr.head);
        }
        let mut pointers = [None; 2];
        let drop_at = self.drop_at.take();
        let last_origin = self.origin;
        let scale = self.scale();
        let head = self.origin.transform_point3(xr.head.position);
        let pose = |o: &Affine3A, p: &Pose| {
            let (_, r, t) = (*o * p.affine()).to_scale_rotation_translation();
            Affine3A::from_rotation_translation(r, t)
        };

        for i in 0..2 {
            let h = &xr.hands[i];
            let was = (self.hover[i], self.handle[i]);
            (self.beams[i], self.hover[i], self.handle[i]) = (None, None, None);
            if !h.active() {
                // Tracking was lost: hold on, the hand is probably just out of view.
                self.steady[i].live = false;
                continue;
            }
            let hand = pose(&self.origin, &h.grip);
            let at: Vec3 = hand.translation.into();
            let aim = pose(&self.origin, &self.steady[i].follow(&h.aim, h.select.max(h.stick_down as u8 as f32), dt));
            let (o, d): (Vec3, Vec3) = (aim.translation.into(), aim.transform_vector3(Vec3::NEG_Z));
            // Two thresholds, so that noise cannot drop things. A trigger is never pulled by accident, but
            // fingers do come close to each other.
            let button = h.source == HandSource::Controller;
            let [was_pinch, was_fist, was_stick] = self.closed[i];
            let pinch = h.select > if was_pinch { 0.35 } else if button { 0.5 } else { 0.7 };
            let fist = h.grab > if was_fist { 0.35 } else { 0.7 };
            let (pressed, gripped, right) = (pinch && !was_pinch, fist && !was_fist, h.stick_down && !was_stick);
            self.closed[i] = [pinch, fist, h.stick_down];

            let mut press = |k: usize, now: bool| now & !std::mem::replace(&mut self.buttons[i][k], now);
            let (primary, secondary) = (press(0, h.primary), press(1, h.secondary));
            if primary && self.pointer.is_some_and(|p| p.on == BOARD) {
                self.circuit_step = Some(i == 0);
            } else if primary && !self.playing {
                ed.end_merge();
                if i == 0 { ed.redo() } else { ed.undo() }
            }
            if secondary {
                if self.surfaces[PANEL].shown && i == 0 { self.surfaces[PANEL].shown = false } else { self.summon(&xr.head) }
            }

            // Let go. A hand resting on the grip must not keep what the trigger holds, but a pinch may turn
            // into a fist.
            let held = if button { self.closed[i][self.by[i]] } else { pinch || fist };
            if self.doing[i] != Doing::Nothing && !held {
                if self.dragging && self.doing[i] == Doing::Click(PANEL) && self.lead == i {
                    self.dropped = drop_at;
                }
                if std::mem::take(&mut self.doing[i]) == Doing::Handle {
                    self.gizmo.end();
                }
                if !self.doing.iter().any(|d| matches!(d, Doing::Entity(..) | Doing::Handle)) {
                    ed.end_merge();
                }
            }

            // The surfaces: poked with a finger, or pointed at.
            let free = matches!(self.doing[i], Doing::Nothing | Doing::Click(_));
            if !free {
                self.poke[i] = None;
            }
            let on_surface = free.then(|| self.touch(i, h, o, d)).flatten();
            self.pressed_beside |= (pressed || gripped || right) && on_surface.is_none_or(|s| s.0 != MENU) || self.poke[i].is_some_and(|p| p.1 && p.0 != MENU);
            if self.doing[i] == Doing::Nothing && (pressed || gripped || right) {
                self.by[i] = if gripped { GRIP } else if pressed { TRIGGER } else { STICK };
            }
            if let Some((on, uv, t)) = on_surface {
                self.beams[i] = Some((o, o + d * t));
                if self.doing[i] == Doing::Nothing && gripped {
                    self.doing[i] = Doing::Surface(on, hand.inverse() * self.surfaces[on].at);
                } else {
                    if self.doing[i] == Doing::Nothing && (pressed || right) {
                        self.doing[i] = Doing::Click(on);
                        buzz[i] = true;
                    }
                    let click = matches!(self.doing[i], Doing::Click(_));
                    let right = click && self.by[i] == STICK;
                    let down = click && !right || self.poke[i].is_some_and(|p| p.1);
                    // Pressing the stick also tilts it a bit, which is not meant to scroll.
                    let scroll = if h.stick_down { Vec2::ZERO } else { h.stick };
                    pointers[i] = Some(Pointer { on, at: uv, down, right, touch: !button, scroll });
                    if self.dragging && down && on == PANEL && self.lead == i && !self.playing && !self.over_surface(o, d) {
                        let t = pick(&ed.app.world, o, d).map(|h| h.1).or_else(|| viewport::on_plane(Vec3::ZERO, Vec3::Y, (o, d)).map(|p| p.distance(o)));
                        let t = t.filter(|t| *t < 200.0 * scale).unwrap_or(2.0 * scale);
                        self.beams[i] = Some((o, o + d * t));
                        self.drop_at = Some(o + d * t);
                    }
                }
            } else if self.doing[i] == Doing::Handle {
                self.gizmo.pull(ed, if self.by_hand { By::Hand(at) } else { By::Beam(o, d) }, self.snap);
                self.beams[i] = Some((o, o + d * o.distance(head).max(scale)));
            } else if self.doing[i] == Doing::Nothing && !self.playing {
                // What the hand is at comes first, then the handles, then what is far away.
                let w = &ed.app.world;
                let near = grab_near(w, at, REACH * scale);
                let handle = |by| self.gizmo.hit(ed, head, scale, by).map(|h| (by, h));
                let handle = if near.is_none() { handle(By::Hand(at)).or_else(|| handle(By::Beam(o, d))) } else { None };
                let far = || pick(w, o, d).filter(|h| handle.is_none() && h.1 < 200.0 * scale);
                let hit = near.map(|e| (e, 0.0)).or_else(far).map(|(e, t)| (viewport::owner(w, e, &ed.selection), t));
                self.hover[i] = hit.map(|h| h.0);
                self.handle[i] = handle.map(|h| h.1.0);
                let t = handle.map(|h| (h.1.1 - o).dot(d)).or(hit.map(|h| h.1)).unwrap_or(4.0 * scale);
                if t > 0.0 {
                    self.beams[i] = Some((o, o + d * t));
                }
                if right {
                    self.menu = Some((hit.map(|h| h.0), o + d * t.max(0.0)));
                    buzz[i] = true;
                } else if gripped && near.is_none() {
                    // Reaching far is for pointing: a fist would nearly always point at some floor or wall.
                    self.doing[i] = Doing::World;
                } else if let Some((by, h)) = handle.filter(|_| pressed) {
                    if self.gizmo.begin(ed, head, scale, by, h) {
                        self.by_hand = matches!(by, By::Hand(_));
                        self.doing[i] = Doing::Handle;
                        buzz[i] = true;
                    }
                } else if pressed || gripped {
                    if let Some((e, _)) = hit {
                        ed.selection = vec![e];
                        self.doing[i] = Doing::Entity(e, hand.inverse() * world_affine(&ed.app.world, e));
                        (self.still[i], self.held[i]) = (Some(hand), (0.0, t.max(0.0)));
                        buzz[i] = true;
                    } else {
                        ed.selection.clear();
                    }
                }
            }
            let now = (self.hover[i], self.handle[i]);
            buzz[i] |= now != was && now != (None, None);
        }

        // One pointer for egui. The other hand gets it by pressing, but only once this one let go.
        let down = |p: Option<Pointer>| p.is_some_and(|p| p.down || p.right);
        let other = 1 - self.lead;
        let idle = !down(self.pointer) && !down(pointers[self.lead]);
        if idle && pointers[other].is_some() && (down(pointers[other]) || pointers[self.lead].is_none()) {
            self.lead = other;
        }
        self.pointer = pointers[self.lead];

        // What is held follows.
        let hand = |k: usize| pose(&last_origin, &xr.hands[k].grip);
        match self.doing {
            [Doing::Entity(a, offset), Doing::Entity(b, _)] if a == b && ed.app.world.contains(a) => {
                // Both hands on the same thing: stretch it. Re-derive the offsets, so that letting go
                // with one hand continues smoothly.
                self.still = [None; 2];
                let p = |s: &XrState, k: usize| last_origin.transform_point3(s.hands[k].grip.position);
                let k = (p(xr, 0).distance(p(xr, 1)) / p(before, 0).distance(p(before, 1)).max(1e-4)).clamp(0.8, 1.25);
                ed.change(t("Scale"), Some(0x7872), |ed| {
                    let (s, r, t) = (hand(0) * offset).to_scale_rotation_translation();
                    set_world_affine(&mut ed.app.world, a, Affine3A::from_scale_rotation_translation(s * k, r, t));
                });
                let now = world_affine(&ed.app.world, a);
                self.doing = [Doing::Entity(a, hand(0).inverse() * now), Doing::Entity(a, hand(1).inverse() * now)];
            }
            [Doing::Surface(a, offset), Doing::Surface(b, _)] if a == b => {
                // The same for a surface, but it stays readable.
                let p = |s: &XrState, k: usize| s.hands[k].grip.position;
                let k = p(xr, 0).distance(p(xr, 1)) / p(before, 0).distance(p(before, 1)).max(1e-4);
                let s = &mut self.surfaces[a].at;
                let size = s.matrix3.x_axis.length() / scale;
                *s = hand(0) * offset * Affine3A::from_scale(Vec3::splat((size * k).clamp(0.3, 4.0) / size));
                let now = *s;
                self.doing = [0, 1].map(|i| Doing::Surface(a, hand(i).inverse() * now));
            }
            [Doing::World, Doing::World] => {
                let p = |s: &XrState, k: usize| s.hands[k].grip.position;
                // In tracking space: the change of the hands is undone by moving the user.
                let m = two_point(p(xr, 0), p(xr, 1), p(before, 0), p(before, 1));
                self.move_user(last_origin * m, last_origin);
            }
            _ => {
                for i in 0..2 {
                    match self.doing[i] {
                        Doing::Entity(e, offset) if ed.app.world.contains(e) => {
                            let h = &xr.hands[i];
                            let mut offset = offset;
                            // Selecting something must not move it, so it starts to follow only once the hand
                            // clearly moves.
                            if let Some(s) = self.still[i] {
                                let (_, turn, by) = (s.inverse() * hand(i)).to_scale_rotation_translation();
                                if by.length() < 0.012 * scale && turn.w.abs() > 0.9997 && h.stick.abs().max_element() < 0.15 {
                                    // Bare hands have no stick to press.
                                    self.held[i].0 += dt;
                                    if h.source == HandSource::Hands && self.by[i] == TRIGGER && self.held[i].0 > HOLD {
                                        let aim = pose(&last_origin, &self.steady[i].shown);
                                        self.menu = Some((Some(e), aim.transform_point3(Vec3::NEG_Z * self.held[i].1)));
                                        self.doing[i] = Doing::Nothing;
                                    }
                                    continue;
                                }
                                self.still[i] = None;
                                offset = hand(i).inverse() * world_affine(&ed.app.world, e);
                            }
                            // The stick moves far objects along the beam and turns them.
                            let away = Vec3::from(offset.translation).length();
                            if h.stick.y.abs() > 0.15 {
                                let k = (1.0 + h.stick.y * 1.8 * dt).max(0.1);
                                offset.translation *= if away > 0.02 { k } else { 1.0 };
                            }
                            if h.stick.x.abs() > 0.15 {
                                let turn = Quat::from_rotation_y(h.stick.x * 2.5 * dt);
                                let m = hand(i) * offset;
                                let (s, r, t) = m.to_scale_rotation_translation();
                                offset = hand(i).inverse() * Affine3A::from_scale_rotation_translation(s, turn * r, t);
                            }
                            self.doing[i] = Doing::Entity(e, offset);
                            let mut target = hand(i) * offset;
                            if self.snap {
                                let (s, r, t) = target.to_scale_rotation_translation();
                                let (y, x, z) = r.to_euler(EulerRot::YXZ);
                                let step = |a: f32, s: f32| (a / s).round() * s;
                                let r = Quat::from_euler(EulerRot::YXZ, step(y, 0.2618), step(x, 0.2618), step(z, 0.2618));
                                target = Affine3A::from_scale_rotation_translation(s, r, (t / 0.25).round() * 0.25);
                            }
                            if !world_affine(&ed.app.world, e).abs_diff_eq(target, 1e-6) {
                                ed.change(t("Move"), Some(0x7872), |ed| set_world_affine(&mut ed.app.world, e, target));
                            }
                        }
                        Doing::Entity(..) => self.doing[i] = Doing::Nothing,
                        Doing::World => {
                            let by = before.hands[i].grip.position - xr.hands[i].grip.position;
                            self.move_user(last_origin * Affine3A::from_translation(by), last_origin);
                        }
                        Doing::Surface(k, offset) => {
                            let mut at = hand(i) * offset;
                            // The stick pushes it away along the beam and pulls it closer.
                            let stick = xr.hands[i].stick.y;
                            if stick.abs() > 0.15 {
                                let far = |a: &Affine3A| Vec3::from(a.translation).distance(head) / scale;
                                let by = stick * far(&at).max(0.3) * 1.5 * dt * scale;
                                let moved = Affine3A::from_translation(pose(&last_origin, &self.steady[i].shown).transform_vector3(Vec3::NEG_Z) * by) * at;
                                let (old, new) = (far(&at), far(&moved));
                                if (0.3..=6.0).contains(&new) || old < 0.3 && new > old || old > 6.0 && new < old {
                                    at = moved;
                                }
                            }
                            self.surfaces[k].at = at;
                            self.doing[i] = Doing::Surface(k, hand(i).inverse() * at);
                        }
                        _ => {}
                    }
                }
            }
        }
        buzz
    }

    /// Changes where the user stands. The panel and the keyboard come along.
    fn move_user(&mut self, to: Affine3A, from: Affine3A) {
        let s = to.to_scale_rotation_translation().0.x;
        if to.is_finite() && (0.01..=200.0).contains(&s) {
            self.origin = to;
            for k in [PANEL, KEYS] {
                self.surfaces[k].at = to * from.inverse() * self.surfaces[k].at;
            }
        }
    }

    /// The surface a hand is at, where on it, and how far away along its beam.
    fn touch(&mut self, i: usize, h: &XrHandState, o: Vec3, d: Vec3) -> Option<(usize, Vec2, f32)> {
        let inside = |u: Vec2| (0.0..=1.0).contains(&u.x) && (0.0..=1.0).contains(&u.y);
        // What is pressed keeps the hand until it lets go.
        let pressed = if let Doing::Click(k) = self.doing[i] { Some(k) } else { None };
        let tip = self.origin.transform_point3(h.poke());
        let was = self.poke[i].take();
        let mut beam: Option<(usize, Vec2, f32)> = None;
        for (k, s) in self.surfaces.iter().enumerate().filter(|(k, s)| s.shown && pressed.is_none_or(|p| p == *k)) {
            let inv = s.at.inverse();
            // Fingertip first. It presses by going through the surface from the front, and has to come back a
            // bit further to let go. The depth is in metres of real space, whatever the surface's scale.
            let p = inv.transform_point3(tip);
            let z = p.z * s.at.matrix3.x_axis.length() / self.scale();
            let was = was.filter(|w| w.0 == k).map(|w| w.1);
            let level = if was == Some(true) { 0.012 } else { 0.004 };
            let now = match was {
                _ if !inside(s.uv(p)) => None,
                _ if (level..0.05).contains(&z) => Some(false),
                Some(_) if (-0.1..level).contains(&z) => Some(true),
                _ => None,
            };
            if let Some(down) = now {
                self.poke[i] = Some((k, down));
                return Some((k, s.uv(p), 0.0));
            }
            let (lo, ld) = (inv.transform_point3(o), inv.transform_vector3(d));
            let t = -lo.z / ld.z;
            let at = s.uv(lo + ld * t);
            if t.is_finite() && t > 0.0 && lo.z > 0.0 && (inside(at) || pressed.is_some()) && beam.is_none_or(|b| t < b.2) {
                beam = Some((k, at.clamp(Vec2::ZERO, Vec2::ONE), t));
            }
        }
        // Dragged so far to the side that the beam misses even the surface's plane.
        beam.or_else(|| self.pointer.filter(|p| self.lead == i && pressed == Some(p.on)).map(|p| (p.on, p.at, self.scale())))
    }

    /// Whether a beam hits any surface within its edges.
    fn over_surface(&self, o: Vec3, d: Vec3) -> bool {
        self.surfaces.iter().filter(|s| s.shown).any(|s| {
            let inv = s.at.inverse();
            let (lo, ld) = (inv.transform_point3(o), inv.transform_vector3(d));
            let t = -lo.z / ld.z;
            let at = s.uv(lo + ld * t);
            t.is_finite() && t > 0.0 && lo.z > 0.0 && at.clamp(Vec2::ZERO, Vec2::ONE) == at
        })
    }
}

/// The closest entity with a shape within reach of a hand.
fn grab_near(w: &World, p: Vec3, reach: f32) -> Option<Entity> {
    let boxed = |g: &GlobalTransform, size: Vec3| {
        let a = g.affine();
        if a.matrix3.determinant().abs() < 1e-12 {
            return f32::MAX;
        }
        let local = a.inverse().transform_point3(p);
        let near = local.clamp(-size * 0.5, size * 0.5);
        a.transform_point3(near).distance(p)
    };
    let meshes = w.query::<(Entity, &GlobalTransform, &MeshRenderer)>().iter().map(|(e, g, _)| (e, boxed(g, Vec3::ONE), g.x.length().max(g.z.length())));
    let near = meshes
        // Floors and walls are not things to pick up by touching them.
        .filter(|(_, d, size)| *d < reach && *size < reach * 20.0)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    near.map(|n| n.0)
}

// ---- the session -------------------------------------------------------------------------------

/// Pixels of each surface, in the proportions of its size. At the usual distance this is about one and a
/// half times what a headset can show, since text gets blurry when it is resampled at the same density.
const PIXELS: [(u32, u32); SURFACES] = [(2400, 1536), (2400, 1536), (1536, 672), (648, 936)];
const UI_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub const UI_SCALE: f32 = 2.7;

/// Makes the interface forgiving for a pointer that is held in the air.
pub fn comfort(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| {
        s.interaction.interact_radius = 12.0;
        s.interaction.resize_grab_radius_side = 9.0;
    });
    ctx.options_mut(|o| {
        o.input_options.max_click_dist = 20.0;
        o.input_options.max_click_duration = 2.0;
    });
}

/// Bare hands get menus by holding still, which egui does once it is too late for a click. With the stick
/// for that, there is no need to hurry.
fn hold_still(ctx: &egui::Context, p: Option<Pointer>) {
    if let Some(p) = p.filter(|p| !p.down) {
        ctx.options_mut(|o| o.input_options.max_click_duration = if p.touch { HOLD as f64 } else { 2.0 });
    }
}

/// The texture behind a surface, and what goes into its interface.
struct Face {
    on: usize,
    view: wgpu::TextureView,
    pointer: Option<Pointer>,
    /// When it was last drawn, in seconds.
    drawn: f64,
    /// From the keyboard.
    typed: Vec<egui::Event>,
}
impl Face {
    fn new(r: &mut Renderer, on: usize) -> Face {
        let texture = r.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XR surface"),
            size: wgpu::Extent3d { width: PIXELS[on].0, height: PIXELS[on].1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: UI_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[UI_FORMAT.add_srgb_suffix()],
        });
        // The scene is lit in linear light, so there the surface is read as sRGB.
        let seen = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(UI_FORMAT.add_srgb_suffix()),
            usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
            ..Default::default()
        });
        r.register_panel(on as u32, &seen);
        Face { on, view: texture.create_view(&Default::default()), pointer: None, drawn: f64::MIN, typed: vec![] }
    }

    /// What egui gets to see, or nothing if it is not time to draw yet. That is at half rate, which
    /// nobody notices here but which saves a good part of each frame, and seldom if nothing is `busy`.
    fn input(&mut self, pointer: Option<Pointer>, time: f64, busy: bool) -> Option<egui::RawInput> {
        let p = pointer.filter(|p| p.on == self.on);
        let changed = p.map(|p| (p.down, p.right)) != self.pointer.map(|p| (p.down, p.right)) || !self.typed.is_empty();
        if !changed && time < self.drawn + if busy || p.is_some() { 0.02 } else { 0.5 } {
            return None;
        }
        self.drawn = time;
        let size = egui::vec2(PIXELS[self.on].0 as f32, PIXELS[self.on].1 as f32) / UI_SCALE;
        let mut events = pointer_events(self.pointer, p, size);
        events.append(&mut self.typed);
        self.pointer = p;
        let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), time: Some(time), events, focused: true, ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(UI_SCALE);
        Some(input)
    }
}

/// Everything in the headset but the headset itself, so that pictures can be made without one.
struct Stage {
    painter: Painter,
    ui: EditorUi,
    hands: Hands,
    before: XrState,
    panel: Face,
    /// Something on the panel moves by itself.
    busy: bool,
    /// Made when first needed.
    board: Option<(Canvas, Face)>,
    keys: Option<(Canvas, Face)>,
    menu: Option<(Canvas, Face)>,
    keyboard: Keyboard,
    /// The surface whose text is being edited, and when that was last so.
    typing: Option<usize>,
    typed_at: f64,
    typist: Typist,
    /// That text is being typed with a real keyboard, so the other one is not needed.
    hardware: bool,
    clipboard: String,
    /// Something was copied here that other programs should know of.
    copied: bool,
}

impl Stage {
    fn new(gpu: Gpu, format: wgpu::TextureFormat, dark: bool) -> Stage {
        let mut painter = Painter::new(gpu, UI_FORMAT, Some(format), dark);
        comfort(&painter.canvas.ctx);
        Stage {
            panel: Face::new(&mut painter.renderer, PANEL),
            painter,
            busy: true,
            ui: EditorUi::new(true),
            hands: Hands::default(),
            before: XrState::default(),
            board: None,
            keys: None,
            menu: None,
            keyboard: Keyboard::default(),
            typing: None,
            typed_at: f64::MIN,
            typist: Typist::default(),
            hardware: false,
            clipboard: String::new(),
            copied: false,
        }
    }

    /// Something happened on a real keyboard.
    fn key(&mut self, ed: &mut Editor, k: &KeyPress) {
        let events = self.typist.events(k, || self.clipboard.clone());
        let command = self.typist.command();
        if ed.mode == Mode::Play {
            let input = ed.app.world.resource_or_default::<Input>();
            // Also when a text has the keys by now, so that none stays pressed.
            if self.typing.is_none() || !k.pressed {
                k.apply(input);
            }
            // The game has them, but shortcuts still work, to stop it for example.
            if self.typing.is_none() && !command {
                return;
            }
        }
        self.hardware |= self.typing.is_some() && k.pressed;
        let on_board = self.typing.map_or(self.hands.surfaces[BOARD].shown && self.ui.looks_at_circuit(), |on| on == BOARD);
        if let Some(b) = self.board.as_mut().filter(|_| on_board) {
            b.1.typed.extend(events.iter().cloned());
            if self.typing.is_some() || !command {
                return;
            }
        }
        self.panel.typed.extend(events);
    }

    /// Remembers what an interface wants to have copied.
    fn copy(&mut self, out: &egui::PlatformOutput) {
        for c in &out.commands {
            if let egui::OutputCommand::CopyText(s) = c {
                (self.clipboard, self.copied) = (s.clone(), true);
            }
        }
    }

    /// Lets the hands do their work. Returns which of them should feel something.
    fn act(&mut self, ed: &mut Editor, state: &XrState, dt: f32) -> [bool; 2] {
        let playing = ed.mode == Mode::Play;
        self.hands.snap = self.ui.viewport.snap;
        self.hands.playing = playing;
        self.hands.dragging = egui::DragAndDrop::has_payload_of_type::<String>(&self.painter.canvas.ctx);
        (self.hands.gizmo.tool, self.hands.gizmo.local) = (self.ui.viewport.tool, self.ui.viewport.local);
        if playing {
            // The hands belong to the game; the panel can still be used, to stop it for example.
            self.hands.origin = xr_origin(&ed.app.world);
        }
        let r = &self.painter.renderer;
        let (head, scale) = (self.hands.origin.transform_point3(state.head.position), self.hands.scale());
        let pick = |w: &World, o: Vec3, d: Vec3| {
            let marker = markers(w, head, scale).into_iter().map(|m| (m.0, (m.1 - o).dot(d), m)).filter(|(_, t, m)| *t > 0.0 && m.1.distance(o + d * t) < m.2);
            marker.map(|m| (m.0, m.1)).chain(r.pick(w, o, d)).min_by(|a, b| a.1.total_cmp(&b.1))
        };
        let selected = ed.selection.clone();
        let buzz = self.hands.update(state, &self.before, ed, &pick, dt);
        self.before = *state;
        // Before the panel notices the release, or it would be a drop on whatever is at its edge.
        if let Some(at) = self.hands.dropped.take()
            && let Some(path) = egui::DragAndDrop::take_payload::<String>(&self.painter.canvas.ctx)
        {
            viewport::add_asset(ed, &path, at);
        }
        if std::mem::take(&mut self.hands.pressed_beside) || playing {
            self.hands.surfaces[MENU].shown = false;
        }
        if let Some((e, at)) = self.hands.menu.take() {
            // The menu is for all that is selected.
            if e.is_none_or(|e| !ed.selection.contains(&e)) {
                ed.selection = e.into_iter().collect();
            }
            self.ui.clicked_at = Some(at);
            self.hands.place_menu(&state.head, at);
            if let Some(m) = &mut self.menu {
                m.1.drawn = f64::MIN; // or it would show the last one
            }
        }
        if ed.selection != selected {
            self.ui.leave_circuit();
            self.panel.drawn = f64::MIN; // show it at once
        }
        if let Some(redo) = self.hands.circuit_step.take() {
            self.ui.circuit_step(redo);
        }
        buzz
    }

    /// Draws the interfaces that need it.
    fn interface(&mut self, ed: &mut Editor, head: &Pose, time: f64) {
        let p = self.hands.pointer;
        // Shortcuts work even if nobody sees it.
        if (self.hands.surfaces[PANEL].shown || !self.panel.typed.is_empty())
            && { hold_still(&self.painter.canvas.ctx, p); true }
            // Drawing all of it is much work, which the scene needs more, above all while the user moves.
            && let Some(input) = self.panel.input(p, time, self.busy || self.hands.edits())
        {
            let out = self.painter.frame(&mut self.ui, ed, input, &self.panel.view, PIXELS[PANEL]);
            self.busy = out.repaint_after.as_millis() < 100;
            self.copy(&out.platform);
        }

        let dark = self.painter.canvas.ctx.global_style().visuals.dark_mode;
        let make = |r: &mut Renderer, on| {
            let c = Canvas::new(&r.gpu, UI_FORMAT, dark);
            comfort(&c.ctx);
            (c, Face::new(r, on))
        };
        let paint = |(c, f): &mut (Canvas, Face), gpu: &Gpu, input, ui: &mut dyn FnMut(&mut egui::Ui)| {
            c.ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
            let out = c.ctx.clone().run_ui(input, |u| ui(u));
            c.paint(gpu, out, &f.view, PIXELS[f.on], wgpu::Color::TRANSPARENT).platform
        };

        let circuit = self.ui.circuit_on_board().map(str::to_string);
        let shown = std::mem::replace(&mut self.hands.surfaces[BOARD].shown, circuit.is_some());
        if let Some(path) = circuit {
            if std::mem::take(&mut self.ui.bring_board) || !shown {
                let all = runners(ed, &path);
                let e = ed.selection.iter().find(|e| all.contains(e)).or(all.first());
                self.hands.place_board(head, e.map(|e| world_affine(&ed.app.world, *e).translation.into()));
            }
            let board = self.board.get_or_insert_with(|| make(&mut self.painter.renderer, BOARD));
            // What happens on the panel may concern it too.
            hold_still(&board.0.ctx, p);
            if let Some(input) = board.1.input(p, time, p.is_some()) {
                let out = paint(board, &self.painter.renderer.gpu, input, &mut |u| self.ui.board(u, ed));
                self.copy(&out);
            }
        }

        if self.hands.surfaces[MENU].shown {
            let menu = self.menu.get_or_insert_with(|| make(&mut self.painter.renderer, MENU));
            if let Some(input) = menu.1.input(p, time, false) {
                let mut chosen = false;
                paint(menu, &self.painter.renderer.gpu, input, &mut |u| {
                    let frame = egui::Frame::menu(u.style());
                    frame.show(u, |u| {
                        u.spacing_mut().item_spacing.y = 1.0;
                        self.ui.scene_menu(u, ed);
                    });
                    chosen |= u.input(|i| i.pointer.primary_clicked());
                });
                if chosen {
                    self.hands.surfaces[MENU].shown = false;
                    // Names are typed there, and what to add is chosen there.
                    if (self.ui.wants_panel() || ed.open_next.is_some()) && self.hands.panel_is_away(head) {
                        self.hands.summon(head);
                    }
                    self.panel.drawn = f64::MIN;
                }
            }
        }

        // The keyboard follows whichever text got the focus last.
        let focus = |on: usize| match on {
            PANEL => self.hands.surfaces[PANEL].shown && self.painter.canvas.ctx.text_edit_focused(),
            _ => self.hands.surfaces[BOARD].shown && self.board.as_ref().is_some_and(|b| b.0.ctx.text_edit_focused()),
        };
        let other = [PANEL, BOARD].into_iter().find(|k| Some(*k) != self.typing && focus(*k));
        let old = self.typing;
        self.typing = other.or(old.filter(|k| focus(*k)));
        if let (Some(old), true) = (old, other.is_some()) {
            // One text at a time.
            let c = if old == PANEL { Some(&self.painter.canvas) } else { self.board.as_ref().map(|b| &b.0) };
            c.inspect(|c| c.ctx.memory_mut(|m| m.stop_text_input()));
        }
        self.hardware &= self.typing.is_some() && other.is_none();
        self.hands.surfaces[KEYS].shown = self.typing.is_some() && !self.hardware;
        let Some(on) = self.typing else { return };
        // Going from one text to the next leaves it where it is.
        if time - std::mem::replace(&mut self.typed_at, time) > 0.5 {
            self.hands.place_keys(head);
        }
        let keys = self.keys.get_or_insert_with(|| make(&mut self.painter.renderer, KEYS));
        if let Some(input) = keys.1.input(p, time, false) {
            let mut typed = vec![];
            paint(keys, &self.painter.renderer.gpu, input, &mut |u| typed.extend(self.keyboard.ui(u)));
            match (on, &mut self.board) {
                (BOARD, Some(b)) => b.1.typed.extend(typed),
                _ => self.panel.typed.extend(typed),
            }
        }
    }

    fn overlay(&self, ed: &Editor, state: &XrState) -> Overlay {
        let mut o = Overlay::default();
        viewport::decorate(&mut o, ed, &self.painter.renderer, true);
        let blue = Color::rgb(0.35, 0.7, 1.0);
        let (head, scale) = (self.hands.origin.transform_point3(state.head.position), self.hands.scale());
        if ed.mode != Mode::Play {
            for (e, at, size, color) in markers(&ed.app.world, head, scale) {
                let half = Vec3::Y * size * 0.35;
                o.bar(at - half, at + half, [size * 0.7; 2], if self.hands.hover.contains(&Some(e)) { Color::WHITE } else { color }, false);
            }
            self.hands.gizmo.draw(&mut o, ed, head, scale, self.hands.handle);
        }
        for i in 0..2 {
            if let Some((a, b)) = self.hands.beams[i] {
                o.bar(a, b, [0.003 * scale, 0.0015 * scale], blue, true);
            }
            if let Some(e) = self.hands.hover[i] {
                let w = &ed.app.world;
                if let Some((c, s)) = self.painter.renderer.mesh_box(w, e) {
                    o.cube(&(world_affine(w, e) * Affine3A::from_scale_rotation_translation(s * 1.02, Quat::IDENTITY, c)), Color::WHITE, true);
                }
            }
            hand_lines(&mut o, &state.hands[i], &self.hands.origin);
        }
        o.panels.extend(self.hands.surfaces.iter().enumerate().filter(|(_, s)| s.shown).map(|(k, s)| (s.quad(), k as u32)));
        // A thread from the circuit to what runs it. There may be hundreds of those.
        let board = &self.hands.surfaces[BOARD];
        if let Some(path) = self.ui.board_path().filter(|_| board.shown) {
            for e in runners(ed, path).into_iter().take(16) {
                let at = world_affine(&ed.app.world, e).translation.into();
                let edge = board.uv(board.at.inverse().transform_point3(at)).clamp(Vec2::ZERO, Vec2::ONE);
                o.bar(board.at.transform_point3(board.local(edge)), at, [0.004 * scale, 0.002 * scale], Color::rgb(0.55, 0.35, 0.9), false);
            }
        }
        // Where the pointer is.
        if let Some(at) = self.hands.drop_at {
            o.cube(&Affine3A::from_scale_rotation_translation(Vec3::splat(0.05 * scale), Quat::IDENTITY, at), Color::WHITE, true);
        } else if let Some(p) = self.hands.pointer {
            let pressed = p.down || p.right;
            let s = &self.hands.surfaces[p.on];
            let at = s.at * Affine3A::from_translation(s.local(p.at) + Vec3::Z * 0.002);
            o.circle(&at, if pressed { 0.005 } else { 0.009 }, Color::WHITE, true);
            let (a, b) = (at.transform_point3(Vec3::ZERO), at.transform_point3(Vec3::Z * 0.001));
            o.bar(a, b, [0.005 * scale; 2], if pressed { Color::WHITE } else { blue }, true);
        }
        o
    }
}

/// The entities that run a circuit or are drawn with a shader, given as a path in the project.
fn runners(ed: &Editor, path: &str) -> Vec<Entity> {
    let w = &ed.app.world;
    let path = path.strip_prefix("assets/").unwrap_or(path);
    let circuits = w.query::<(Entity, &Circuit)>().iter().map(|(e, c)| (e, c.graph));
    circuits.chain(w.query::<(Entity, &MeshRenderer)>().iter().map(|(e, m)| (e, m.shader))).filter(|(_, a)| w.str(a.0) == path).map(|(e, _)| e).collect()
}

/// A running headset session with its own GPU device.
pub struct Session {
    stage: Stage,
    xr: Xr,
    start: Instant,
}

impl Session {
    pub fn start() -> Result<Session, String> {
        let (xr, g) = Xr::start("Dumb Engine")?;
        eprintln!("{}: up to {}x{} per eye", xr.runtime, xr.size.0, xr.size.1);
        let gpu = Gpu { instance: g.instance, adapter: g.adapter, device: g.device, queue: g.queue };
        let mut stage = Stage::new(gpu, xr.format, true);
        stage.ui.can_passthrough = xr.can_passthrough;
        Ok(Session { stage, start: Instant::now(), xr })
    }

    /// Of the panel.
    pub fn ui(&mut self) -> &mut EditorUi {
        &mut self.stage.ui
    }

    /// Whether this program is in front, and not a menu of the system.
    #[cfg(target_os = "linux")]
    pub fn focused(&self) -> bool {
        self.xr.focused
    }

    /// Something happened on a real keyboard. `clipboard` has what other programs copied, if that is known.
    pub fn key(&mut self, ed: &mut Editor, k: &KeyPress, clipboard: Option<String>) {
        if let Some(c) = clipboard {
            self.stage.clipboard = c;
        }
        self.stage.key(ed, k);
    }

    /// Whether the next key is a shortcut.
    pub fn command(&self) -> bool {
        self.stage.typist.command()
    }

    /// What was copied since the last time.
    pub fn copied(&mut self) -> Option<String> {
        std::mem::take(&mut self.stage.copied).then(|| self.stage.clipboard.clone())
    }

    /// Starts over for another project. Nothing that belongs to the old one is of use.
    pub fn restart(&mut self) {
        let old = &self.stage;
        let dark = old.painter.canvas.ctx.global_style().visuals.dark_mode;
        let mut new = Stage::new(old.painter.renderer.gpu.clone(), self.xr.format, dark);
        (new.ui.can_passthrough, new.ui.projects) = (old.ui.can_passthrough, old.ui.projects.clone());
        self.stage = new;
    }

    /// Runs one frame. Returns false when the session has ended.
    pub fn frame(&mut self, ed: &mut Editor) -> Result<bool, String> {
        match self.xr.poll() {
            Status::Exit => return Ok(false),
            Status::Idle => {
                std::thread::sleep(std::time::Duration::from_millis(10));
                return Ok(true);
            }
            Status::Running => {}
        }
        let s = &mut self.stage;
        if s.ui.want_xr.take() == Some(false) {
            self.xr.request_exit();
        }
        ed.poll();
        s.painter.follow_assets(ed);
        let mut f = self.xr.begin(s.painter.renderer.gpu_time)?;
        let (state, dt) = (f.state, f.dt);

        if ed.mode == Mode::Play {
            ed.app.world.resource_or_default::<Input>().xr = state;
            ed.update(dt);
        }
        for (i, b) in s.act(ed, &state, dt).into_iter().enumerate() {
            if b {
                self.xr.haptic(i, 0.35, 0.02);
            }
        }
        s.interface(ed, &state.head, self.start.elapsed().as_secs_f64());
        if ed.mode != Mode::Play {
            ed.update(0.0);
        }
        // A running game decides for itself.
        let passthrough = if ed.mode == Mode::Play { xr_passthrough(&ed.app.world) } else { s.ui.passthrough };
        let passthrough = passthrough && self.xr.can_passthrough;
        if let Some(t) = self.xr.targets(&mut f)? {
            let o = s.overlay(ed, &state);
            let background = Color([0.02, 0.022, 0.028, if passthrough { 0.0 } else { 1.0 }]);
            let cam = Camera { near: 0.02 * s.hands.scale().min(1.0), background, ..Default::default() };
            let targets = [0, 1].map(|i| Target { view: &t[i], size: self.xr.size, area: f.size, camera: dumb_runtime::eye_camera(&f.eyes[i], s.hands.origin, &cam) });
            s.painter.renderer.render(&mut ed.app.world, &targets, &o);
        }
        self.xr.end(f, passthrough)?;
        Ok(true)
    }
}

/// What someone in the headset sees with a file open, looking at the circuit's board if there is one.
/// With `search`, the list of chips and the keyboard are there too, and with `menu` that of what is selected.
pub fn picture(ed: &mut Editor, open: Option<&str>, search: bool, menu: bool, size: (u32, u32), dark: bool) -> Result<image::RgbaImage, String> {
    let gpu = Gpu::headless()?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("headset"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut s = Stage::new(gpu, format, dark);
    s.ui.can_passthrough = true;
    let mut state = XrState { active: true, ..Default::default() };
    state.head.position = vec3(0.0, 1.6, 0.0);
    s.hands.origin = Affine3A::from_translation(vec3(0.0, 0.0, 6.0));
    ed.update(0.0);
    for i in 0..12 {
        s.act(ed, &state, 0.02);
        s.interface(ed, &state.head, i as f64);
        match i {
            0 => _ = open.inspect(|f| s.ui.open(ed, f)),
            2 if s.hands.surfaces[BOARD].shown => {
                let to = s.hands.origin.inverse().transform_point3(s.hands.surfaces[BOARD].at.translation.into());
                state.head.rotation = Transform { position: state.head.position, ..Default::default() }.looking_at(to).rotation * Quat::from_rotation_x(-0.15);
                if search {
                    s.ui.ask(crate::ui::Ask::AddChip([0.0; 2]));
                }
            }
            _ => {}
        }
    }
    if let Some(&e) = ed.selection.first().filter(|_| menu) {
        let at: Vec3 = world_affine(&ed.app.world, e).translation.into();
        s.hands.surfaces[PANEL].shown = false;
        s.hands.menu = Some((Some(e), at));
        let to = s.hands.origin.inverse().transform_point3(at);
        state.head.rotation = Transform { position: state.head.position, ..Default::default() }.looking_at(to).rotation;
        for i in 12..15 {
            s.act(ed, &state, 0.02);
            s.interface(ed, &state.head, i as f64);
        }
    }
    let t = vec2(size.0 as f32 / size.1 as f32, 1.0);
    let eye = dumb_xr::Eye { pose: state.head, tangents: [-t.x, t.x, -t.y, t.y] };
    let camera = dumb_runtime::eye_camera(&eye, s.hands.origin, &Camera { near: 0.02, background: Color::rgb(0.02, 0.022, 0.028), ..Default::default() });
    let o = s.overlay(ed, &state);
    let view = texture.create_view(&Default::default());
    s.painter.renderer.render(&mut ed.app.world, &[Target { view: &view, size, area: size, camera }], &o);
    image::RgbaImage::from_raw(size.0, size.1, s.painter.renderer.gpu.read_texture(&texture)).ok_or("bad image size".into())
}

/// Lights and cameras have no shape, so they get one to point at: entity, place, size and colour.
fn markers(w: &World, head: Vec3, scale: f32) -> Vec<(Entity, Vec3, f32, Color)> {
    let size = |at: Vec3| (at.distance(head) * 0.03).max(0.04 * scale);
    let mut out: Vec<_> = w.query::<(Entity, &GlobalTransform, &Light)>().iter().map(|(e, g, l)| (e, g.t, size(g.t), Color::rgb(l.color.0[0], l.color.0[1], l.color.0[2]))).collect();
    out.extend(w.query::<(Entity, &GlobalTransform)>().with::<Camera>().iter().map(|(e, g)| (e, g.t, size(g.t), Color::rgb(0.3, 0.33, 0.4))));
    out
}

/// Bones of a tracked hand, or a small cross for a controller.
fn hand_lines(o: &mut Overlay, h: &XrHandState, origin: &Affine3A) {
    let c = Color::rgb(0.8, 0.85, 0.95);
    match &h.joints {
        // With a controller they are only a guess.
        Some(j) if h.source == HandSource::Hands => {
            let p = |i: usize| origin.transform_point3(j[i].position);
            // Wrist to thumb (2..=5) and to each finger (four groups of five joints).
            for (first, last) in [(2, 5), (6, 10), (11, 15), (16, 20), (21, 25)] {
                o.line(p(joint::WRIST), p(first), c, true);
                (first..last).for_each(|k| o.line(p(k), p(k + 1), c, true));
            }
        }
        _ if h.active() => {
            let a = *origin * h.grip.affine();
            for d in [Vec3::X, Vec3::Y, Vec3::Z] {
                o.line(a.transform_point3(d * 0.03), a.transform_point3(d * -0.03), c, true);
            }
        }
        _ => {}
    }
}

fn pointer_events(old: Option<Pointer>, new: Option<Pointer>, size: egui::Vec2) -> Vec<egui::Event> {
    let pos = |p: Pointer| egui::pos2(p.at.x * size.x, p.at.y * size.y);
    let button = |p: Pointer, button, pressed: bool| egui::Event::PointerButton { pos: pos(p), button, pressed, modifiers: Default::default() };
    use egui::PointerButton::{Primary, Secondary};
    // egui has menus for fingers that are held still, but wants to hear of them besides the pointer.
    let touch = |p: Pointer, phase| egui::Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase, pos: pos(p), force: None };
    let mut v = vec![];
    match (old, new) {
        (_, Some(n)) => {
            v.push(egui::Event::PointerMoved(pos(n)));
            if n.down != old.is_some_and(|o| o.down) {
                if n.touch || old.is_some_and(|o| o.touch) {
                    v.push(touch(n, if n.down { egui::TouchPhase::Start } else { egui::TouchPhase::End }));
                }
                v.push(button(n, Primary, n.down));
            }
            if n.right != old.is_some_and(|o| o.right) {
                v.push(button(n, Secondary, n.right));
            }
            if n.scroll.length() > 0.2 {
                let delta = egui::vec2(-n.scroll.x, n.scroll.y) * 14.0;
                v.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Default::default() });
            }
        }
        (Some(o), None) => {
            if o.down {
                if o.touch {
                    v.push(touch(o, egui::TouchPhase::Cancel));
                }
                v.push(button(o, Primary, false));
            }
            if o.right {
                v.push(button(o, Secondary, false));
            }
            v.push(egui::Event::PointerGone);
        }
        (None, None) => {}
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tests::{Temp, editor};

    struct Sim {
        ed: Editor,
        _t: Temp,
        hands: Hands,
        now: XrState,
        before: XrState,
    }
    impl Sim {
        fn new(name: &str) -> Self {
            let (ed, _t) = editor(name, false);
            let mut now = XrState { active: true, ..Default::default() };
            now.head.position = vec3(0.0, 1.6, 0.0);
            for (i, h) in now.hands.iter_mut().enumerate() {
                h.source = HandSource::Hands;
                h.grip.position = vec3(i as f32 * 0.4 - 0.2, 1.0, -0.3);
                h.aim = h.grip;
            }
            let mut s = Sim { ed, _t, hands: Hands { placed: true, ..Default::default() }, now, before: now };
            s.hands.surfaces[PANEL].shown = false;
            s.step(None);
            s
        }
        fn step(&mut self, hit: Option<(Entity, f32)>) {
            self.hands.update(&self.now, &self.before, &mut self.ed, &|_, _, _| hit, 1.0 / 72.0);
            self.before = self.now;
        }
        fn at(&self, e: Entity) -> Vec3 {
            world_affine(&self.ed.app.world, e).translation.into()
        }
    }

    #[test]
    fn far_grab_moves_and_undoes_in_one_step() {
        let mut s = Sim::new("xr-far");
        let e = s.ed.app.world.find("Pickup").unwrap();
        let start = s.at(e);
        s.now.hands[1].select = 1.0;
        s.step(Some((e, 3.0)));
        assert_eq!(s.ed.selection, [e]);
        s.now.hands[1].grip.position.y += 0.005;
        s.step(None);
        assert!(s.at(e) == start && s.ed.history().0.is_empty(), "selecting does not move");
        s.now.hands[1].grip.position.y += 0.02;
        s.step(None); // from here on it follows
        for _ in 0..10 {
            s.now.hands[1].grip.position.y += 0.05;
            s.step(None);
        }
        assert!((s.at(e) - start - Vec3::Y * 0.5).length() < 1e-3);
        // A noisy half-open pinch does not drop it.
        s.now.hands[1].select = 0.5;
        s.now.hands[1].grip.position.y += 0.1;
        s.step(None);
        assert!((s.at(e) - start - Vec3::Y * 0.6).length() < 1e-3);
        s.now.hands[1].select = 0.0;
        s.step(None);
        s.now.hands[1].grip.position.y += 1.0;
        s.step(None);
        assert!((s.at(e) - start - Vec3::Y * 0.6).length() < 1e-3, "let go");
        assert_eq!(s.ed.history().0.len(), 1);
        s.now.hands[1].primary = true;
        s.step(None);
        s.step(None); // holding the button undoes only once
        assert!((s.at(e) - start).length() < 1e-4);
    }

    #[test]
    fn two_hands_scale_an_object() {
        let mut s = Sim::new("xr-scale");
        let e = s.ed.app.world.find("Pickup").unwrap();
        for i in 0..2 {
            s.now.hands[i].select = 1.0;
        }
        s.step(Some((e, 2.0)));
        for _ in 0..8 {
            s.now.hands[0].grip.position.x -= 0.025;
            s.now.hands[1].grip.position.x += 0.025;
            s.step(None);
        }
        let k = s.ed.app.world.get::<Transform>(e).unwrap().scale;
        assert!((k - Vec3::splat(2.0)).length() < 0.02, "hands twice as far apart: {k}");
    }

    #[test]
    fn fists_in_the_air_move_the_world() {
        let mut s = Sim::new("xr-world");
        let world_point = |s: &Sim, i: usize| s.hands.origin.transform_point3(s.now.hands[i].grip.position);
        for i in 0..2 {
            s.now.hands[i].grab = 1.0;
        }
        s.step(None);
        let held = [world_point(&s, 0), world_point(&s, 1)];
        // Spread, turn and lift the hands. What they hold must stay in them.
        for k in 1..=20 {
            let a = k as f32 * 0.03;
            let r = 0.2 + k as f32 * 0.02;
            for i in 0..2 {
                let side = if i == 0 { -1.0 } else { 1.0 };
                s.now.hands[i].grip.position = vec3(a.cos() * r * side, 1.0 + k as f32 * 0.01, -0.3 - a.sin() * r * side);
            }
            s.step(None);
        }
        for i in 0..2 {
            assert!(world_point(&s, i).distance(held[i]) < 1e-3, "{} vs {}", world_point(&s, i), held[i]);
        }
        assert!((s.hands.scale() - 1.0 / 3.0).abs() < 0.01, "a larger world is a smaller user");
        assert!(s.ed.history().0.is_empty(), "nothing in the scene changed");
    }

    #[test]
    fn panel_by_finger_and_by_beam() {
        let mut s = Sim::new("xr-panel");
        s.hands.summon(&s.now.head);
        let point = |s: &Sim, uv: Vec2, z: f32| s.hands.surfaces[PANEL].at.transform_point3(s.hands.surfaces[PANEL].local(uv) + Vec3::Z * z);
        // Beam: aim from the head's position at a point on the panel.
        let target = point(&s, vec2(0.25, 0.75), 0.0);
        let aim = Transform { position: s.now.head.position, ..Default::default() }.looking_at(target);
        s.now.hands[1].aim = Pose { position: aim.position, rotation: aim.rotation };
        s.step(None);
        let p = s.hands.pointer.unwrap();
        assert!((p.at - vec2(0.25, 0.75)).length() < 1e-3 && !p.down);
        s.now.hands[1].select = 1.0;
        s.step(None);
        assert!(s.hands.pointer.unwrap().down);
        s.now.hands[1].select = 0.0;
        s.now.hands[1].aim.rotation = Quat::from_rotation_y(3.1);
        s.step(None);
        // Finger.
        let mut j = [Pose::default(); joint::COUNT];
        for (z, down) in [(0.03, false), (0.0, true), (-0.02, true)] {
            j[joint::INDEX_TIP].position = point(&s, vec2(0.6, 0.4), z);
            s.now.hands[0].joints = Some(j);
            s.step(None);
            let p = s.hands.pointer.unwrap();
            assert!((p.at - vec2(0.6, 0.4)).length() < 1e-3);
            assert_eq!(p.down, down, "at {z}");
        }
    }

    #[test]
    fn pointer_becomes_clicks() {
        let p = |down| Some(Pointer { on: PANEL, at: vec2(0.5, 0.5), down, right: false, touch: false, scroll: Vec2::ZERO });
        let s = egui::vec2(100.0, 100.0);
        assert_eq!(pointer_events(p(false), p(true), s).len(), 2);
        assert_eq!(pointer_events(p(true), p(true), s).len(), 1);
        let right = |right| Some(Pointer { right, ..p(false).unwrap() });
        let secondary = |v: Vec<egui::Event>, down| v.iter().any(|e| matches!(e, egui::Event::PointerButton { button: egui::PointerButton::Secondary, pressed, .. } if *pressed == down));
        assert!(secondary(pointer_events(right(false), right(true), s), true) && secondary(pointer_events(right(true), None, s), false));
        assert!(matches!(pointer_events(p(true), None, s)[..], [egui::Event::PointerButton { pressed: false, .. }, egui::Event::PointerGone]));
    }

    /// Aims a hand at a point in the world.
    fn aim(s: &mut Sim, hand: usize, from: Vec3, at: Vec3) {
        let t = Transform { position: from, ..Default::default() }.looking_at(at);
        s.now.hands[hand].aim = Pose { position: t.position, rotation: t.rotation };
    }

    #[test]
    fn handles_move_turn_and_scale() {
        use viewport::Tool;
        for tool in [Tool::Move, Tool::Rotate, Tool::Scale] {
            let mut s = Sim::new(&format!("xr-handle-{tool:?}"));
            let e = s.ed.app.world.find("Pickup").unwrap();
            let at = s.at(e);
            s.ed.selection = vec![e];
            s.hands.gizmo.tool = tool;
            s.now.head.position = at + Vec3::Z * 2.0; // so its size is 0.4
            for h in &mut s.now.hands {
                h.grip.position = at + vec3(0.3, -0.3, 1.8);
            }
            let old = *s.ed.app.world.get::<Transform>(e).unwrap();
            let from = at + vec3(0.1, -0.2, 1.8);
            // The ring about Y is seen from its edge here. Beside the front, where another ring crosses it.
            let (sin, cos) = 0.5f32.sin_cos();
            let ring = at + vec3(sin, 0.0, cos) * 0.36;
            let (a, b) = if tool == Tool::Rotate { (ring, ring + vec3(cos, 0.0, -sin) * 0.1) } else { (at + Vec3::X * 0.3, at + Vec3::X * 0.6) };
            aim(&mut s, 0, from, from + Vec3::Z);
            aim(&mut s, 1, from, a);
            s.step(None);
            let axis = if tool == Tool::Rotate { 1 } else { 0 };
            assert_eq!(s.hands.handle[1], Some(axis), "{tool:?}");
            s.now.hands[1].select = 1.0;
            s.step(None);
            s.step(None);
            assert!(s.ed.history().0.is_empty(), "touching a handle changes nothing");
            aim(&mut s, 1, from, b);
            s.step(None);
            let new = *s.ed.app.world.get::<Transform>(e).unwrap();
            match tool {
                Tool::Move => assert!((s.at(e) - at - Vec3::X * 0.3).length() < 2e-3, "{}", s.at(e) - at),
                Tool::Rotate => assert!((old.rotation.inverse() * new.rotation).to_scaled_axis().distance(Vec3::Y * (0.1 / 0.36)) < 0.02),
                Tool::Scale => assert!((new.scale / old.scale - vec3(2.0, 1.0, 1.0)).length() < 0.02, "{}", new.scale / old.scale),
            }
            s.now.hands[1].select = 0.0;
            s.step(None);
            assert_eq!(s.ed.history().0.len(), 1);
        }
    }

    #[test]
    fn hands_do_not_disturb_each_other_on_the_panel() {
        let mut s = Sim::new("xr-two");
        s.hands.summon(&s.now.head);
        let point = |s: &Sim, x: f32| s.hands.surfaces[PANEL].at.transform_point3(vec3(x, 0.0, 0.0));
        let head = s.now.head.position;
        for (i, x) in [(0, -0.2), (1, 0.2)] {
            let to = point(&s, x);
            aim(&mut s, i, head, to);
            s.now.hands[i].source = HandSource::Controller;
        }
        // Clicking with one hand while the other points at the panel too, with fingers resting on the grip.
        for i in [0, 1, 0] {
            s.now.hands[i].grab = 0.6;
            s.now.hands[i].select = 0.6;
            s.step(None);
            let p = s.hands.pointer.unwrap();
            assert!(p.down && (p.at.x - 0.5 - [-0.2, 0.2][i]).abs() < 1e-3, "{p:?}");
            s.now.hands[i].select = 0.0;
            s.step(None);
            assert!(!s.hands.pointer.unwrap().down);
        }
        // Squeezed hard, the trigger still clicks rather than dragging the panel.
        s.now.hands[1].aim.rotation = Quat::from_rotation_y(3.1);
        s.now.hands[1].grab = 1.0;
        s.step(None);
        let to = point(&s, 0.2);
        s.now.hands[1].grab = 0.8;
        s.now.hands[1].select = 0.0;
        s.hands.doing[1] = Doing::Nothing;
        aim(&mut s, 1, head, to);
        s.step(None);
        s.now.hands[1].select = 1.0;
        s.step(None);
        assert!(s.hands.pointer.unwrap().down && s.hands.doing[1] == Doing::Click(PANEL));
    }

    #[test]
    fn aim_is_steady() {
        let turned = |a: f32| Pose { rotation: Quat::from_rotation_y(a), ..Default::default() };
        let angle = |p: Pose| p.rotation.to_scaled_axis().y;
        let mut s = Steady::default();
        let dt = 1.0 / 90.0;
        let mut worst = 0f32;
        for i in 0..200 {
            let a = angle(s.follow(&turned(if i % 2 == 0 { 0.001 } else { -0.001 }), 0.0, dt));
            worst = if i > 50 { worst.max(a.abs()) } else { 0.0 };
        }
        assert!(worst < 0.0005, "shaking is at least halved: {worst}");
        assert!((angle(s.follow(&turned(0.5), 0.0, dt)) - 0.5).abs() < 1e-3, "no delay for fast hands");
        assert!((angle(s.follow(&turned(0.512), 0.4, dt)) - 0.5).abs() < 1e-3, "pulling the trigger does not move it");
        (0..60).for_each(|_| _ = s.follow(&turned(0.6), 1.0, dt));
        assert!((angle(s.shown) - 0.6).abs() < 1e-3, "but dragging does");
    }

    #[test]
    fn stick_pushes_and_hands_stretch_what_they_grab() {
        let mut s = Sim::new("xr-push");
        s.hands.summon(&s.now.head);
        let head = s.now.head.position;
        let far = |s: &Sim| Vec3::from(s.hands.surfaces[PANEL].at.translation).distance(head);
        let to = s.hands.surfaces[PANEL].at.translation.into();
        aim(&mut s, 1, head, to);
        s.now.hands[1].grab = 1.0;
        s.step(None);
        let (start, turn) = (far(&s), s.hands.surfaces[PANEL].at.matrix3);
        s.now.hands[1].stick.y = 1.0;
        (0..36).for_each(|_| s.step(None));
        let pushed = far(&s);
        assert!(pushed > start * 1.5, "{start} -> {pushed}");
        assert!(s.hands.surfaces[PANEL].at.matrix3.abs_diff_eq(turn, 1e-4), "only moves");
        (0..1000).for_each(|_| s.step(None));
        assert!((5.5..=6.0).contains(&far(&s)), "not out of sight: {}", far(&s));
        s.now.hands[1].stick.y = -1.0;
        (0..1000).for_each(|_| s.step(None));
        assert!((0.3..0.4).contains(&far(&s)), "not into the face: {}", far(&s));
        s.now.hands[1].stick.y = 0.0;
        // The other hand takes hold too.
        let to = s.hands.surfaces[PANEL].at.translation.into();
        aim(&mut s, 0, head, to);
        s.now.hands[0].grab = 1.0;
        s.step(None);
        let apart = s.now.hands[1].grip.position.x - s.now.hands[0].grip.position.x;
        s.now.hands[0].grip.position.x -= apart * 0.5;
        s.step(None);
        let size = s.hands.surfaces[PANEL].at.matrix3.x_axis.length();
        assert!((size - 1.5).abs() < 0.01, "{size}");
        assert!(s.ed.history().0.is_empty());
    }

    #[test]
    fn board_stands_in_the_world() {
        let mut s = Sim::new("xr-board");
        let head = s.now.head;
        s.hands.summon(&head);
        // Something behind the panel, a bit to the left: the board goes to the left of the panel.
        s.hands.place_board(&head, Some(vec3(-0.5, 1.0, -5.0)));
        s.hands.surfaces[BOARD].shown = true;
        let b = s.hands.surfaces[BOARD];
        let at: Vec3 = b.at.translation.into();
        assert!(at.x < -1.0 && b.at.transform_vector3(Vec3::Z).dot(head.position - at) > 0.0, "faces the user: {at}");
        for uv in [vec2(0.02, 0.5), vec2(0.5, 0.5), vec2(0.98, 0.5)] {
            aim(&mut s, 1, head.position, b.at.transform_point3(b.local(uv)));
            s.step(None);
            let p = s.hands.pointer.unwrap();
            assert!(p.on == BOARD && (p.at - uv).length() < 1e-3, "the panel is not in the way: {p:?}");
        }
        // Undo is the circuit's while pointing at it.
        s.now.hands[1].primary = true;
        s.step(None);
        assert_eq!(s.hands.circuit_step.take(), Some(false));
        s.now.hands[1].primary = false;
        // Moving oneself takes the panel along, and leaves the board.
        let panel = s.hands.surfaces[PANEL].at.translation;
        for h in &mut s.now.hands {
            h.aim.rotation = Quat::from_rotation_y(3.1);
        }
        s.step(None);
        s.now.hands[0].grab = 1.0;
        s.step(None);
        s.now.hands[0].grip.position.z += 0.5;
        s.step(None);
        assert_eq!(s.hands.surfaces[BOARD].at, b.at);
        assert!((s.hands.surfaces[PANEL].at.translation - panel).length() > 0.4);
    }

    #[test]
    fn stick_is_the_right_button() {
        for hand in 0..2 {
            let mut s = Sim::new(&format!("xr-stick-{hand}"));
            s.hands.summon(&s.now.head);
            let (head, to) = (s.now.head.position, s.hands.surfaces[PANEL].at.translation.into());
            s.now.hands[hand].source = HandSource::Controller;
            aim(&mut s, hand, head, to);
            s.now.hands[hand].stick_down = true;
            s.now.hands[hand].stick.y = 0.5;
            s.step(None);
            let p = s.hands.pointer.unwrap();
            assert!(p.right && !p.down && p.scroll == Vec2::ZERO, "{p:?}");
            s.now.hands[hand].stick_down = false;
            s.step(None);
            let p = s.hands.pointer.unwrap();
            assert!(!p.right && p.scroll != Vec2::ZERO);
        }
        // It holds nothing in the scene.
        let mut s = Sim::new("xr-stick-scene");
        let e = s.ed.app.world.find("Pickup").unwrap();
        s.now.hands[1].source = HandSource::Controller;
        s.now.hands[1].stick_down = true;
        s.step(Some((e, 3.0)));
        assert!(s.ed.selection.is_empty() && s.hands.doing[1] == Doing::Nothing);
    }

    /// The whole way: a controller opens a menu, moves a file to another folder, and puts one in the scene.
    #[test]
    fn files_have_menus_and_can_be_dragged() {
        let gpu = match Gpu::headless() {
            Ok(g) => g,
            Err(e) => return eprintln!("skipped: {e}"),
        };
        let (mut ed, t) = editor("xr-files", false);
        let assets = t.0.join("assets");
        for f in ["pics/a.svg", "b.svg"] {
            write_file(&assets.join(f), "<svg xmlns='http://www.w3.org/2000/svg' width='2' height='1'/>").unwrap();
        }
        let mut s = Stage::new(gpu, wgpu::TextureFormat::Rgba8UnormSrgb, true);
        s.ui.nav = crate::ui::Nav::Files;
        let mut state = XrState { active: true, ..Default::default() };
        state.head.position = vec3(0.0, 1.6, 0.0);
        state.hands[1].source = HandSource::Controller;
        let mut time = 0.0;
        let mut step = |s: &mut Stage, ed: &mut Editor, at: Vec3, trigger: bool, stick: bool| {
            let t = Transform { position: state.head.position, ..Default::default() }.looking_at(at);
            let h = &mut state.hands[1];
            h.aim = Pose { position: t.position, rotation: t.rotation };
            (h.grip, h.select, h.stick_down) = (h.aim, trigger as u8 as f32, stick);
            // Enough for the aim to settle.
            for _ in 0..3 {
                time += 0.1;
                s.act(ed, &state, 0.1);
                s.interface(ed, &state.head, time);
            }
        };
        (0..3).for_each(|_| step(&mut s, &mut ed, vec3(0.0, 1.5, -1.0), false, false));
        let panel = s.hands.surfaces[PANEL];
        let size = vec2(PIXELS[PANEL].0 as f32, PIXELS[PANEL].1 as f32) / UI_SCALE;
        let row = |y: f32| panel.at.transform_point3(panel.local(vec2(100.0, y) / size));
        let dragged = |s: &Stage| egui::DragAndDrop::payload::<String>(&s.painter.canvas.ctx).map(|p| (*p).clone());

        // Where the files are in the list: tries to drag whatever is there, and lets go in the same place.
        let find = |s: &mut Stage, ed: &mut Editor, step: &mut dyn FnMut(&mut Stage, &mut Editor, Vec3, bool, bool), file: &str| {
            (0..40).map(|i| 60.0 + i as f32 * 12.0).find(|&y| {
                step(s, ed, row(y), false, false);
                step(s, ed, row(y), true, false);
                step(s, ed, panel.at.transform_point3(panel.local(vec2(170.0, y) / size)), true, false);
                let found = dragged(s).as_deref() == Some(file);
                step(s, ed, row(y), true, false);
                step(s, ed, row(y), false, false);
                found
            })
        };
        let b = find(&mut s, &mut ed, &mut step, "b.svg").expect("in the list");
        let a = find(&mut s, &mut ed, &mut step, "pics/a.svg").expect("in the list");
        let open = |s: &Stage| egui::Popup::is_any_open(&s.painter.canvas.ctx);

        // Menu.
        assert!(!open(&s));
        assert!(s.painter.canvas.ctx.options(|o| o.input_options.max_click_duration) == 2.0, "slow clicks are clicks");
        step(&mut s, &mut ed, row(b), false, true);
        step(&mut s, &mut ed, row(b), false, false);
        assert!(open(&s), "the stick opens the menu");
        let beside = panel.at.transform_point3(panel.local(vec2(0.5, 0.9)));
        step(&mut s, &mut ed, beside, true, false);
        step(&mut s, &mut ed, beside, false, false);
        assert!(!open(&s));

        // Out of the panel and into the scene.
        let count = ed.app.world.len();
        let floor = vec3(1.5, 0.0, -1.2);
        step(&mut s, &mut ed, row(b), false, false);
        step(&mut s, &mut ed, row(b), true, false);
        step(&mut s, &mut ed, floor, true, false);
        assert!(s.hands.drop_at.is_some() && ed.app.world.len() == count, "only once it is let go");
        step(&mut s, &mut ed, floor, false, false);
        assert_eq!(ed.app.world.len(), count + 1);
        assert!(ed.app.world.has::<Sprite>(ed.selection[0]) && dragged(&s).is_none() && s.hands.drop_at.is_none());
        assert!(assets.join("b.svg").exists());

        // Onto a folder, which is the row above its only file.
        step(&mut s, &mut ed, row(b), false, false);
        step(&mut s, &mut ed, row(b), true, false);
        step(&mut s, &mut ed, row(a - 24.0), true, false);
        step(&mut s, &mut ed, row(a - 24.0), false, false);
        assert!(!assets.join("b.svg").exists() && assets.join("pics/b.svg").exists());
        let texture = ed.app.world.get::<Sprite>(ed.selection[0]).unwrap().texture;
        assert_eq!(ed.app.world.str(texture.0), "pics/b.svg");
        assert_eq!(ed.app.world.len(), count + 1);
    }

    /// The whole way: a menu on something in the scene, by stick and by a still pinch, and a new name for it.
    #[test]
    fn things_in_the_scene_have_menus() {
        let gpu = match Gpu::headless() {
            Ok(g) => g,
            Err(e) => return eprintln!("skipped: {e}"),
        };
        let (mut ed, _t) = editor("xr-menu", false);
        let mut s = Stage::new(gpu, wgpu::TextureFormat::Rgba8UnormSrgb, true);
        let mut state = XrState { active: true, ..Default::default() };
        // Lights can be pointed at without any meshes, which only drawing the scene would load.
        let e = crate::ui::add_entity(&mut ed, "Point Light", vec3(0.0, 20.0, 0.0));
        let steps = ed.history().0.len();
        ed.selection.clear();
        ed.update(0.0);
        let at: Vec3 = world_affine(&ed.app.world, e).translation.into();
        state.head.position = at + vec3(0.0, 0.3, 3.0);
        let mut time = 0.0;
        let mut step = |s: &mut Stage, ed: &mut Editor, source: HandSource, at: Vec3, select: bool, stick: bool, times: usize| {
            let t = Transform { position: state.head.position, ..Default::default() }.looking_at(at);
            let h = &mut state.hands[1];
            h.aim = Pose { position: t.position, rotation: t.rotation };
            (h.source, h.grip, h.select, h.stick_down) = (source, h.aim, select as u8 as f32, stick);
            for _ in 0..times {
                time += 0.1;
                s.act(ed, &state, 0.1);
                s.interface(ed, &state.head, time);
                ed.update(0.0);
            }
        };
        let (stick, hand) = (HandSource::Controller, HandSource::Hands);
        step(&mut s, &mut ed, stick, at, false, false, 3);
        s.hands.surfaces[PANEL].shown = false;
        step(&mut s, &mut ed, stick, at, false, false, 3);
        assert!(!s.hands.surfaces[MENU].shown);
        step(&mut s, &mut ed, stick, at, false, true, 2);
        step(&mut s, &mut ed, stick, at, false, false, 2);
        assert!(s.hands.surfaces[MENU].shown && ed.selection == [e], "by the stick");
        // Pressing something else closes it.
        step(&mut s, &mut ed, stick, at + Vec3::Y * 50.0, false, false, 3);
        step(&mut s, &mut ed, stick, at + Vec3::Y * 50.0, true, false, 2);
        step(&mut s, &mut ed, stick, at + Vec3::Y * 50.0, false, false, 2);
        assert!(!s.hands.surfaces[MENU].shown && ed.selection.is_empty());

        // A short pinch selects, a long one opens the menu, and neither moves anything.
        step(&mut s, &mut ed, hand, at, false, false, 3);
        step(&mut s, &mut ed, hand, at, true, false, 3);
        step(&mut s, &mut ed, hand, at, false, false, 2);
        assert!(!s.hands.surfaces[MENU].shown && ed.selection == [e]);
        step(&mut s, &mut ed, hand, at, true, false, 14);
        step(&mut s, &mut ed, hand, at, false, false, 2);
        assert!(s.hands.surfaces[MENU].shown && ed.history().0.len() == steps, "by holding still");

        // The first line is for the name, which is typed on the panel.
        let menu = s.hands.surfaces[MENU];
        let line = menu.at.transform_point3(menu.local(vec2(0.3, 0.06)));
        step(&mut s, &mut ed, hand, line, false, false, 3);
        step(&mut s, &mut ed, hand, line, true, false, 2);
        step(&mut s, &mut ed, hand, line, false, false, 6);
        assert!(!s.hands.surfaces[MENU].shown && s.hands.surfaces[PANEL].shown && s.hands.surfaces[KEYS].shown);
        s.panel.typed.push(egui::Event::Text("Key".into()));
        step(&mut s, &mut ed, hand, at + Vec3::Y * 50.0, false, false, 2);
        s.panel.typed.extend(Keyboard::default().press("enter"));
        step(&mut s, &mut ed, hand, at + Vec3::Y * 50.0, false, false, 2);
        assert_eq!(ed.app.world.name(e), "Key");
        assert_eq!(ed.history().0.len(), steps + 1);
    }

    /// On the panel, bare hands hold still for the menu of a file, and short pinches stay clicks.
    #[test]
    fn a_still_pinch_is_a_right_click() {
        let ctx = egui::Context::default();
        comfort(&ctx);
        let p = |down, touch| Some(Pointer { on: PANEL, at: vec2(0.5, 0.5), down, right: false, touch, scroll: Vec2::ZERO });
        let mut time = 0.0;
        // Clicks and right-clicks after holding for so many tenths of a second.
        let mut hold = |touch: bool, tenths: usize| {
            let (mut old, mut out) = (None, (0, 0));
            for i in 0..tenths + 6 {
                let new = p((3..3 + tenths).contains(&i), touch);
                hold_still(&ctx, new);
                time += 0.1;
                let size = egui::vec2(100.0, 100.0);
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), time: Some(time), events: pointer_events(old, new, size), ..Default::default() };
                ctx.run_ui(input, |ui| {
                    let r = ui.interact(ui.max_rect(), egui::Id::unique("x"), egui::Sense::click_and_drag());
                    (out.0, out.1) = (out.0 + r.clicked() as u32, out.1 + r.secondary_clicked() as u32);
                })
                .drop_without_applying_deltas();
                old = new;
            }
            out
        };
        assert_eq!([hold(true, 3), hold(true, 14)], [(1, 0), (0, 1)]);
        assert_eq!([hold(false, 3), hold(false, 14)], [(1, 0), (1, 0)], "controllers have the stick");
    }

    /// The whole way: the search field gets the focus, the keyboard comes, and what is typed ends up there.
    #[test]
    fn keyboard_types_into_the_board() {
        let gpu = match Gpu::headless() {
            Ok(g) => g,
            Err(e) => return eprintln!("skipped: {e}"),
        };
        let (mut ed, _t) = editor("xr-keys", false);
        write_file(&ed.project.root.join("assets/a.circuit"), "dumbcircuit 1\nchip 1 event.start 0,0\n").unwrap();
        let mut s = Stage::new(gpu, wgpu::TextureFormat::Rgba8UnormSrgb, true);
        let head = Pose { position: Vec3::Y * 1.6, ..Default::default() };
        let mut time = 0.0;
        let mut step = |s: &mut Stage, ed: &mut Editor, p: Option<Pointer>| {
            time += 0.1;
            s.hands.pointer = p;
            s.interface(ed, &head, time);
        };
        s.ui.open(&mut ed, "assets/a.circuit");
        step(&mut s, &mut ed, None);
        assert!(s.hands.surfaces[BOARD].shown && !s.hands.surfaces[KEYS].shown);
        s.ui.ask(crate::ui::Ask::AddChip([200.0, 0.0]));
        (0..8).for_each(|_| step(&mut s, &mut ed, None));
        assert!(s.typing == Some(BOARD) && s.hands.surfaces[KEYS].shown);
        for key in ["m", "a", "t", "h", ".", "s", "i", "n", "enter"] {
            let at = Keyboard::find(key).unwrap();
            for down in [false, true, false] {
                step(&mut s, &mut ed, Some(Pointer { on: KEYS, at, down, right: false, touch: false, scroll: Vec2::ZERO }));
            }
        }
        (0..8).for_each(|_| step(&mut s, &mut ed, None));
        assert!(!s.hands.surfaces[KEYS].shown, "gone with the search");
        let crate::ui::Doc::Circuit(d) = &s.ui.docs[1] else { panic!() };
        assert_eq!(d.graph.nodes.values().map(|n| n.chip.as_str()).collect::<Vec<_>>(), ["event.start", "math.sin"]);
        s.ui.circuit_step(false);
        let crate::ui::Doc::Circuit(d) = &s.ui.docs[1] else { panic!() };
        assert_eq!(d.graph.nodes.len(), 1);
    }

    /// A keyboard connected to the headset or computer.
    #[test]
    fn real_keys_reach_the_headset() {
        use winit::keyboard::KeyCode::{self, *};
        let gpu = match Gpu::headless() {
            Ok(g) => g,
            Err(e) => return eprintln!("skipped: {e}"),
        };
        let (mut ed, _t) = editor("xr-real-keys", false);
        let mut s = Stage::new(gpu, wgpu::TextureFormat::Rgba8UnormSrgb, true);
        let head = Pose { position: Vec3::Y * 1.6, ..Default::default() };
        let mut time = 0.0;
        let mut step = |s: &mut Stage, ed: &mut Editor| (0..8).for_each(|_| {
            time += 0.1;
            s.interface(ed, &head, time);
        });
        let key = |s: &mut Stage, ed: &mut Editor, code: KeyCode, text: &str, pressed| s.key(ed, &KeyPress { code: Some(code), text: text.into(), pressed, repeat: false });
        let tap = |s: &mut Stage, ed: &mut Editor, code, text: &str| [true, false].into_iter().for_each(|down| key(s, ed, code, text, down));

        // The search, by typing and by pasting. The keyboard in the air makes room.
        step(&mut s, &mut ed);
        let count = ed.app.world.len();
        s.ui.ask(crate::ui::Ask::AddEntity);
        step(&mut s, &mut ed);
        assert!(s.typing == Some(PANEL) && s.hands.surfaces[KEYS].shown);
        tap(&mut s, &mut ed, KeyC, "C");
        s.clipboard = "aps".into();
        key(&mut s, &mut ed, ControlLeft, "", true);
        tap(&mut s, &mut ed, KeyV, "v");
        key(&mut s, &mut ed, ControlLeft, "", false);
        step(&mut s, &mut ed);
        assert!(s.typing == Some(PANEL) && !s.hands.surfaces[KEYS].shown);
        tap(&mut s, &mut ed, Enter, "");
        step(&mut s, &mut ed);
        assert_eq!(ed.app.world.name(ed.selection[0]), "Capsule");
        assert!(s.typing.is_none() && !s.hardware);

        // Shortcuts, also when the panel is put away.
        s.hands.surfaces[PANEL].shown = false;
        tap(&mut s, &mut ed, Delete, "");
        step(&mut s, &mut ed);
        assert_eq!(ed.app.world.len(), count);
        let ctrl = |s: &mut Stage, ed: &mut Editor, code, text: &str| {
            key(s, ed, ControlLeft, "", true);
            tap(s, ed, code, text);
            key(s, ed, ControlLeft, "", false);
        };
        ctrl(&mut s, &mut ed, KeyZ, "z");
        step(&mut s, &mut ed);
        assert_eq!(ed.app.world.len(), count + 1);

        // The game gets the keys while it runs, and Ctrl+R still ends it.
        ed.play();
        key(&mut s, &mut ed, KeyW, "w", true);
        step(&mut s, &mut ed);
        let down = |ed: &mut Editor| ed.app.world.resource_or_default::<Input>().key(Key::KeyW);
        assert!(down(&mut ed));
        key(&mut s, &mut ed, KeyW, "w", false);
        assert!(!down(&mut ed));
        ctrl(&mut s, &mut ed, KeyR, "r");
        step(&mut s, &mut ed);
        assert!(ed.mode == Mode::Edit);
    }
}
