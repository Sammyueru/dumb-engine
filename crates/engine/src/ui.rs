//! User interfaces: boxes on a canvas. Layout gives each box a [`UiPlace`], from which the renderer draws it and input
//! finds what the pointer is on. `Text` and `Sprite` do the same on a box as elsewhere, but take their place from it.

use crate::*;

field_enum! {
    /// Where a box goes in the one around it, on one axis. `Fill` takes all of the room.
    pub enum UiAlign { Start, Center, End, Fill }
}
field_enum! {
    pub enum UiSpace { Hud, Spatial }
}
field_enum! {
    pub enum UiFlow { Column, Row }
}
field_enum! {
    /// What a surface is for, which decides its color in the theme. `Custom` is not from the theme.
    pub enum UiFill { Surface, Control, Accent, Custom }
}

component! {
    /// Holds a user interface: the boxes below this entity. Needs a `Transform`.
    pub struct UiCanvas {
        /// `Hud` lies over the picture of the game. In a headset it floats in front of the player and follows them.
        /// `Spatial` is a thing in the world, where the entity is, as in XR games and on the screens of machines.
        pub space: UiSpace = UiSpace::Hud,
        /// In units. On a screen all of this is always visible, and there may be more room on one axis. In the world
        /// and in a headset a unit is a millimetre.
        pub size: Vec2 = Vec2::new(1280.0, 720.0),
        /// Higher ones are on top.
        pub layer: i32 = 0,
        /// How far a `Hud` is away in a headset, in metres.
        pub distance: f32 = 1.5,
    }

    /// The look of everything on this entity and below it. Without one it is that of the editor.
    pub struct UiTheme {
        pub surface: Color = Color::hex(0x191A1F),
        pub control: Color = Color::hex(0x2A2C34),
        pub accent: Color = Color::hex(0x3D9BFF),
        pub text: Color = Color::hex(0xE6E7EB),
        /// On the accent color. Also of knobs.
        pub accent_text: Color = Color::WHITE,
        /// Of the lines around surfaces.
        pub line: Color = Color::hex(0x2B2D35),
        /// Width of these lines.
        pub border: f32 = 1.5,
        /// How round the corners of surfaces and of everything else are.
        pub radius: f32 = 22.0,
        pub control_radius: f32 = 13.0,
        /// How much of the text's color is mixed in under the pointer, and while pressed.
        pub hover: f32 = 0.05,
        pub press: f32 = 0.11,
        /// For texts that do not name one. Empty is the first one in the project.
        pub font: Asset = Asset(Str::EMPTY),
    }

    /// A rectangle in a canvas or in another box. Its `Transform`, if it has one, is not used.
    pub struct UiBox {
        pub x: UiAlign = UiAlign::Center,
        pub y: UiAlign = UiAlign::Center,
        /// Away from the side that it is aligned to. Right and down from the center. With `Fill`, the margin.
        pub offset: Vec2 = Vec2::ZERO,
        pub size: Vec2 = Vec2::new(200.0, 50.0),
        /// In a stack: the share of the room that is left over.
        pub grow: f32 = 0.0,
        /// Among the boxes with the same parent. Higher ones come later, and are on top.
        pub order: i32 = 0,
        pub visible: bool = true,
    }

    /// Places the boxes inside of this one in a row or a column.
    pub struct UiStack {
        pub flow: UiFlow = UiFlow::Column,
        pub gap: f32 = 8.0,
        pub padding: f32 = 0.0,
        /// Where they go if there is room left. `Fill` spreads them out.
        pub align: UiAlign = UiAlign::Start,
    }

    /// Lets a `UiStack` be longer than its box: it can be scrolled, and what is outside is cut off.
    pub struct UiScroll { pub position: f32 = 0.0 }

    /// A filled rectangle with round corners. Clicks do not go through it.
    pub struct UiPanel {
        pub fill: UiFill = UiFill::Surface,
        /// Multiplied with that of the theme. With `Custom` it is used as it is.
        pub color: Color = Color::WHITE,
        /// Below 0, these two are from the theme.
        pub radius: f32 = -1.0,
        pub border: f32 = -1.0,
        /// As `color`.
        pub border_color: Color = Color::WHITE,
    }

    /// Can be clicked. The panel on the same entity shows it.
    pub struct UiButton { pub enabled: bool = true }

    /// A switch.
    pub struct UiToggle { pub on: bool = false, pub enabled: bool = true }

    /// A knob to drag, for a number.
    pub struct UiSlider {
        pub value: f32 = 0.5,
        pub min: f32 = 0.0,
        pub max: f32 = 1.0,
        /// Distance between the values it can have; 0 for any.
        pub step: f32 = 0.0,
        pub enabled: bool = true,
    }

    /// Shows a number from 0 to 1, such as progress or health.
    pub struct UiBar {
        pub value: f32 = 1.0,
        pub fill: UiFill = UiFill::Accent,
        /// As that of `UiPanel`.
        pub color: Color = Color::WHITE,
    }

    /// Lets the player change the `Text` on the same entity.
    pub struct UiInput {
        /// Shown while there is no text.
        pub placeholder: Str = Str::EMPTY,
        /// Most letters.
        pub limit: i32 = 64,
        pub enabled: bool = true,
    }

    /// Where a box or canvas is, in units from the top left of the canvas. Computed every frame. Boxes that are not
    /// visible have none.
    transient pub struct UiPlace {
        pub canvas: Entity = Entity::NONE,
        pub min: Vec2 = Vec2::ZERO,
        pub size: Vec2 = Vec2::ZERO,
        /// What is outside of this is not drawn.
        pub clip_min: Vec2 = Vec2::splat(-1e9),
        pub clip_max: Vec2 = Vec2::splat(1e9),
        /// In its canvas. Higher ones are on top.
        pub order: u32 = 0,
        /// The entity that has its theme.
        pub theme: Entity = Entity::NONE,
        /// What the closest panel behind it is filled with.
        pub on: UiFill = UiFill::Surface,
    }
}

