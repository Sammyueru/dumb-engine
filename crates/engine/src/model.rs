//! Models made in code. The `body` of a behavior describes one with parts and modifiers, like a view in SwiftUI.
//!
//! What it returns is only a description, a [`Solid`]. The renderer turns it into triangles, so games do not
//! link that code. Exports do so in advance for the models in scenes.

use crate::*;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

/// A shape, or several with modifiers around them.
#[derive(Clone, Debug, PartialEq)]
pub enum Solid {
    Group(Vec<Solid>),
    /// Next to each other along an axis, in this direction.
    Stack { direction: Vec3, spacing: f32, parts: Vec<Solid> },
    Cuboid { size: Vec3, radius: f32 },
    /// Points of (radius, height), turned around Y.
    Lathe(Vec<Vec2>),
    Sphere(f32),
    /// Radius and total height.
    Capsule(f32, f32),
    /// Radius of the ring, and of the tube.
    Torus(f32, f32),
    Plane(Vec2),
    Extrude { outline: Vec<Vec2>, depth: f32 },
    /// Radius at the start and at the end.
    Tube { path: Vec<Vec3>, radius: [f32; 2] },
    /// Rows of points.
    Surface { columns: u32, points: Vec<Vec3> },
    Triangles { points: Vec<Vec3>, indices: Vec<u32> },
    Transform(Affine3A, Box<Solid>),
    /// Moves this point of the bounding box, from -1 to 1 on each axis, to the origin.
    Anchor(Vec3, Box<Solid>),
    Color(Color, Box<Solid>),
    Segments(u32, Box<Solid>),
    Flat(Box<Solid>),
    /// A picture for parts that have none of their own.
    Texture(String, Box<Solid>),
    /// Lays pictures onto all sides, repeated after this many metres.
    Tile(f32, Box<Solid>),
    /// Puts the picture coordinates into a rectangle: left, top, width and height.
    Uv([f32; 4], Box<Solid>),
    /// Moves with a joint of this name. Its origin is where it turns.
    Bone(String, Box<Solid>),
    /// Bends softly at joints, within this distance.
    Skin(f32, Box<Solid>),
    /// What is in the first, and also in the second (if true) or not (if false).
    Cut(Box<[Solid; 2]>, bool),
}

/// Whatever can be a part of a model: a [`Solid`], or a behavior that has a `body`.
#[diagnostic::on_unimplemented(message = "`{Self}` cannot be a part of a model", note = "parts are shapes such as `Cuboid(1.0, 1.0, 1.0)`, and behaviors with a `body`")]
pub trait Part: Sized {
    fn solid(self) -> Solid;

