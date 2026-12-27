//! Editing from inside the scene, with controllers, gloves or bare hands.
//!
//! [`Hands`] is the interaction logic. It only sees poses and analog values, which are the same for
//! every kind of device, so it is tested without a headset.

use crate::{
    core::*,
    host::Painter,
    tr::*,
    ui::EditorUi,
    viewport,
    xr_gizmo::{By, Gizmo},
};
use dumb_engine::*;
use dumb_render::*;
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
    Panel(Affine3A),
    /// Pressing something on the panel.
    Click,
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

/// Pointer on the panel, in 0..1 from its top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    pub at: Vec2,
    pub down: bool,
    /// The stick, for scrolling.
    pub scroll: Vec2,
}

/// Size of the panel in metres, at the viewer's own scale.
pub const PANEL: Vec2 = vec2(1.0, 0.64);
/// How far a hand reaches beyond an object's surface to grab it, in metres of real space.
const REACH: f32 = 0.05;

pub struct Hands {
    /// World from tracking space. Its scale is how large the user is.
    pub origin: Affine3A,
    /// World from panel.
    pub panel: Affine3A,
    pub panel_shown: bool,
    pub snap: bool,
    /// The game has the hands; only the panel can be used.
    pub playing: bool,
    pub gizmo: Gizmo,
    pub handle: [Option<usize>; 2],
    doing: [Doing; 2],
    /// Whether the trigger or pinch, and the grip or fist, are closed.
    closed: [[bool; 2]; 2],
    /// Whether it was the grip that started what the hand is doing.
    by_grip: [bool; 2],
    /// Where a hand took hold of something it has not moved yet.
    still: [Option<Affine3A>; 2],
    steady: [Steady; 2],
    /// Whether a fingertip is in front of the panel, and whether it has gone through.
    poke: [Option<bool>; 2],
    /// The gizmo is held by the hand itself rather than its beam.
    by_hand: bool,
    /// The hand whose pointer counts.
    lead: usize,
    buttons: [[bool; 2]; 2],
    /// Aim ray end in world space, for drawing.
    pub beams: [Option<(Vec3, Vec3)>; 2],
    pub hover: [Option<Entity>; 2],
    pub pointer: Option<Pointer>,
    placed: bool,
}