impl UiTheme {
    /// The editor's light look.
    pub fn light() -> Self {
        UiTheme {
            surface: Color::hex(0xF6F6F9),
            control: Color::hex(0xE9EAEF),
            accent: Color::hex(0x0A6FE8),
            text: Color::hex(0x1D1E22),
            line: Color::hex(0xDCDEE5),
            ..Default::default()
        }
    }
    /// The theme for a box: that of the closest entity which has one, else the resource `UiTheme`, else the default.
    pub fn of(w: &World, p: &UiPlace) -> UiTheme {
        w.get::<UiTheme>(p.theme).or_else(|| w.resource::<UiTheme>()).copied().unwrap_or_default()
    }
    pub fn fill(&self, f: UiFill) -> Color {
        match f {
            UiFill::Surface => self.surface,
            UiFill::Control => self.control,
            UiFill::Accent => self.accent,
            _ => Color::WHITE,
        }
    }
    /// What the color of a text is multiplied with.
    pub fn text_on(&self, f: UiFill) -> Color {
        match f {
            UiFill::Accent => self.accent_text,
            UiFill::Custom => Color::WHITE,
            _ => self.text,
        }
    }
}

/// Units to metres, for canvases in the world.
const UNIT: f32 = 0.001;
/// How far the text of a `UiInput` stays away from its sides.
pub const UI_INPUT_PADDING: f32 = 12.0;
/// How far a pointer has to move until it scrolls instead of clicking.
const DRAG: f32 = 10.0;
/// Boxes in boxes. Guards the stack.
const MAX_DEPTH: usize = 64;

impl UiPlace {
    pub fn max(&self) -> Vec2 {
        self.min + self.size
    }
    /// Whether this shows the point, which is in units of the canvas.
    pub fn contains(&self, p: Vec2) -> bool {
        p.cmpge(self.min.max(self.clip_min)).all() && p.cmplt(self.max().min(self.clip_max)).all()
    }
    /// Its middle seen from the middle of the canvas, y up.
    fn center(&self, w: &World) -> Vec3 {
        let canvas = w.get::<UiPlace>(self.canvas).map_or(self.size, |c| c.size);
        ((self.min + self.size * 0.5 - canvas * 0.5) * vec2(1.0, -1.0)).extend(0.0)
    }
    /// From units around its middle, y up, to metres in the space of the canvas.
    pub(crate) fn local(&self, w: &World) -> Affine3A {
        Affine3A::from_scale(Vec3::splat(UNIT)) * Affine3A::from_translation(self.center(w))
    }
    /// From units around its middle, y up, to the world.
    pub fn affine(&self, w: &World) -> Affine3A {
        world_affine(w, self.canvas) * self.local(w)
    }
}

