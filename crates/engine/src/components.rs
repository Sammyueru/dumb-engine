use crate::*;

field_enum! {
    pub enum Projection { Perspective, Orthographic }
}
field_enum! {
    pub enum BodyKind { Dynamic, Static, Kinematic }
}
field_enum! {
    pub enum Shape { Box, Sphere, Capsule, Hull, Mesh }
}
field_enum! {
    pub enum Shape2D { Box, Circle, Capsule }
}
field_enum! {
    pub enum LightKind { Directional, Point }
}
field_enum! {
    pub enum Playback { Loop, Once, PingPong }
}
field_enum! {
    pub enum TextAlign { Left, Center, Right }
}
field_enum! {
    pub enum Hand { Left, Right }
}

component! {
    pub struct Name { pub value: Str = Str::EMPTY }

    /// Makes the transform relative to `entity`.
    pub struct Parent { pub entity: Entity = Entity::NONE }

    /// Position, rotation and scale relative to the parent, or to the world without one.
    pub struct Transform {
        pub position: Vec3 = Vec3::ZERO,
        pub rotation: Quat = Quat::IDENTITY,
        pub scale: Vec3 = Vec3::ONE,
    }

    /// World-space affine transform: three basis columns and a translation. Computed every frame.
    transient pub struct GlobalTransform {
        pub x: Vec3 = Vec3::X,
        pub y: Vec3 = Vec3::Y,
        pub z: Vec3 = Vec3::Z,
        pub t: Vec3 = Vec3::ZERO,
    }

    /// Looks down its local -Z. The camera with the highest priority is the main one.
    pub struct Camera {
        pub projection: Projection = Projection::Perspective,
        /// Vertical field of view in degrees.
        pub fov: f32 = 60.0,
        /// Vertical extent in world units when orthographic.
        pub size: f32 = 10.0,
        pub near: f32 = 0.05,
        pub far: f32 = 1000.0,
        pub background: Color = Color::rgb(0.02, 0.025, 0.035),
        pub priority: i32 = 0,
    }

    /// Draws a mesh: a project `.glb`, or `builtin:` cube, sphere, plane, cylinder or capsule. On an entity with
    /// a model made in code, `mesh` is not used.
    pub struct MeshRenderer {
        pub mesh: Asset = Asset(Str::EMPTY),
        pub texture: Asset = Asset(Str::EMPTY),
        pub color: Color = Color::WHITE,
        pub metallic: f32 = 0.0,
        pub roughness: f32 = 0.6,
        pub emissive: f32 = 0.0,
        pub cast_shadows: bool = true,
        /// A shader circuit (`.shader`) that decides how the surface looks.
        pub shader: Asset = Asset(Str::EMPTY),
    }

    /// Moves a bone of a model made in code. Where this entity is, the bone is.
    pub struct Joint { pub model: Entity = Entity::NONE, pub bone: Str = Str::EMPTY }

    /// A picture on the local XY plane: pixels (`.png`, `.jpg`) or vectors (`.svg`), which are drawn from
    /// their curves and stay sharp at any size. Higher `layer` draws on top.
    pub struct Sprite {
        pub texture: Asset = Asset(Str::EMPTY),
        pub color: Color = Color::WHITE,
        pub size: Vec2 = Vec2::ONE,
        pub uv_min: Vec2 = Vec2::ZERO,
        pub uv_max: Vec2 = Vec2::ONE,
        pub layer: i32 = 0,
    }

    /// Plays the frames of a sprite. They are the cells of a sprite sheet, row by row, or in a vector
    /// image without cells its groups named `frame1`, `frame2` and so on.
    pub struct SpriteAnimation {
        pub columns: i32 = 1,
        pub rows: i32 = 1,
        /// Frames to play; a count of 0 means all from the first on.
        pub first: i32 = 0,
        pub count: i32 = 0,
        pub fps: f32 = 12.0,
        pub mode: Playback = Playback::Loop,
        pub playing: bool = true,
        /// Lets the shapes of a vector image move from frame to frame instead of jumping.
        pub smooth: bool = false,
        /// Seconds since the first frame.
        pub time: f32 = 0.0,
    }

    /// Text on the local XY plane, drawn from the font's outlines. Letters the font does not have come
    /// from the project's other fonts.
    pub struct Text {
        /// Shown in the player's language if there is a translation for it.
        pub value: Str = Str::EMPTY,
        /// A `.ttf` or `.otf` file; empty uses the first one in the project.
        pub font: Asset = Asset(Str::EMPTY),
        /// Height of a line, roughly, in world units.
        pub size: f32 = 0.5,
        pub color: Color = Color::WHITE,
        pub align: TextAlign = TextAlign::Center,
        /// Breaks lines at this width; 0 for never.
        pub width: f32 = 0.0,
        pub layer: i32 = 0,
        pub localized: bool = true,
    }

    /// Directional lights shine along their local -Z.
    pub struct Light {
        pub kind: LightKind = LightKind::Directional,
        pub color: Color = Color::WHITE,
        pub intensity: f32 = 3.0,
        pub range: f32 = 10.0,
        pub shadows: bool = true,
    }

    /// Simulated by Box3D together with the `Collider` on the same entity. A collider without a
    /// body is static.
    pub struct RigidBody {
        pub kind: BodyKind = BodyKind::Dynamic,
        pub gravity_scale: f32 = 1.0,
        pub linear_damping: f32 = 0.0,
        pub angular_damping: f32 = 0.05,
        pub lock_rotation: bool = false,
        /// Continuous collision against other dynamic bodies too.
        pub bullet: bool = false,
    }
    /// Sizes are multiplied by the transform's scale.
    pub struct Collider {
        pub shape: Shape = Shape::Box,
        /// Box: full extents. Sphere: x is the diameter. Capsule: x diameter, y total height.
        pub size: Vec3 = Vec3::ONE,
        pub offset: Vec3 = Vec3::ZERO,
        /// Source for Hull and Mesh; empty uses the MeshRenderer's mesh. Mesh is static only.
        pub mesh: Asset = Asset(Str::EMPTY),
        pub density: f32 = 1000.0,
        pub friction: f32 = 0.6,
        pub restitution: f32 = 0.0,
        /// Reports overlaps without pushing.
        pub sensor: bool = false,
    }
    /// Read after physics; writing it sets the body's velocity.
    pub struct Velocity { pub linear: Vec3 = Vec3::ZERO, pub angular: Vec3 = Vec3::ZERO }

    /// Simulated by Box2D on the XY plane.
    pub struct RigidBody2D {
        pub kind: BodyKind = BodyKind::Dynamic,
        pub gravity_scale: f32 = 1.0,
        pub linear_damping: f32 = 0.0,
        pub angular_damping: f32 = 0.0,
        pub lock_rotation: bool = false,
        pub bullet: bool = false,
    }
    pub struct Collider2D {
        pub shape: Shape2D = Shape2D::Box,
        /// Box: full extents. Circle: x is the diameter. Capsule: x diameter, y total height.
        pub size: Vec2 = Vec2::ONE,
        pub offset: Vec2 = Vec2::ZERO,
        pub density: f32 = 1.0,
        pub friction: f32 = 0.6,
        pub restitution: f32 = 0.0,
        pub sensor: bool = false,
    }
    pub struct Velocity2D { pub linear: Vec2 = Vec2::ZERO, pub angular: f32 = 0.0 }

    /// Runs a visual script (`.circuit`) on this entity.
    pub struct Circuit { pub graph: Asset = Asset(Str::EMPTY), pub enabled: bool = true }

    /// Places another scene here: its entities appear as children of this one, and can be changed here
    /// without changing that scene.
    pub struct SceneInstance { pub scene: Asset = Asset(Str::EMPTY) }

    /// The tracking-space origin: moving this entity moves the player in XR.
    pub struct XrOrigin {
        pub scale: f32 = 1.0,
        /// Shows the player's room instead of the camera's background, if the headset can.
        pub passthrough: bool = false,
    }
    /// Follows a tracked controller or hand.
    pub struct XrHand { pub hand: Hand = Hand::Left }
    /// Can be grabbed in XR by gripping or pinching.
    pub struct Grabbable { pub throw_scale: f32 = 1.0 }

    /// Comes from the scene placed on `instance`, where its id is `source`. Not saved, except for what
    /// differs from that scene.
    transient pub struct Generated { pub source: u32 = 0, pub instance: Entity = Entity::NONE }

    /// The mesh made by the `body` of a behavior on this entity. See [`Models`].
    transient pub struct ModelMesh {
        pub mesh: Asset = Asset(Str::EMPTY),
        /// Which behavior it is.
        pub component: u32 = 0,
    }
}