    fn transform(self, a: Affine3A) -> Solid {
        Solid::Transform(a, self.solid().into())
    }
    fn offset(self, x: f32, y: f32, z: f32) -> Solid {
        self.transform(Affine3A::from_translation(vec3(x, y, z)))
    }
    /// Turns around the origin, as all rotations here do.
    fn rotate(self, r: Quat) -> Solid {
        self.transform(Affine3A::from_quat(r))
    }
    /// In radians.
    fn rotate_x(self, angle: f32) -> Solid {
        self.rotate(Quat::from_rotation_x(angle))
    }
    fn rotate_y(self, angle: f32) -> Solid {
        self.rotate(Quat::from_rotation_y(angle))
    }
    fn rotate_z(self, angle: f32) -> Solid {
        self.rotate(Quat::from_rotation_z(angle))
    }
    fn scale(self, by: f32) -> Solid {
        self.stretch(by, by, by)
    }
    /// Scales each axis by itself. Negative numbers mirror.
    fn stretch(self, x: f32, y: f32, z: f32) -> Solid {
        self.transform(Affine3A::from_scale(vec3(x, y, z)))
    }
    /// Moves it so that this point of its bounding box is at the origin. -1 is left, bottom or back, 0 the middle
    /// and 1 right, top or front. `anchor(0.0, -1.0, 0.0)` puts it on the ground.
    fn anchor(self, x: f32, y: f32, z: f32) -> Solid {
        Solid::Anchor(vec3(x, y, z), self.solid().into())
    }
    /// For parts that have no colour of their own.
    fn color(self, c: Color) -> Solid {
        Solid::Color(c, self.solid().into())
    }
    /// How many sides round things get, if they do not have a number of their own. 32 if nothing says otherwise.
    fn segments(self, n: u32) -> Solid {
        Solid::Segments(n, self.solid().into())
    }
    /// Shows the triangles instead of smoothing them.
    fn flat(self) -> Solid {
        Solid::Flat(self.solid().into())
    }
    /// A picture from the project, for parts that have none of their own. Without one, they show the texture of the
    /// `MeshRenderer`.
    fn texture(self, path: impl Into<String>) -> Solid {
        Solid::Texture(path.into(), self.solid().into())
    }
    /// Lays the picture flat onto every side, and repeats it after this many metres. Otherwise it fills each shape once.
    fn tile(self, size: f32) -> Solid {
        Solid::Tile(size, self.solid().into())
    }
    /// Shows a part of the picture, with numbers from 0 to 1. For pictures that hold several.
    fn uv(self, left: f32, top: f32, width: f32, height: f32) -> Solid {
        Solid::Uv([left, top, width, height], self.solid().into())
    }
    /// Lets it follow the bones that go through it, and bend within this distance of their joints. Without this,
    /// everything in a [`Bone`] moves stiffly with it.
    fn skin(self, softness: f32) -> Solid {
        Solid::Skin(softness, self.solid().into())
    }
    /// Cuts something out. Both have to be closed.
    fn subtracting(self, other: impl Part) -> Solid {
        Solid::Cut([self.solid(), other.solid()].into(), false)
    }
    /// Leaves what is in both.
    fn intersecting(self, other: impl Part) -> Solid {
        Solid::Cut([self.solid(), other.solid()].into(), true)
    }
}
impl Part for Solid {
    fn solid(self) -> Solid {
        self
    }
}
/// Nothing. Lets statements such as `x += 1.0` stand between the parts.
impl Part for () {
    fn solid(self) -> Solid {
        Solid::Group(vec![])
    }
}
impl<T: Model> Part for T {
    fn solid(self) -> Solid {
        let mut p = Parts::default();
        self.body(&mut p);
        p.solid()
    }
}

/// A behavior with a `body`. [`behavior!`] implements this.
pub trait Model: Component {
    fn body(&self, parts: &mut Parts);
}

/// Collects what a `body` lists.
#[derive(Default)]
pub struct Parts(Vec<Solid>);
impl Parts {
    pub fn add(&mut self, p: impl Part) {
        match p.solid() {
            Solid::Group(l) if l.is_empty() => {}
            s => self.0.push(s),
        }
    }
    pub fn solid(mut self) -> Solid {
        if self.0.len() == 1 { self.0.remove(0) } else { Solid::Group(self.0) }
    }
}

/// What [`Hook::Body`] calls.
#[doc(hidden)]
pub fn run_body<T: Model>(b: &[u8]) -> Solid {
    assert_eq!(b.len(), size_of::<T>());
    // SAFETY: these are the bytes of a T, which is Copy, from the world's column of T.
    unsafe { (b.as_ptr() as *const T).read_unaligned() }.solid()
}

// ---- shapes ------------------------------------------------------------------------------------

/// The names look like those of types, as in SwiftUI.
#[allow(non_snake_case)]
mod shapes {
    use super::*;