/// Moves a box in its parent, for [`set_world_affine`]. In a stack it stays where it is.
pub(crate) fn move_box(w: &mut World, e: Entity, p: &UiPlace, to: Vec3) {
    let in_stack = w.get::<Parent>(e).is_some_and(|p| w.has::<UiStack>(p.entity));
    let canvas = world_affine(w, p.canvas) * Affine3A::from_scale(Vec3::splat(UNIT));
    let by = ((canvas.inverse().transform_point3(to) - p.center(w)).truncate() * vec2(1.0, -1.0)).round();
    if let Some(b) = w.get_mut::<UiBox>(e).filter(|_| !in_stack && by.is_finite()) {
        for (i, align) in [b.x, b.y].into_iter().enumerate() {
            b.offset[i] += match align {
                UiAlign::Fill => 0.0,
                UiAlign::End => -by[i],
                _ => by[i],
            };
        }
    }
}

// ---- layout ------------------------------------------------------------------------------------

/// Whether a canvas lies over the picture now, instead of in the world.
fn on_screen(w: &World, c: &UiCanvas) -> bool {
    c.space == UiSpace::Hud && !w.input().xr.active
}

/// The size of a canvas in units, with the room that the shape of the window adds.
fn canvas_size(w: &World, c: &UiCanvas) -> Vec2 {
    let (size, view) = (c.size.max(Vec2::ONE), w.input().viewport);
    if on_screen(w, c) && view.min_element() >= 1.0 { view / (view / size).min_element() } else { size }
}

type Children = Vec<(Entity, i32, Entity, UiBox)>;

/// Start and length of a box on one axis.
fn along(align: UiAlign, offset: f32, size: f32, start: f32, room: f32) -> (f32, f32) {
    let size = size.max(0.0);
    match align {
        UiAlign::Start => (start + offset, size),
        UiAlign::End => (start + room - size - offset, size),
        UiAlign::Fill => (start + offset, (room - offset * 2.0).max(0.0)),
        _ => (start + (room - size) * 0.5 + offset, size),
    }
}

/// Adds `e` and what is in it to `out`.
fn place(w: &World, all: &Children, e: Entity, p: UiPlace, depth: usize, out: &mut Vec<(Entity, UiPlace)>) {
    let mut p = UiPlace { order: out.len() as u32, ..p };
    if w.has::<UiTheme>(e) {
        p.theme = e;
    }
    if let Some(panel) = w.get::<UiPanel>(e) {
        p.on = panel.fill;
    }
    out.push((e, p));
    if depth == MAX_DEPTH {
        return;
    }
    let first = all.partition_point(|c| c.0 < e);
    let boxes = all[first..].iter().take_while(|c| c.0 == e);
    let stack = w.get::<UiStack>(e);
    let pad = stack.map_or(0.0, |s| s.padding);
    let (start, room) = (p.min + pad, (p.size - pad * 2.0).max(Vec2::ZERO));
    // Along the stack.
    let k = stack.is_some_and(|s| s.flow == UiFlow::Column) as usize;
    let (mut at, mut gap, mut left, mut shares) = (start[k], 0.0, 0.0, 0.0);
    if let Some(s) = stack {
        let (mut n, mut used) = (0, 0.0);
        for (.., b) in boxes.clone() {
            (n, used, shares) = (n + 1, used + b.size[k].max(0.0), shares + b.grow.max(0.0));
        }
        gap = s.gap;
        used += gap * (n - 1).max(0) as f32;
        left = (room[k] - used).max(0.0);
        if shares == 0.0 {
            match s.align {
                UiAlign::Center => at += left * 0.5,
                UiAlign::End => at += left,
                UiAlign::Fill if n > 1 => gap += left / (n - 1) as f32,
                _ => {}
            }
        }
        if let Some(scroll) = w.get::<UiScroll>(e) {
            at -= scroll.position.min(used - room[k]).max(0.0);
            (p.clip_min, p.clip_max) = (p.clip_min.max(p.min), p.clip_max.min(p.max()));
        }
    }
    for (.., child, b) in boxes {
        let mut q = p;
        for (i, align) in [b.x, b.y].into_iter().enumerate() {
            (q.min[i], q.size[i]) = if stack.is_some() && i == k {
                let size = b.size[i].max(0.0) + if shares > 0.0 { left * b.grow.max(0.0) / shares } else { 0.0 };
                {
                    let from = at;
                    at += size + gap;
                    (from, size)
                }
            } else {
                along(align, b.offset[i], b.size[i], start[i], room[i])
            };
        }
        place(w, all, *child, q, depth + 1, out);
    }
}