pub fn register_components(w: &mut World) {
    macro_rules! reg { ($($t:ident)*) => { $(w.register::<$t>();)* } }
    reg!(Name Parent Transform GlobalTransform Camera MeshRenderer Joint Sprite SpriteAnimation Text Light RigidBody Collider Velocity
         RigidBody2D Collider2D Velocity2D Circuit SceneInstance XrOrigin XrHand Grabbable Generated ModelMesh SceneLoaded SceneId Networked NetId Remote
         UiCanvas UiTheme UiBox UiStack UiScroll UiPanel UiButton UiToggle UiSlider UiBar UiInput UiPlace);
}

impl SpriteAnimation {
    /// The frame to show out of `total`, the one after it, and how far it is on the way there.
    pub fn frames(&self, total: i32) -> (u32, u32, f32) {
        let first = self.first.clamp(0, (total - 1).max(0));
        let left = (total - first).max(1);
        let n = if self.count > 0 { self.count.min(left) } else { left };
        let t = (self.time.max(0.0) * self.fps.max(0.0)) as f64;
        let at = |i: i64| -> u32 {
            let n = n as i64;
            let k = match self.mode {
                Playback::Once => i.min(n - 1),
                Playback::PingPong if n > 1 => {
                    let k = i % (2 * n - 2);
                    if k < n { k } else { 2 * n - 2 - k }
                }
                _ => i % n,
            };
            first as u32 + k as u32
        };
        (at(t as i64), at(t as i64 + 1), t.fract() as f32)
    }
    pub fn cells(&self) -> i32 {
        self.columns.max(1).saturating_mul(self.rows.max(1))
    }
    /// The part of a sprite's UV rectangle that the current cell takes.
    pub fn cell(&self, uv_min: Vec2, uv_max: Vec2) -> (Vec2, Vec2) {
        let c = self.columns.max(1) as u32;
        let i = self.frames(self.cells()).0;
        let step = (uv_max - uv_min) / vec2(c as f32, self.rows.max(1) as f32);
        let at = uv_min + step * vec2((i % c) as f32, (i / c) as f32);
        (at, at + step)
    }
}
/// Advances sprite animations.
pub fn animate_sprites(w: &mut World) {
    let dt = w.dt();
    if w.query::<&SpriteAnimation>().iter().any(|a| a.playing) {
        w.query_mut::<&mut SpriteAnimation>().for_each(|a| {
            if a.playing {
                a.time += dt;
            }
        });
    }
}