    /// A box around the origin.
    pub fn Cuboid(x: f32, y: f32, z: f32) -> Solid {
        RoundedCuboid(x, y, z, 0.0)
    }
    pub fn RoundedCuboid(x: f32, y: f32, z: f32, radius: f32) -> Solid {
        Solid::Cuboid { size: vec3(x, y, z), radius }
    }
    pub fn Sphere(radius: f32) -> Solid {
        Solid::Sphere(radius)
    }
    pub fn Cylinder(radius: f32, height: f32) -> Solid {
        Cone(radius, radius, height)
    }
    /// The radius at the bottom, and at the top.
    pub fn Cone(bottom: f32, top: f32, height: f32) -> Solid {
        let h = height / 2.0;
        Lathe([vec2(0.0, -h), vec2(bottom, -h), vec2(top, h), vec2(0.0, h)])
    }
    /// The height includes the round ends.
    pub fn Capsule(radius: f32, height: f32) -> Solid {
        Solid::Capsule(radius, height)
    }
    /// A ring lying flat: its radius, and that of the tube.
    pub fn Torus(radius: f32, tube: f32) -> Solid {
        Solid::Torus(radius, tube)
    }
    /// A flat rectangle that faces up.
    pub fn Plane(x: f32, z: f32) -> Solid {
        Solid::Plane(vec2(x, z))
    }
    /// Turns a line around the Y axis, as a potter does. Its points are (distance from the axis, height).
    pub fn Lathe(points: impl IntoIterator<Item = Vec2>) -> Solid {
        Solid::Lathe(points.into_iter().collect())
    }
    /// Gives a flat outline some depth along Z.
    pub fn Extrude(outline: impl IntoIterator<Item = Vec2>, depth: f32) -> Solid {
        Solid::Extrude { outline: outline.into_iter().collect(), depth }
    }
    /// A pipe along points, with its radius at the start and at the end. It is a ring if the last point is the first.
    pub fn Tube(path: impl IntoIterator<Item = Vec3>, start: f32, end: f32) -> Solid {
        Solid::Tube { path: path.into_iter().collect(), radius: [start, end] }
    }
    /// A sheet of `columns` times `rows` squares. `f` gets two numbers from 0 to 1 and returns a point. The side
    /// that faces up is the one where the first goes to the right and the second towards you.
    pub fn Surface(columns: u32, rows: u32, mut f: impl FnMut(f32, f32) -> Vec3) -> Solid {
        // More than the renderer accepts; this only keeps a mistake from filling the memory.
        let (columns, rows) = (columns.clamp(1, 4096), rows.clamp(1, 4096));
        let points = (0..=rows).flat_map(|r| (0..=columns).map(move |c| (c as f32 / columns as f32, r as f32 / rows as f32)));
        Solid::Surface { columns, points: points.map(|(u, v)| f(u, v)).collect() }
    }
    /// Your own triangles: three indices each, counterclockwise when seen from outside.
    pub fn Triangles(points: impl IntoIterator<Item = Vec3>, indices: impl IntoIterator<Item = u32>) -> Solid {
        Solid::Triangles { points: points.into_iter().collect(), indices: indices.into_iter().collect() }
    }

    pub fn Group(p: Parts) -> Solid {
        p.solid()
    }
    /// Parts that move with a joint, which is at the origin of this. Move the whole to where the joint should be.
    /// Bones inside of it move along. Names must be different within a model.
    pub fn Bone(name: impl Into<String>, p: Parts) -> Solid {
        Solid::Bone(name.into(), p.solid().into())
    }
    fn stack(direction: Vec3, spacing: f32, p: Parts) -> Solid {
        Solid::Stack { direction, spacing, parts: p.0 }
    }
    /// From left to right, with this much space between them. The whole is centred on the origin.
    pub fn HStack(spacing: f32, p: Parts) -> Solid {
        stack(Vec3::X, spacing, p)
    }
    /// From top to bottom.
    pub fn VStack(spacing: f32, p: Parts) -> Solid {
        stack(Vec3::NEG_Y, spacing, p)
    }
    /// From back to front.
    pub fn ZStack(spacing: f32, p: Parts) -> Solid {
        stack(Vec3::Z, spacing, p)
    }
}
pub use shapes::*;

// ---- joints ------------------------------------------------------------------------------------

/// A bone of a mesh, as it was made.
#[derive(Clone, Debug, PartialEq)]
pub struct BoneInfo {
    pub name: String,
    /// 0 for the model itself, or 1 + the number of the bone that this one is in. That comes earlier.
    pub parent: u32,
    pub rest: Vec3,
}

/// Finds the bones of a mesh by its path. The runtime installs it, since only the renderer knows where they end up.
pub struct ModelBones(pub fn(&World, &str) -> Result<Vec<BoneInfo>, String>);

/// The bones of the model on an entity.
pub fn model_bones(w: &mut World, e: Entity) -> Result<Vec<BoneInfo>, String> {
    update_models(w);
    let mesh = shown_mesh(w, e).ok_or("it has no mesh")?;
    let find = w.resource::<ModelBones>().ok_or("this program cannot make models")?.0;
    find(w, w.str(mesh.0))
}

/// Makes an entity for every bone of the model on `e` that has none yet, below `e` and each other. Returns how
/// many are new.
pub fn add_joints(w: &mut World, e: Entity) -> Result<usize, String> {
    let bones = model_bones(w, e)?;
    let (mut all, mut new) = (vec![e], 0);
    for b in &bones {
        let joint = w.joint(e, &b.name).unwrap_or_else(|| {
            new += 1;
            let from = if b.parent > 0 { bones[b.parent as usize - 1].rest } else { Vec3::ZERO };
            let name = w.intern(&b.name);
            let at = Transform { position: b.rest - from, ..Default::default() };
            w.spawn((Name { value: name }, at, Parent { entity: all[b.parent as usize] }, Joint { model: e, bone: name }))
        });
        all.push(joint);
    }
    Ok(new)
}