/// Finds out where all boxes are.
pub fn layout_ui(w: &mut World) {
    let canvases: Vec<(Entity, UiCanvas)> = w.query::<(Entity, &UiCanvas)>().iter().map(|(e, c)| (e, *c)).collect();
    let mut old: Vec<Entity> = w.query::<Entity>().with::<UiPlace>().iter().collect();
    if canvases.is_empty() && old.is_empty() {
        return;
    }
    let boxes = w.query::<(Entity, &Parent, &UiBox)>().without::<UiCanvas>();
    let mut all: Children = boxes.iter().filter(|(.., b)| b.visible).map(|(e, p, b)| (p.entity, b.order, e, *b)).collect();
    all.sort_unstable_by_key(|c| (c.0, c.1, c.2.index));
    let mut new = vec![];
    for (e, c) in canvases {
        let mut out = vec![];
        place(w, &all, e, UiPlace { canvas: e, size: canvas_size(w, &c), ..Default::default() }, 0, &mut out);
        new.extend(out);
    }
    for (e, p) in &new {
        if w.get::<UiPlace>(*e) != Some(p) {
            w.insert(*e, *p);
        }
    }
    new.sort_unstable_by_key(|n| n.0);
    old.retain(|e| new.binary_search_by_key(e, |n| n.0).is_err());
    old.into_iter().for_each(|e| _ = w.remove::<UiPlace>(e));
}

// ---- input -------------------------------------------------------------------------------------

/// What the player does with the user interface. Read it with `w.ui()`.
#[derive(Clone, Debug, Default)]
pub struct Ui {
    /// The button, toggle, slider or text field under the pointer, or `Entity::NONE`.
    pub hovered: Entity,
    /// The one that is held down.
    pub pressed: Entity,
    /// The text field that the player types into. Meanwhile keys do not reach the game.
    pub focused: Entity,
    /// Whether the pointer is on anything, so that a click is not meant for the game.
    pub over: bool,
    /// Buttons and toggles that were clicked in this frame, and text fields that were confirmed with Enter.
    pub clicked: Vec<Entity>,
    /// Toggles, sliders and text fields that the player changed in this frame.
    pub changed: Vec<Entity>,
    /// Where the pointer is: a canvas and a point on it.
    pub pointer: Option<(Entity, Vec2)>,
    /// What scrolls when the pointer moves, where it was, and whether it moved far enough.
    scroll: (Entity, Vec2, bool),
    touch: Option<(u64, Vec2)>,
    /// The hand that points, which ones press, and whose fingers are in front of a canvas.
    hand: usize,
    pressing: [bool; 2],
    near: [bool; 2],
    /// Which way a `Hud` is from the player's head, in tracking space.
    hud: Option<Quat>,
}
impl Ui {
    pub fn clicked(&self, e: Entity) -> bool {
        self.clicked.contains(&e)
    }
    pub fn changed(&self, e: Entity) -> bool {
        self.changed.contains(&e)
    }
}

/// The ray through a point of the screen, in pixels from the top left: origin and direction, as the main camera sees it.
pub fn camera_ray(w: &World, at: Vec2) -> Option<(Vec3, Vec3)> {
    let (c, g) = w.query::<(&Camera, &GlobalTransform)>().iter().max_by_key(|(c, _)| c.priority)?;
    let view = w.input().viewport.max(Vec2::ONE);
    let (_, turn, eye) = g.affine().to_scale_rotation_translation();
    let p = (at / view * 2.0 - 1.0) * vec2(view.x / view.y, -1.0);
    Some(if c.projection == Projection::Orthographic {
        (eye + turn * (p * c.size * 0.5).extend(0.0), turn * Vec3::NEG_Z)
    } else {
        (eye, (turn * (p * (c.fov.clamp(1.0, 179.0).to_radians() * 0.5).tan()).extend(-1.0)).normalize())
    })
}