impl Transform {
    pub fn at(x: f32, y: f32, z: f32) -> Self {
        Transform { position: vec3(x, y, z), ..Default::default() }
    }
    pub fn with_scale(mut self, s: Vec3) -> Self {
        self.scale = s;
        self
    }
    pub fn with_rotation(mut self, r: Quat) -> Self {
        self.rotation = r;
        self
    }
    /// Turns so local -Z points at `target`.
    pub fn looking_at(mut self, target: Vec3) -> Self {
        let f = (target - self.position).normalize_or(Vec3::NEG_Z);
        let up = if f.y.abs() > 0.999 { Vec3::Z } else { Vec3::Y };
        let r = f.cross(up).normalize();
        self.rotation = Quat::from_mat3(&Mat3::from_cols(r, r.cross(f), -f));
        self
    }
    pub fn affine(&self) -> Affine3A {
        Affine3A::from_scale_rotation_translation(self.scale, self.rotation, self.position)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Collision {
    pub a: Entity,
    pub b: Entity,
    /// One side is a sensor.
    pub sensor: bool,
}
/// Contacts that began or ended during this frame, 3D and 2D.
#[derive(Default, Debug)]
pub struct Collisions {
    pub began: Vec<Collision>,
    pub ended: Vec<Collision>,
}

#[derive(Clone, Copy, Debug)]
pub enum Push {
    Force(Vec3),
    Impulse(Vec3),
    Torque(Vec3),
    AngularImpulse(Vec3),
}
/// Forces to apply on the next physics step. 2D bodies use XY, and Z for torque.
#[derive(Default)]
pub struct PhysicsCommands(pub Vec<(Entity, Push)>);

#[derive(Clone, Copy, Debug)]
pub struct RayHit {
    pub entity: Entity,
    pub point: Vec3,
    pub normal: Vec3,
    pub fraction: f32,
}
/// Physics entry points, installed by the runtime. Game libraries do not link the physics engines
/// themselves; a second copy would have its own, empty worlds.
#[derive(Clone, Copy)]
pub struct PhysicsApi {
    pub raycast: fn(&World, Vec3, Vec3) -> Option<RayHit>,
    pub raycast2d: fn(&World, Vec2, Vec2) -> Option<RayHit>,
    pub set_gravity: fn(&mut World, Vec3),
}

pub trait PhysicsExt {
    fn push(&mut self, e: Entity, p: Push);
    /// Closest hit from `origin` along `ray` (whose length is the reach).
    fn raycast(&self, origin: Vec3, ray: Vec3) -> Option<RayHit>;
    fn raycast2d(&self, origin: Vec2, ray: Vec2) -> Option<RayHit>;
    fn set_gravity(&mut self, g: Vec3);
}
impl PhysicsExt for World {
    fn push(&mut self, e: Entity, p: Push) {
        self.resource_or_default::<PhysicsCommands>().0.push((e, p))
    }
    fn raycast(&self, o: Vec3, r: Vec3) -> Option<RayHit> {
        self.resource::<PhysicsApi>().and_then(|a| (a.raycast)(self, o, r))
    }
    fn raycast2d(&self, o: Vec2, r: Vec2) -> Option<RayHit> {
        self.resource::<PhysicsApi>().and_then(|a| (a.raycast2d)(self, o, r))
    }
    fn set_gravity(&mut self, g: Vec3) {
        if let Some(a) = self.resource::<PhysicsApi>().copied() {
            (a.set_gravity)(self, g)
        }
    }
}