// ---- keeping meshes up to date -----------------------------------------------------------------

/// Which component it is, and its bytes.
type Key = (u16, Arc<[u8]>);

struct Slot {
    name: Asset,
    /// `None` when nothing uses it, until the next model takes it.
    key: Option<Key>,
    version: u32,
    /// For those that did not come from a `body`, and could not be made again.
    given: Option<Arc<Solid>>,
}

/// Turns the bytes of a component into a model.
pub(crate) type Body = Arc<dyn Fn(&[u8]) -> Result<Solid, String> + Send + Sync>;

/// The meshes that models need. Entities whose components have the same values share one.
///
/// They have paths such as `model:3`, so whatever takes a mesh takes them too. The numbers are used again,
/// because texts are never freed and a model may change in every frame.
#[derive(Default)]
pub struct Models {
    /// Ordered, so that it is always the same one that wins if an entity has two.
    bodies: BTreeMap<u16, Body>,
    /// Models that something else makes, such as a circuit, with the component that they belong to.
    given: HashMap<Entity, (u16, Arc<Solid>)>,
    /// Those that are new.
    fresh: Vec<Entity>,
    slots: Vec<Slot>,
    free: Vec<u32>,
    by_key: HashMap<Key, u32>,
    seen: u32,
    structure: u32,
}

impl Models {
    /// Sets or removes the body of a component. Makes all models again, since this happens after a reload.
    pub(crate) fn set(&mut self, id: u16, body: Option<Body>) {
        let had = self.bodies.remove(&id).is_some();
        if had || body.is_some() {
            self.bodies.extend(body.map(|b| (id, b)));
            self.slots.iter_mut().for_each(|s| s.version += 1);
            (self.seen, self.structure) = (0, 0);
        }
    }

    /// Shows these models on entities instead of what a `body` makes, as long as they have this component. They take the
    /// place of the last ones for it. Can be called in every frame: those that stay the same cost nothing.
    pub fn replace_given(&mut self, component: u16, models: Vec<(Entity, Solid)>) {
        let mut old = HashMap::new();
        self.given.retain(|e, g| g.0 != component || { old.insert(*e, g.1.clone()); false });
        for (e, s) in models {
            let same = old.remove(&e).filter(|o| **o == s);
            if same.is_none() {
                self.fresh.push(e);
            }
            self.given.insert(e, (component, same.unwrap_or_else(|| s.into())));
        }
        self.fresh.extend(old.into_keys());
    }

    fn slot(&self, path: &str) -> Option<(usize, &Slot)> {
        let i = path.strip_prefix("model:")?.parse().ok()?;
        self.slots.get(i).map(|s| (i, s))
    }

    /// Changes when the mesh does. `None` if it is not from here.
    pub fn version(&self, path: &str) -> Option<u32> {
        self.slot(path).map(|s| s.1.version)
    }

    /// All meshes in use.
    pub fn meshes(&self) -> impl Iterator<Item = Asset> {
        self.slots.iter().filter(|s| s.key.is_some()).map(|s| s.name)
    }