impl Default for Hands {
    fn default() -> Self {
        Hands {
            origin: Affine3A::IDENTITY,
            panel: Affine3A::IDENTITY,
            panel_shown: true,
            snap: false,
            playing: false,
            gizmo: Gizmo::default(),
            handle: [None; 2],
            doing: Default::default(),
            closed: Default::default(),
            by_grip: [false; 2],
            still: [None; 2],
            steady: Default::default(),
            poke: [None; 2],
            by_hand: false,
            lead: 1,
            buttons: Default::default(),
            beams: [None; 2],
            hover: [None; 2],
            pointer: None,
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
    pub fn scale(&self) -> f32 {
        self.origin.to_scale_rotation_translation().0.x
    }

    /// Puts the panel in front of the user at a comfortable height, facing them.
    pub fn summon(&mut self, head: &Pose) {
        let f = head.forward();
        let dir = vec3(f.x, 0.0, f.z).normalize_or(Vec3::NEG_Z);
        let at = head.position + dir * 0.85 - Vec3::Y * 0.12;
        let turn = Quat::from_rotation_y((-dir.x).atan2(-dir.z)) * Quat::from_rotation_x(-0.12);
        self.panel = self.origin * Affine3A::from_rotation_translation(turn, at);
        self.panel_shown = true;
    }

    /// The panel as the renderer wants it: a transformed unit square.
    pub fn panel_quad(&self) -> Affine3A {
        self.panel * Affine3A::from_scale(PANEL.extend(1.0))
    }

    /// One frame of interaction. Returns a haptic pulse for each hand that touched something new.
    pub fn update(&mut self, xr: &XrState, before: &XrState, ed: &mut Editor, pick: Pick, dt: f32) -> [bool; 2] {
        let mut buzz = [false; 2];
        if !self.placed && xr.active {
            self.placed = true;
            self.summon(&xr.head);
        }
        let mut pointers = [None; 2];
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
            let aim = pose(&self.origin, &self.steady[i].follow(&h.aim, h.select, dt));
            let (o, d): (Vec3, Vec3) = (aim.translation.into(), aim.transform_vector3(Vec3::NEG_Z));
            // Two thresholds, so that noise cannot drop things. A trigger is never pulled by accident, but
            // fingers do come close to each other.
            let button = h.source == HandSource::Controller;
            let [was_pinch, was_fist] = self.closed[i];
            let pinch = h.select > if was_pinch { 0.35 } else if button { 0.5 } else { 0.7 };
            let fist = h.grab > if was_fist { 0.35 } else { 0.7 };
            let (pressed, gripped) = (pinch && !was_pinch, fist && !was_fist);
            self.closed[i] = [pinch, fist];

            let mut press = |k: usize, now: bool| now & !std::mem::replace(&mut self.buttons[i][k], now);
            let (primary, secondary) = (press(0, h.primary), press(1, h.secondary));
            if primary && !self.playing {
                ed.end_merge();
                if i == 0 { ed.redo() } else { ed.undo() }
            }
            if secondary {
                if self.panel_shown && i == 0 { self.panel_shown = false } else { self.summon(&xr.head) }
            }

            // Let go. A hand resting on the grip must not keep what the trigger holds, but a pinch may turn
            // into a fist.
            let held = if button { self.closed[i][self.by_grip[i] as usize] } else { pinch || fist };
            if self.doing[i] != Doing::Nothing && !held {
                if std::mem::take(&mut self.doing[i]) == Doing::Handle {
                    self.gizmo.end();
                }
                if !self.doing.iter().any(|d| matches!(d, Doing::Entity(..) | Doing::Handle)) {
                    ed.end_merge();
                }
            }

            // The panel: poked with a finger, or pointed at.
            let free = matches!(self.doing[i], Doing::Nothing | Doing::Click);
            if !free || !self.panel_shown {
                self.poke[i] = None;
            }
            let on_panel = (free && self.panel_shown).then(|| self.touch(i, h, o, d)).flatten();
            if self.doing[i] == Doing::Nothing && (pressed || gripped) {
                self.by_grip[i] = gripped;
            }
            if let Some((uv, t)) = on_panel {
                self.beams[i] = Some((o, o + d * t));
                if self.doing[i] == Doing::Nothing && gripped {
                    self.doing[i] = Doing::Panel(hand.inverse() * self.panel);
                } else {
                    if self.doing[i] == Doing::Nothing && pressed {
                        self.doing[i] = Doing::Click;
                        buzz[i] = true;
                    }
                    let down = self.doing[i] == Doing::Click || self.poke[i] == Some(true);
                    pointers[i] = Some(Pointer { at: uv, down, scroll: h.stick });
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
                if gripped && near.is_none() {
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
                        self.still[i] = Some(hand);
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
        let down = |p: Option<Pointer>| p.is_some_and(|p| p.down);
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
                        Doing::Panel(offset) => self.panel = hand(i) * offset,
                        _ => {}
                    }
                }
            }
        }
        buzz
    }

    /// Changes where the user stands. The panel comes along.
    fn move_user(&mut self, to: Affine3A, from: Affine3A) {
        let s = to.to_scale_rotation_translation().0.x;
        if to.is_finite() && (0.01..=200.0).contains(&s) {
            self.origin = to;
            self.panel = to * from.inverse() * self.panel;
        }
    }

    /// Where a hand is on the panel, and how far away along its beam.
    fn touch(&mut self, i: usize, h: &XrHandState, o: Vec3, d: Vec3) -> Option<(Vec2, f32)> {
        let inv = self.panel.inverse();
        let uv = |p: Vec3| vec2(p.x / PANEL.x + 0.5, 0.5 - p.y / PANEL.y);
        let inside = |u: Vec2| (0.0..=1.0).contains(&u.x) && (0.0..=1.0).contains(&u.y);
        // Fingertip first. It presses by going through the surface from the front, and has to come back a
        // bit further to let go.
        let tip = inv.transform_point3(self.origin.transform_point3(h.poke()));
        let surface = if self.poke[i] == Some(true) { 0.012 } else { 0.004 };
        self.poke[i] = match self.poke[i] {
            _ if !inside(uv(tip)) => None,
            _ if (surface..0.05).contains(&tip.z) => Some(false),
            Some(_) if (-0.1..surface).contains(&tip.z) => Some(true),
            _ => None,
        };
        if self.poke[i].is_some() {
            return Some((uv(tip), 0.0));
        }
        let (lo, ld) = (inv.transform_point3(o), inv.transform_vector3(d));
        let t = -lo.z / ld.z;
        let at = uv(lo + ld * t);
        (t.is_finite() && t > 0.0 && lo.z > 0.0 && (inside(at) || self.doing[i] == Doing::Click)).then_some((at.clamp(Vec2::ZERO, Vec2::ONE), t))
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

const UI_SIZE: (u32, u32) = (1600, 1024);
pub const UI_SCALE: f32 = 1.8;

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

/// A running headset session with its own GPU device.
pub struct Session {
    painter: Painter,
    xr: Xr,
    ui: EditorUi,
    hands: Hands,
    before: XrState,
    panel: wgpu::TextureView,
    pointer: Option<Pointer>,
    last: Instant,
    start: Instant,
    next_ui: Instant,
}

impl Session {
    pub fn start() -> Result<Session, String> {
        let (xr, g) = Xr::start("Dumb Engine")?;
        let gpu = Gpu { instance: g.instance, adapter: g.adapter, device: g.device, queue: g.queue };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XR panel"),
            size: wgpu::Extent3d { width: UI_SIZE.0, height: UI_SIZE.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[format.add_srgb_suffix()],
        });
        let mut painter = Painter::new(gpu, format, Some(xr.format), true);
        // The scene is lit in linear light, so there the panel is read as sRGB.
        let seen = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format.add_srgb_suffix()),
            usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
            ..Default::default()
        });
        painter.renderer.register_panel(1, &seen);
        comfort(&painter.ctx);
        let mut ui = EditorUi::new(true);
        ui.can_passthrough = xr.can_passthrough;
        let now = Instant::now();
        Ok(Session {
            painter,
            ui,
            hands: Hands::default(),
            before: XrState::default(),
            panel: texture.create_view(&Default::default()),
            pointer: None,
            last: now,
            start: now,
            next_ui: now,
            xr,
        })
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
        if self.ui.want_xr.take() == Some(false) {
            self.xr.request_exit();
        }
        ed.poll();
        self.painter.follow_assets(ed);
        let f = self.xr.begin()?;
        let now = Instant::now();
        let dt = (now - std::mem::replace(&mut self.last, now)).as_secs_f32().min(0.1);
        let state = f.state;