#[derive(Clone, Copy)]
enum Pointer {
    Pixel(Vec2),
    Ray(Vec3, Vec3),
}

/// The point of a canvas that is pointed at, and how far away it is. Those on the screen are in front of everything.
fn point_on(w: &World, canvas: Entity, p: Pointer) -> Option<(Vec2, f32)> {
    let (c, place) = (w.get::<UiCanvas>(canvas)?, w.get::<UiPlace>(canvas)?);
    let ray = match p {
        Pointer::Pixel(at) if on_screen(w, c) => return Some((at / w.input().viewport.max(Vec2::ONE) * place.size, -1.0)),
        Pointer::Pixel(at) => camera_ray(w, at)?,
        Pointer::Ray(o, d) => (o, d),
    };
    let inverse = place.affine(w).inverse();
    let (o, d) = (inverse.transform_point3(ray.0), inverse.transform_vector3(ray.1));
    let t = -o.z / d.z;
    let at = (o + d * t).truncate() * vec2(1.0, -1.0) + place.size * 0.5;
    // Only from the front.
    (d.z < 0.0 && t > 0.0 && at.is_finite()).then_some((at, t))
}

/// The canvas that a fingertip is close to, as a ray straight at it, and how far in front of it the finger is.
fn poke(w: &World, tip: Vec3) -> Option<(Pointer, f32)> {
    let near = w.query::<(&UiCanvas, &UiPlace)>().iter().filter_map(|(_, p)| {
        let a = p.affine(w);
        let at = a.inverse().transform_point3(tip);
        let normal = a.transform_vector3(Vec3::Z);
        let depth = at.z * normal.length();
        let normal = normal.normalize_or_zero();
        let inside = at.truncate().abs().cmplt(p.size * 0.5).all();
        (inside && (-0.05..0.05).contains(&depth)).then(|| (Pointer::Ray(tip + normal * 0.1, -normal), depth))
    });
    near.min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
}

/// In a headset, keeps every `Hud` in front of the player. It follows the head a little later, which is easier on the
/// eyes than one that is fixed to it.
fn follow_head(w: &mut World, ui: &mut Ui) {
    let xr = w.input().xr;
    if !xr.active {
        ui.hud = None;
        return;
    }
    let to = Transform::default().looking_at(xr.head.forward()).rotation;
    let turn = ui.hud.map_or(to, |from| from.slerp(to, 1.0 - (-6.0 * w.dt()).exp()));
    ui.hud = Some(turn);
    let origin = xr_origin(w);
    let huds: Vec<(Entity, f32)> = w.query::<(Entity, &UiCanvas)>().iter().filter(|(_, c)| c.space == UiSpace::Hud).map(|(e, c)| (e, c.distance)).collect();
    for (e, distance) in huds {
        if !w.has::<Transform>(e) {
            w.insert(e, Transform::default());
        }
        set_world_affine(w, e, origin * Affine3A::from_rotation_translation(turn, xr.head.position + turn * Vec3::NEG_Z * distance.max(0.1)));
    }
}

/// Whether something can be used, or `None` if it is nothing to use.
fn usable(w: &World, e: Entity) -> Option<bool> {
    let widget = w.get::<UiButton>(e).map(|b| b.enabled).or_else(|| w.get::<UiToggle>(e).map(|t| t.enabled));
    widget.or_else(|| w.get::<UiSlider>(e).map(|s| s.enabled)).or_else(|| w.get::<UiInput>(e).map(|i| i.enabled))
}
/// Whether something is on a widget that is turned off, and should look like it.
pub fn ui_disabled(w: &World, e: Entity) -> bool {
    usable(w, e) == Some(false)
}

/// The closest of `e` and the boxes around it for which `f` is true.
fn around(w: &World, e: Entity, f: impl Fn(Entity) -> bool) -> Entity {
    let mut e = Some(e);
    for _ in 0..=MAX_DEPTH {
        match e {
            Some(x) if f(x) => return x,
            Some(x) => e = w.get::<Parent>(x).map(|p| p.entity),
            None => break,
        }
    }
    Entity::NONE
}