    /// Calls the `body` for a mesh.
    pub fn solid(&self, w: &World, path: &str) -> Result<Solid, String> {
        let slot = self.slot(path).ok_or("there is no such model")?.1;
        if let Some(s) = &slot.given {
            return Ok(Solid::clone(s));
        }
        let (id, data) = slot.key.as_ref().ok_or("there is no such model")?;
        let body = self.bodies.get(id).ok_or("its code is gone")?;
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| body(data))).unwrap_or_else(|_| Err(format!("the body of {} panicked", w.info(*id).name)))
    }

    /// Where an export puts the finished mesh. Made from the names and values of the fields, so that the game finds
    /// what the exporter made.
    pub fn baked_path(&self, w: &World, path: &str) -> Option<String> {
        let slot = self.slot(path)?.1;
        let (id, data) = slot.key.as_ref()?;
        if slot.given.is_some() {
            return Some(format!("model:{}", String::from_utf8_lossy(data)));
        }
        let info = w.info(*id);
        let mut text = info.name.as_bytes().to_vec();
        for f in info.fields {
            let b = &data[f.offset..f.offset + f.kind.size()];
            text.extend(f.name.bytes().chain([0]));
            match Value::from_field(f.kind, b) {
                // These numbers differ from run to run.
                Value::Str(s) => text.extend(w.str(s).bytes().chain([0])),
                Value::Entity(_) => return None,
                _ => text.extend(b),
            }
        }
        Some(format!("model:{:016x}", hash(&text)))
    }

    fn update(&mut self, w: &mut World) {
        if self.bodies.is_empty() && self.slots.is_empty() && self.fresh.is_empty() {
            return;
        }
        let since = std::mem::replace(&mut self.seen, w.version());
        let mut dirty = self.structure != w.structure_version();
        let mut new = vec![];
        // Backwards, so that the first one is written last.
        for &id in self.bodies.keys().rev() {
            for e in w.changed_entities(id, since) {
                if self.given.contains_key(&e) {
                    continue;
                }
                let data = w.get_raw(e, id).expect("it was just there");
                if let Some(m) = w.get::<ModelMesh>(e) {
                    let old = m.component as u16;
                    let same = || self.slot(w.str(m.mesh.0)).and_then(|s| s.1.key.as_ref()).is_some_and(|k| k.0 == id && *k.1 == *data);
                    if old < id && self.bodies.contains_key(&old) && w.has_id(e, old) || old == id && same() {
                        continue;
                    }
                }
                new.push((e, (id, Arc::from(data)), None));
            }
        }
        for e in std::mem::take(&mut self.fresh) {
            match self.given.get(&e).filter(|g| w.has_id(e, g.0)) {
                // The text of a number is the same on every machine, so an export can use this as well.
                Some((id, s)) => new.push((e, (*id, format!("{:016x}", hash(format!("{s:?}").as_bytes())).into_bytes().into()), Some(s.clone()))),
                None => dirty = true,
            }
        }
        // What is written from here on is newer than `seen`.
        w.advance();
        for (e, key, given) in new {
            let i = match self.by_key.get(&key) {
                Some(i) => *i as usize,
                None => {
                    let i = self.free.pop().map_or(self.slots.len(), |i| i as usize);
                    if i == self.slots.len() {
                        self.slots.push(Slot { name: w.asset(&format!("model:{i}")), key: None, version: 0, given: None });
                    }
                    self.slots[i].key = Some(key.clone());
                    self.slots[i].given = given;
                    self.slots[i].version += 1;
                    self.by_key.insert(key.clone(), i as u32);
                    i
                }
            };
            w.insert(e, ModelMesh { mesh: self.slots[i].name, component: key.0 as u32 });
            dirty = true;
        }
        if dirty {
            self.sweep(w);
        }
        self.structure = w.structure_version();
    }

    /// Frees what nobody uses any more.
    fn sweep(&mut self, w: &mut World) {
        self.given.retain(|e, g| w.has_id(*e, g.0));
        let (mut used, mut gone) = (vec![false; self.slots.len()], vec![]);
        for (e, m) in w.query::<(Entity, &ModelMesh)>() {
            let id = m.component as u16;
            match self.slot(w.str(m.mesh.0)) {
                Some((i, _)) if self.given.get(&e).map_or(self.bodies.contains_key(&id) && w.has_id(e, id), |g| g.0 == id) => used[i] = true,
                _ => gone.push((e, id)),
            }
        }
        for (e, _) in &gone {
            w.remove::<ModelMesh>(*e);
        }
        if gone.iter().any(|(e, _)| self.bodies.keys().any(|id| w.has_id(*e, *id))) {
            self.seen = 0; // another one takes over
        }
        for (i, s) in self.slots.iter_mut().enumerate().filter(|(i, _)| !used[*i]) {
            if let Some(k) = s.key.take() {
                self.by_key.remove(&k);
                s.given = None;
                self.free.push(i as u32);
                s.version += 1;
            }
        }
    }
}

/// FNV-1a.
fn hash(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf29ce484222325, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3))
}

/// Gives every entity with a model its mesh. Quick if none has changed.
pub fn update_models(w: &mut World) {
    w.with_resource::<Models, _>(|w, m| m.update(w));
}

/// The mesh that an entity shows: its model if it has one, or else what its `MeshRenderer` says.
pub fn shown_mesh(w: &World, e: Entity) -> Option<Asset> {
    let r = w.get::<MeshRenderer>(e)?;
    Some(w.get::<ModelMesh>(e).map_or(r.mesh, |m| m.mesh))
}