        let playing = ed.mode == Mode::Play;
        if playing {
            ed.app.world.resource_or_default::<Input>().xr = state;
            ed.update(dt);
        }
        self.hands.snap = self.ui.viewport.snap;
        self.hands.playing = playing;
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
        let buzz = self.hands.update(&state, &self.before, ed, &pick, dt);
        self.before = state;
        for (i, b) in buzz.into_iter().enumerate() {
            if b {
                self.xr.haptic(i, 0.35, 0.02);
            }
        }

        self.interface(ed, now);
        if ed.mode != Mode::Play {
            ed.update(0.0);
        }
        // A running game decides for itself.
        let passthrough = if ed.mode == Mode::Play { xr_passthrough(&ed.app.world) } else { self.ui.passthrough };
        let passthrough = passthrough && self.xr.can_passthrough;
        if let Some(t) = self.xr.targets(&f) {
            let mut o = self.overlay(ed, &state);
            if self.hands.panel_shown {
                o.panels.push((self.hands.panel_quad(), 1));
            }
            let background = Color([0.02, 0.022, 0.028, if passthrough { 0.0 } else { 1.0 }]);
            let cam = Camera { near: 0.02 * self.hands.scale().min(1.0), background, ..Default::default() };
            let targets = [0, 1].map(|i| Target { view: &t[i], size: self.xr.size, camera: dumb_runtime::eye_camera(&f.eyes[i], self.hands.origin, &cam) });
            self.painter.renderer.render(&mut ed.app.world, &targets, &o);
        }
        self.xr.end(f, passthrough)?;
        Ok(true)
    }

    /// Feeds the panel's pointer to egui and repaints it at half rate, which nobody notices on a panel
    /// but which saves a good part of each frame.
    fn interface(&mut self, ed: &mut Editor, now: Instant) {
        let p = self.hands.pointer;
        let changed_press = p.map(|p| p.down) != self.pointer.map(|p| p.down);
        if !self.hands.panel_shown || now < self.next_ui && !changed_press {
            return;
        }
        self.next_ui = now + std::time::Duration::from_millis(20);
        let size = egui::vec2(UI_SIZE.0 as f32, UI_SIZE.1 as f32) / UI_SCALE;
        let events = pointer_events(self.pointer, p, size);
        self.pointer = p;
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some((now - self.start).as_secs_f64()),
            events,
            focused: true,
            ..Default::default()
        };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(UI_SCALE);
        self.painter.frame(&mut self.ui, ed, input, &self.panel, UI_SIZE);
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
                if let Some((c, s)) = w.get::<MeshRenderer>(e).and_then(|m| self.painter.renderer.mesh_box(m.mesh)) {
                    o.cube(&(world_affine(w, e) * Affine3A::from_scale_rotation_translation(s * 1.02, Quat::IDENTITY, c)), Color::WHITE, true);
                }
            }
            hand_lines(&mut o, &state.hands[i], &self.hands.origin);
        }
        // Where the pointer is on the panel.
        if let Some(p) = self.hands.pointer {
            let at = self.hands.panel * Affine3A::from_translation(vec3((p.at.x - 0.5) * PANEL.x, (0.5 - p.at.y) * PANEL.y, 0.002));
            o.circle(&at, if p.down { 0.005 } else { 0.009 }, Color::WHITE, true);
            let (a, b) = (at.transform_point3(Vec3::ZERO), at.transform_point3(Vec3::Z * 0.001));
            o.bar(a, b, [0.005 * scale; 2], if p.down { Color::WHITE } else { blue }, true);
        }
        o
    }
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
    let button = |p: Pointer, pressed: bool| egui::Event::PointerButton { pos: pos(p), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    let mut v = vec![];
    match (old, new) {
        (_, Some(n)) => {
            v.push(egui::Event::PointerMoved(pos(n)));
            if n.down != old.is_some_and(|o| o.down) {
                v.push(button(n, n.down));
            }
            if n.scroll.length() > 0.2 {
                let delta = egui::vec2(-n.scroll.x, n.scroll.y) * 14.0;
                v.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Default::default() });
            }
        }
        (Some(o), None) => {
            if o.down {
                v.push(button(o, false));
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
            let mut s = Sim { ed, _t, hands: Hands { panel_shown: false, placed: true, ..Default::default() }, now, before: now };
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
        let point = |s: &Sim, uv: Vec2, z: f32| s.hands.panel.transform_point3(vec3((uv.x - 0.5) * PANEL.x, (0.5 - uv.y) * PANEL.y, z));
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
        let p = |down| Some(Pointer { at: vec2(0.5, 0.5), down, scroll: Vec2::ZERO });
        let s = egui::vec2(100.0, 100.0);
        assert_eq!(pointer_events(p(false), p(true), s).len(), 2);
        assert_eq!(pointer_events(p(true), p(true), s).len(), 1);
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
        let point = |s: &Sim, x: f32| s.hands.panel.transform_point3(vec3(x, 0.0, 0.0));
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
        assert!(s.hands.pointer.unwrap().down && s.hands.doing[1] == Doing::Click);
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
    }}