/// What is under the pointer: the canvas, the point on it, and the box.
fn find(w: &World, p: Pointer) -> Option<(Entity, Vec2, Entity)> {
    let mut best: Option<((bool, i32, f32, u32), _)> = None;
    let canvases: Vec<(Entity, i32, Vec2, f32)> =
        w.query::<(Entity, &UiCanvas)>().iter().filter_map(|(e, c)| point_on(w, e, p).map(|(at, far)| (e, c.layer, at, far))).collect();
    for (e, place) in w.query::<(Entity, &UiPlace)>() {
        let Some(&(canvas, layer, at, far)) = canvases.iter().find(|c| c.0 == place.canvas) else { continue };
        if !place.contains(at) || usable(w, e).is_none() && !w.has::<UiPanel>(e) && !w.has::<UiScroll>(e) {
            continue;
        }
        let key = (far < 0.0, layer, -far, place.order);
        if best.is_none_or(|b| key.partial_cmp(&b.0) == Some(std::cmp::Ordering::Greater)) {
            best = Some((key, (canvas, at, e)));
        }
    }
    best.map(|b| b.1)
}

/// The pointer now, and whether it is held, or was pressed or let go in this frame.
fn pointer(w: &World, ui: &mut Ui) -> (Option<Pointer>, [bool; 3]) {
    let i = w.input();
    if i.xr.active {
        let origin = xr_origin(w);
        let (was, near) = (ui.pressing, ui.near);
        let hands = [0, 1].map(|n| {
            let h = &i.xr.hands[n];
            if !h.active() {
                return (None, false, false);
            }
            // Both let go later than they press, so that nothing flickers.
            if let Some((ray, depth)) = poke(w, origin.transform_point3(h.poke())) {
                return (Some(ray), (near[n] || was[n]) && depth < if was[n] { 0.01 } else { 0.0 }, depth > 0.0);
            }
            let a = origin * h.aim.affine();
            (Some(Pointer::Ray(a.translation.into(), a.transform_vector3(Vec3::NEG_Z))), h.select > if was[n] { 0.4 } else { 0.7 }, false)
        });
        (ui.pressing, ui.near) = (hands.map(|h| h.1), hands.map(|h| h.2));
        let (hand, other) = (ui.hand, 1 - ui.hand);
        let hits = |h: usize| hands[h].0.is_some_and(|r| find(w, r).is_some());
        if !was[hand] && !ui.pressing[hand] && hits(other) && (ui.pressing[other] || !hits(hand)) {
            ui.hand = other;
        }
        let (now, before) = (ui.pressing[ui.hand], was[ui.hand]);
        return (hands[ui.hand].0, [now, now && !before, before && !now]);
    }
    if let Some((id, last)) = ui.touch {
        let now = i.touches.iter().find(|t| t.id == id).map(|t| t.position);
        ui.touch = now.map(|p| (id, p));
        return (Some(Pointer::Pixel(now.unwrap_or(last))), [now.is_some(), false, now.is_none()]);
    }
    if let Some(t) = i.touches.iter().find(|t| t.began) {
        ui.touch = Some((t.id, t.position));
        return (Some(Pointer::Pixel(t.position)), [true, true, false]);
    }
    // Phones have no cursor, which leaves it in the corner.
    ((i.cursor != Vec2::ZERO).then_some(Pointer::Pixel(i.cursor)), [i.mouse.down(0), i.mouse.pressed(0), i.mouse.released(0)])
}

/// Finds out what the player does with the user interface, and moves toggles, sliders and texts.
pub fn ui_input(w: &mut World) {
    let mut ui = std::mem::take(w.resource_or_default::<Ui>());
    ui.clicked.clear();
    ui.changed.clear();
    if w.query::<&UiCanvas>().iter().next().is_none() {
        *w.resource_or_default::<Ui>() = Ui::default();
        return;
    }
    follow_head(w, &mut ui);
    let (p, [down, began, ended]) = pointer(w, &mut ui);
    let hit = p.and_then(|p| find(w, p));
    let under = hit.map_or(Entity::NONE, |h| h.2);
    ui.over = hit.is_some();
    ui.pointer = hit.map(|h| (h.0, h.1));
    ui.hovered = around(w, under, |e| usable(w, e).is_some());
    if usable(w, ui.hovered) != Some(true) {
        ui.hovered = Entity::NONE;
    }
    if began {
        ui.pressed = ui.hovered;
        ui.focused = if w.has::<UiInput>(ui.hovered) { ui.hovered } else { Entity::NONE };
        ui.scroll = (around(w, under, |e| w.has::<UiScroll>(e)), hit.map_or(Vec2::ZERO, |h| h.1), false);
    }

    // Where the pointer is on the canvas on which it was pressed, even if it left it since.
    let on = |w: &World, e: Entity| point_on(w, w.get::<UiPlace>(e)?.canvas, p?).map(|x| x.0);
    if (down || ended) && let (Some(at), Some(place), Some(s)) = (on(w, ui.pressed), w.get::<UiPlace>(ui.pressed).copied(), w.get_mut::<UiSlider>(ui.pressed)) {
        let knob = place.size.min_element();
        let t = ((at.x - place.min.x - knob * 0.5) / (place.size.x - knob).max(1.0)).clamp(0.0, 1.0);
        let range = (s.max - s.min).max(0.0);
        let by = if s.step > 0.0 { (range * t / s.step).round() * s.step } else { range * t };
        let value = s.min + by.min(range);
        if value != s.value {
            s.value = value;
            ui.changed.push(ui.pressed);
        }
    } else if down && let Some(at) = on(w, ui.scroll.0) {
        let (e, last, moving) = ui.scroll;
        let by = last - at;
        let k = w.get::<UiStack>(e).is_some_and(|s| s.flow == UiFlow::Column) as usize;
        if moving || by[k].abs() > DRAG {
            scroll(w, e, by[k]);
            // This is no click any more.
            (ui.pressed, ui.scroll) = (Entity::NONE, (e, at, true));
        }
    }
    let wheel = w.input().scroll;
    if wheel != Vec2::ZERO {
        scroll(w, around(w, under, |e| w.has::<UiScroll>(e)), -(wheel.x + wheel.y) * 40.0);
    }

    if ended || !down {
        let e = std::mem::take(&mut ui.pressed);
        if ended && e != Entity::NONE && e == ui.hovered {
            if let Some(t) = w.get_mut::<UiToggle>(e) {
                t.on = !t.on;
                ui.changed.push(e);
                ui.clicked.push(e);
            } else if w.has::<UiButton>(e) {
                ui.clicked.push(e);
            }
        }
        ui.scroll.0 = Entity::NONE;
    }
    if !w.has::<UiPlace>(ui.focused) || usable(w, ui.focused) != Some(true) {
        ui.focused = Entity::NONE;
    }
    if ui.focused != Entity::NONE {
        type_text(w, &mut ui);
    }
    *w.resource_or_default::<Ui>() = ui;
}

fn scroll(w: &mut World, e: Entity, by: f32) {
    let Some((place, stack)) = w.get::<UiPlace>(e).copied().zip(w.get::<UiStack>(e).copied()) else { return };
    let k = (stack.flow == UiFlow::Column) as usize;
    let boxes = w.query::<(&Parent, &UiBox)>();
    let (n, used) = boxes.iter().filter(|(p, b)| p.entity == e && b.visible).fold((0, 0.0), |(n, s), (_, b)| (n + 1, s + b.size[k].max(0.0)));
    let end = (used + stack.gap * (n - 1).max(0) as f32 + stack.padding * 2.0 - place.size[k]).max(0.0);
    if let Some(s) = w.get_mut::<UiScroll>(e) {
        s.position = (s.position.min(end) + by).min(end).max(0.0);
    }
}

fn type_text(w: &mut World, ui: &mut Ui) {
    let e = ui.focused;
    let (typed, stop) = (w.input().text.clone(), w.input().key_pressed(Key::Escape));
    if let Some(i) = w.resource_mut::<Input>() {
        i.keys = Buttons::default();
    }
    let (Some(input), Some(text)) = (w.get::<UiInput>(e).copied(), w.get::<Text>(e).copied()) else { return };
    let old = w.str(text.value);
    let mut new = old.to_string();
    for c in typed.chars() {
        match c {
            '\u{8}' => _ = new.pop(),
            '\n' | '\r' => {
                ui.clicked.push(e);
                ui.focused = Entity::NONE;
                break;
            }
            c if !c.is_control() && new.chars().count() < input.limit.max(0) as usize => new.push(c),
            _ => {}
        }
    }
    if new != old {
        let value = w.intern(&new);
        w.insert(e, Text { value, ..text });
        ui.changed.push(e);
    }
    if stop {
        ui.focused = Entity::NONE;
    }
}
