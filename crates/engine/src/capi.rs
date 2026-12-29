//! The C ABI, used by the Swift SDK and open to C and C++. Mirrored in `sdk/swift/.../dumb_engine.h`;
//! change both together and bump [`VERSION`].
//!
//! A module exports `void dumb_module_c(const DumbApi *api, DumbApp *app)`.
//! Nothing here unwinds: errors are logged and return null/false/0.

use crate::*;
use std::{alloc::Layout, ffi::c_void};

pub const VERSION: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CStrRef {
    ptr: *const u8,
    len: usize,
}
impl CStrRef {
    fn new(s: &str) -> Self {
        CStrRef { ptr: s.as_ptr(), len: s.len() }
    }
    /// # Safety: the pointer must be valid for `len` bytes.
    unsafe fn get(&self) -> &str {
        if self.ptr.is_null() || self.len == 0 {
            return "";
        }
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(self.ptr, self.len) }).unwrap_or("")
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CField {
    name: CStrRef,
    /// Index in the order of [`FieldKind`]: F32 I32 U32 Bool Vec2 Vec3 Vec4 Quat Color Str Asset Entity.
    kind: u32,
    offset: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CHand {
    pub active: bool,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub select: f32,
    pub grab: f32,
    pub stick: [f32; 2],
}

type SystemFn = extern "C" fn(*mut World, *mut c_void);
type BodyFn = extern "C" fn(*mut Builder, *const u8, *mut c_void);
type ChunkFn = extern "C" fn(*mut c_void, usize, *const Entity, *const *mut u8);

#[repr(C)]
pub struct DumbApi {
    pub version: u32,
    pub register_component: extern "C" fn(*mut App, CStrRef, u32, u32, *const CField, usize, *const u8) -> u32,
    pub add_system: extern "C" fn(*mut App, u32, CStrRef, SystemFn, *mut c_void),
    pub component_id: extern "C" fn(*mut World, CStrRef) -> u32,
    pub component_size: extern "C" fn(*mut World, u32) -> u32,
    pub for_each_chunk: extern "C" fn(*mut World, *const u32, *const bool, usize, ChunkFn, *mut c_void),
    pub spawn: extern "C" fn(*mut World) -> Entity,
    pub despawn: extern "C" fn(*mut World, Entity) -> bool,
    pub insert: extern "C" fn(*mut World, Entity, u32, *const u8) -> bool,
    pub remove: extern "C" fn(*mut World, Entity, u32) -> bool,
    pub get: extern "C" fn(*mut World, Entity, u32, bool) -> *mut u8,
    pub intern: extern "C" fn(*mut World, CStrRef) -> u32,
    pub string: extern "C" fn(*mut World, u32) -> CStrRef,
    pub time: extern "C" fn(*mut World, *mut f32, *mut f64),
    pub log: extern "C" fn(*mut World, u32, CStrRef),
    pub key: extern "C" fn(*mut World, CStrRef, bool) -> bool,
    pub movement: extern "C" fn(*mut World, *mut f32),
    pub hand: extern "C" fn(*mut World, u32) -> CHand,
    pub push: extern "C" fn(*mut World, Entity, u32, *const f32),
    pub raycast: extern "C" fn(*mut World, *const f32, *const f32, *mut f32) -> Entity,
    pub find: extern "C" fn(*mut World, CStrRef) -> Entity,
    pub instantiate: extern "C" fn(*mut World, CStrRef, *const f32) -> Entity,
    pub change_scene: extern "C" fn(*mut World, CStrRef),
    pub translate: extern "C" fn(*mut World, CStrRef) -> u32,
    pub set_language: extern "C" fn(*mut World, CStrRef),
    pub net_host: extern "C" fn(*mut World, u16, u32),
    pub net_join: extern "C" fn(*mut World, CStrRef),
    pub net_leave: extern "C" fn(*mut World),
    pub net_send: extern "C" fn(*mut World, i32, CStrRef, *const u8, usize),
    pub net_state: extern "C" fn(*mut World) -> CNet,
    pub net_peer: extern "C" fn(*mut World, u32, u32) -> u32,
    pub net_own: extern "C" fn(*mut World, Entity, u32),
    pub net_message: extern "C" fn(*mut World, u32) -> CMessage,
    pub set_body: extern "C" fn(*mut App, u32, BodyFn, *mut c_void),
    pub add_solid: extern "C" fn(*mut Builder, u32, *const f32, usize, *const u32, usize, CStrRef),
    pub add_joints: extern "C" fn(*mut World, Entity),
    pub joint: extern "C" fn(*mut World, Entity, CStrRef) -> Entity,
    pub noise: extern "C" fn(*const f32) -> f32,
    pub ui: extern "C" fn(*mut World, Entity, u32) -> bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CNet {
    /// In the order of [`NetStatus`].
    status: u32,
    me: u32,
    peers: u32,
    joined: u32,
    left: u32,
    messages: u32,
    ticket: CStrRef,
    error: CStrRef,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CMessage {
    from: u32,
    name: CStrRef,
    data: *const u8,
    len: usize,
}

pub static API: DumbApi = DumbApi {
    version: VERSION,
    register_component,
    add_system,
    component_id,
    component_size,
    for_each_chunk,
    spawn,
    despawn,
    insert,
    remove,
    get,
    intern,
    string,
    time,
    log,
    key,
    movement,
    hand,
    push,
    raycast,
    find,
    instantiate,
    change_scene,
    translate,
    set_language,
    net_host,
    net_join,
    net_leave,
    net_send,
    net_state,
    net_peer,
    net_own,
    net_message,
    set_body,
    add_solid,
    add_joints,
    joint,
    noise: noise_at,
    ui,
};

/// Builds a model out of calls. What goes around parts takes the last ones off and puts the result back.
pub struct Builder(Result<Vec<Solid>, String>);
impl Default for Builder {
    fn default() -> Self {
        Builder(Ok(vec![]))
    }
}
impl Builder {
    fn finish(self) -> Result<Solid, String> {
        self.0.map(Solid::Group)
    }
    /// The numbers are in `dumb_engine.h`. `None` if something is missing.
    fn add(&mut self, what: u32, v: &[f32], ints: &[u32], text: &str) -> Option<()> {
        let stack = self.0.as_mut().ok()?;
        let f = |i: usize| v.get(i).copied();
        let v2 = |v: &[f32]| v.chunks_exact(2).map(|p| vec2(p[0], p[1])).collect::<Vec<_>>();
        let v3 = |v: &[f32]| v.chunks_exact(3).map(|p| vec3(p[0], p[1], p[2])).collect::<Vec<_>>();
        let mut last = |n: u32| Some(stack.split_off(stack.len().checked_sub(n as usize)?));
        let new = match what {
            0 => RoundedCuboid(f(0)?, f(1)?, f(2)?, f(3)?),
            1 => Lathe(v2(v)),
            2 => Sphere(f(0)?),
            3 => Capsule(f(0)?, f(1)?),
            4 => Torus(f(0)?, f(1)?),
            5 => Plane(f(0)?, f(1)?),
            6 => Extrude(v2(v.get(1..)?), f(0)?),
            7 => Tube(v3(v.get(2..)?), f(0)?, f(1)?),
            8 => Solid::Surface { columns: *ints.first()?, points: v3(v) },
            9 => Triangles(v3(v), ints.iter().copied()),
            20 => Solid::Group(last(*ints.first()?)?),
            21 => Solid::Stack { direction: vec3(f(0)?, f(1)?, f(2)?), spacing: f(3)?, parts: last(*ints.first()?)? },
            22 | 23 => {
                let [a, b] = <[Solid; 2]>::try_from(last(2)?).ok()?;
                if what == 22 { a.subtracting(b) } else { a.intersecting(b) }
            }
            _ => {
                let part = last(1)?.pop()?;
                match what {
                    10 => part.offset(f(0)?, f(1)?, f(2)?),
                    11 => part.rotate(Quat::from_xyzw(f(0)?, f(1)?, f(2)?, f(3)?)),
                    12 => part.stretch(f(0)?, f(1)?, f(2)?),
                    13 => part.anchor(f(0)?, f(1)?, f(2)?),
                    14 => part.color(Color([f(0)?, f(1)?, f(2)?, f(3)?])),
                    15 => part.segments(*ints.first()?),
                    16 => part.flat(),
                    17 => part.texture(text),
                    18 => part.tile(f(0)?),
                    19 => part.uv(f(0)?, f(1)?, f(2)?, f(3)?),
                    24 => Solid::Bone(text.into(), part.into()),
                    25 => part.skin(f(0)?),
                    _ => return None,
                }
            }
        };
        stack.push(new);
        Some(())
    }
}

/// Set while a module iterates chunks: moving entities then would invalidate its pointers.
#[derive(Default)]
struct Iterating(u32);

fn locked(w: &mut World, what: &str) -> bool {
    let l = w.resource::<Iterating>().is_some_and(|i| i.0 > 0);
    if l {
        w.log(Level::Error, format!("{what} is not allowed inside a query; collect entities first"));
    }
    l
}

// SAFETY (all functions below): the module passes back the pointers it was given, and buffers of the
// documented size. World pointers are only valid during the call that provided them.
macro_rules! w {
    ($p:expr) => {
        unsafe { &mut *$p }
    };
}

extern "C" fn register_component(app: *mut App, name: CStrRef, size: u32, align: u32, fields: *const CField, n: usize, default: *const u8) -> u32 {
    use FieldKind::*;
    const KINDS: [FieldKind; 12] = [F32, I32, U32, Bool, Vec2, Vec3, Vec4, Quat, Color, FieldKind::Str, FieldKind::Asset, FieldKind::Entity];
    let w = &mut w!(app).world;
    // Leaked on purpose: metadata is &'static, tiny, and only re-registered on hot reload.
    let leak = |s: CStrRef| -> &'static str { unsafe { s.get() }.to_string().leak() };
    let fields = if n == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(fields, n) } };
    let ok = Layout::from_size_align(size as usize, align as usize).is_ok_and(|l| l.align() <= 64 && l.size() <= 4096)
        && fields.iter().all(|f| {
            KINDS.get(f.kind as usize).is_some_and(|k| f.offset as usize + k.size() <= size as usize && f.offset as usize % k.align() == 0)
        });
    let name = leak(name);
    if !ok || !valid_name(name) {
        w.log(Level::Error, format!("component {name:?}: invalid name or layout"));
        return u32::MAX;
    }
    if w.id_by_name(name).is_some_and(|i| w.info(i).name != name) {
        w.log(Level::Error, format!("component {name:?}: name hash collision, please rename it"));
        return u32::MAX;
    }
    let fields: Vec<FieldInfo> =
        fields.iter().map(|f| FieldInfo { name: leak(f.name), kind: KINDS[f.kind as usize], offset: f.offset as usize }).collect();
    // Rust code relies on the layout of its own types, so for those the other side has to match.
    if let Some(i) = w.id_by_name(name).filter(|&i| !w.info(i).module.is_empty()) {
        let own = w.info(i);
        let shape = |f: &FieldInfo| (f.name, f.offset, f.kind.size());
        if own.layout.size() == size as usize && own.fields.iter().map(shape).eq(fields.iter().map(shape)) {
            return i as u32;
        }
        let expected = own.fields.iter().map(|f| format!("{}: {:?}", f.name, f.kind)).collect::<Vec<_>>().join(", ");
        w.log(Level::Error, format!("component {name:?} exists already, with other fields: {expected}. Declare the same ones, or use another name or a namespace"));
        return u32::MAX;
    }
    let default: Box<[u8]> = if size == 0 { [].into() } else { unsafe { std::slice::from_raw_parts(default, size as usize) }.into() };
    let layout = Layout::from_size_align(size as usize, align as usize).unwrap();
    let id = w.register_info(ComponentInfo { name, module: "", layout, fields: fields.leak(), default, transient: false });
    // The code may have had one before it was reloaded.
    w.resource_or_default::<Models>().set(id, None);
    id as u32
}
extern "C" fn add_system(app: *mut App, stage: u32, name: CStrRef, f: SystemFn, ctx: *mut c_void) {
    struct Ctx(*mut c_void);
    // SAFETY: systems run one at a time on the main thread.
    unsafe impl Send for Ctx {}
    let ctx = Ctx(ctx);
    let stage = Stage::ALL[(stage as usize).min(4)];
    w!(app).schedule.add(stage, unsafe { name.get() }, move |w| {
        let c = &ctx;
        f(w, c.0)
    });
}
/// The function gets the bytes of a component, and lists its parts with `add_solid`.
extern "C" fn set_body(app: *mut App, id: u32, f: BodyFn, ctx: *mut c_void) {
    struct Ctx(*mut c_void);
    // SAFETY: bodies run one at a time on the main thread.
    unsafe impl Send for Ctx {}
    unsafe impl Sync for Ctx {}
    let (ctx, w) = (Ctx(ctx), &mut w!(app).world);
    if id < w.component_count() as u32 {
        let body = move |b: &[u8]| {
            let (c, mut out) = (&ctx, Builder::default());
            f(&mut out, b.as_ptr(), c.0);
            out.finish()
        };
        w.resource_or_default::<Models>().set(id as u16, Some(std::sync::Arc::new(body)));
        let shows = w.register::<MeshRenderer>();
        w.resource_or_default::<behavior::Required>().0.insert(id as u16, vec![shows]);
    }
}
extern "C" fn add_solid(b: *mut Builder, what: u32, v: *const f32, n: usize, ints: *const u32, m: usize, text: CStrRef) {
    let (v, ints) = unsafe { (if n == 0 { &[][..] } else { std::slice::from_raw_parts(v, n) }, if m == 0 { &[][..] } else { std::slice::from_raw_parts(ints, m) }) };
    let b = w!(b);
    if b.0.is_ok() && b.add(what, v, ints, unsafe { text.get() }).is_none() {
        b.0 = Err(format!("part {what} of a model does not have what it needs"));
    }
}
extern "C" fn add_joints(w: *mut World, e: Entity) {
    if !locked(w!(w), "adding joints") {
        WorldExt::add_joints(w!(w), e)
    }
}
extern "C" fn joint(w: *mut World, e: Entity, bone: CStrRef) -> Entity {
    w!(w).joint(e, unsafe { bone.get() }).unwrap_or_default()
}
extern "C" fn noise_at(v: *const f32) -> f32 {
    noise(Vec3::from_slice(unsafe { std::slice::from_raw_parts(v, 3) }))
}
/// `what`: 0 clicked, 1 changed, 2 hovered, 3 pressed, 4 focused, 5 whether the pointer is on anything.
extern "C" fn ui(w: *mut World, e: Entity, what: u32) -> bool {
    let u = w!(w).ui();
    match what {
        0 => u.clicked(e),
        1 => u.changed(e),
        5 => u.over,
        _ => e != Entity::NONE && [u.hovered, u.pressed, u.focused].get(what as usize - 2) == Some(&e),
    }
}
extern "C" fn component_id(w: *mut World, name: CStrRef) -> u32 {
    w!(w).id_by_name(unsafe { name.get() }).map_or(u32::MAX, |i| i as u32)
}
extern "C" fn component_size(w: *mut World, id: u32) -> u32 {
    let w = w!(w);
    if id < w.component_count() as u32 { w.info(id as u16).layout.size() as u32 } else { 0 }
}
extern "C" fn for_each_chunk(w: *mut World, ids: *const u32, write: *const bool, n: usize, f: ChunkFn, ctx: *mut c_void) {
    let (ids, write) = unsafe { (std::slice::from_raw_parts(ids, n), std::slice::from_raw_parts(write, n)) };
    if ids.iter().any(|&i| i >= w!(w).component_count() as u32) {
        return;
    }
    let ids: Vec<u16> = ids.iter().map(|&i| i as u16).collect();
    // Collect first: the callback may call back into the world (reads, logging).
    let mut chunks = vec![];
    w!(w).for_each_chunk(&ids, write, &mut |rows, e, cols| chunks.push((rows, e, cols.to_vec())));
    w!(w).resource_or_default::<Iterating>().0 += 1;
    for (rows, e, cols) in chunks {
        f(ctx, rows, e, cols.as_ptr());
    }
    w!(w).resource_or_default::<Iterating>().0 -= 1;
}
extern "C" fn spawn(w: *mut World) -> Entity {
    if locked(w!(w), "spawn") { Entity::NONE } else { w!(w).spawn(()) }
}
extern "C" fn despawn(w: *mut World, e: Entity) -> bool {
    !locked(w!(w), "despawn") && {
        let had = w!(w).contains(e);
        w!(w).despawn_tree(e);
        had
    }
}
extern "C" fn insert(w: *mut World, e: Entity, id: u32, data: *const u8) -> bool {
    let w = w!(w);
    if id >= w.component_count() as u32 || !w.has_id(e, id as u16) && locked(w, "adding a component") {
        return false;
    }
    let n = w.info(id as u16).layout.size();
    w.insert_raw(e, id as u16, if n == 0 { &[] } else { unsafe { std::slice::from_raw_parts(data, n) } })
}
extern "C" fn remove(w: *mut World, e: Entity, id: u32) -> bool {
    id < w!(w).component_count() as u32 && !locked(w!(w), "removing a component") && w!(w).remove_id(e, id as u16)
}
extern "C" fn get(w: *mut World, e: Entity, id: u32, write: bool) -> *mut u8 {
    let w = w!(w);
    if id >= w.component_count() as u32 {
        return std::ptr::null_mut();
    }
    if write {
        w.get_raw_mut(e, id as u16).map_or(std::ptr::null_mut(), |b| b.as_mut_ptr())
    } else {
        w.get_raw(e, id as u16).map_or(std::ptr::null_mut(), |b| b.as_ptr() as *mut u8)
    }
}
extern "C" fn intern(w: *mut World, s: CStrRef) -> u32 {
    w!(w).intern(unsafe { s.get() }).0
}
extern "C" fn string(w: *mut World, s: u32) -> CStrRef {
    CStrRef::new(w!(w).str(Str(s)))
}
extern "C" fn time(w: *mut World, dt: *mut f32, elapsed: *mut f64) {
    let t = w!(w).time();
    unsafe { (*dt, *elapsed) = (t.dt, t.elapsed) }
}
extern "C" fn log(w: *mut World, level: u32, s: CStrRef) {
    let l = [Level::Info, Level::Warn, Level::Error][level.min(2) as usize];
    w!(w).log(l, unsafe { s.get() })
}
extern "C" fn key(w: *mut World, name: CStrRef, pressed: bool) -> bool {
    let i = w!(w).input();
    Key::from_name(unsafe { name.get() }).is_some_and(|k| if pressed { i.key_pressed(k) } else { i.key(k) })
}
extern "C" fn movement(w: *mut World, out: *mut f32) {
    let m = w!(w).input().movement();
    unsafe { (*out, *out.add(1)) = (m.x, m.y) }
}
extern "C" fn hand(w: *mut World, i: u32) -> CHand {
    let h = &w!(w).input().xr.hands[(i & 1) as usize];
    CHand {
        active: h.active(),
        position: h.grip.position.to_array(),
        rotation: h.grip.rotation.to_array(),
        select: h.select,
        grab: h.grab,
        stick: h.stick.to_array(),
    }
}
extern "C" fn push(w: *mut World, e: Entity, kind: u32, v: *const f32) {
    let v = Vec3::from_slice(unsafe { std::slice::from_raw_parts(v, 3) });
    w!(w).push(e, [Push::Force(v), Push::Impulse(v), Push::Torque(v), Push::AngularImpulse(v)][kind.min(3) as usize])
}
/// `out` receives point, normal and fraction: seven floats.
extern "C" fn raycast(w: *mut World, o: *const f32, r: *const f32, out: *mut f32) -> Entity {
    let v = |p| Vec3::from_slice(unsafe { std::slice::from_raw_parts(p, 3) });
    let Some(h) = w!(w).raycast(v(o), v(r)) else { return Entity::NONE };
    let vals = [h.point.x, h.point.y, h.point.z, h.normal.x, h.normal.y, h.normal.z, h.fraction];
    unsafe { std::ptr::copy_nonoverlapping(vals.as_ptr(), out, 7) };
    h.entity
}
extern "C" fn find(w: *mut World, name: CStrRef) -> Entity {
    w!(w).find(unsafe { name.get() }).unwrap_or_default()
}
extern "C" fn instantiate(w: *mut World, scene: CStrRef, at: *const f32) -> Entity {
    let p = Vec3::from_slice(unsafe { std::slice::from_raw_parts(at, 3) });
    if locked(w!(w), "placing a scene") {
        return Entity::NONE;
    }
    w!(w).instantiate(unsafe { scene.get() }, Transform { position: p, ..Default::default() })
}
extern "C" fn change_scene(w: *mut World, scene: CStrRef) {
    w!(w).change_scene(unsafe { scene.get() })
}
/// The translation, interned.
extern "C" fn translate(w: *mut World, key: CStrRef) -> u32 {
    let s = w!(w).tr(unsafe { key.get() }).to_string();
    w!(w).intern(&s).0
}
extern "C" fn set_language(w: *mut World, code: CStrRef) {
    w!(w).set_language(unsafe { code.get() })
}
extern "C" fn net_host(w: *mut World, port: u16, max_players: u32) {
    w!(w).host(HostConfig { port, max_players, ..Default::default() })
}
extern "C" fn net_join(w: *mut World, ticket: CStrRef) {
    w!(w).join(unsafe { ticket.get() })
}
extern "C" fn net_leave(w: *mut World) {
    w!(w).leave()
}
/// `to`: -1 for everybody else.
extern "C" fn net_send(w: *mut World, to: i32, name: CStrRef, data: *const u8, n: usize) {
    let data = if n == 0 { &[] } else { unsafe { std::slice::from_raw_parts(data, n) } };
    w!(w).send(if to < 0 { To::All } else { To::Peer(to as u32) }, unsafe { name.get() }, data)
}
/// The texts are valid until the end of the system.
extern "C" fn net_state(w: *mut World) -> CNet {
    let n = w!(w).net();
    CNet {
        status: n.status as u32,
        me: n.me,
        peers: n.peers.len() as u32,
        joined: n.joined.len() as u32,
        left: n.left.len() as u32,
        messages: n.received.len() as u32,
        ticket: CStrRef::new(&n.ticket),
        error: CStrRef::new(&n.error),
    }
}
/// `list`: 0 everybody else, 1 those that just joined, 2 those that just left.
extern "C" fn net_peer(w: *mut World, list: u32, i: u32) -> u32 {
    let n = w!(w).net();
    [&n.peers, &n.joined, &n.left][list.min(2) as usize].get(i as usize).copied().unwrap_or(u32::MAX)
}
extern "C" fn net_own(w: *mut World, e: Entity, owner: u32) {
    if !locked(w!(w), "changing the owner") {
        w!(w).set_owner(e, owner)
    }
}
extern "C" fn net_message(w: *mut World, i: u32) -> CMessage {
    match w!(w).net().received.get(i as usize) {
        Some(m) => CMessage { from: m.from, name: CStrRef::new(&m.name), data: m.data.as_ptr(), len: m.data.len() },
        None => CMessage { from: u32::MAX, name: CStrRef::new(""), data: std::ptr::null(), len: 0 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn components_of_rust_code_keep_their_layout() {
        let mut app = App::new();
        let mut add = |name: &str, field: &str, kind: u32, size: u32| {
            let f = CField { name: CStrRef::new(field), kind, offset: 0 };
            register_component(&mut app, CStrRef::new(name), size, 4, &f, 1, vec![0u8; size as usize].as_ptr())
        };
        let own = add("Mine", "x", 0, 4);
        assert_ne!(own, u32::MAX);
        assert_eq!(add("Mine", "y", 0, 4), own, "their own can change in a reload");
        assert_eq!(add("Name", "value", 0, 4), add("Name", "value", 9, 4), "same shape");
        assert_eq!(add("Name", "text", 9, 4), u32::MAX);
        assert_eq!(add("Transform", "position", 5, 12), u32::MAX);
        app.world.spawn((Transform::default(), Name::default()));
        assert_eq!(app.world.query::<(&Transform, &Name)>().count(), 1);
        assert_eq!(app.world.resource::<Log>().unwrap().lines.len(), 2);
    }

    #[test]
    fn models_from_other_languages() {
        extern "C" fn body(b: *mut Builder, data: *const u8, ctx: *mut c_void) {
            let size = unsafe { *(data as *const f32) };
            let part = |what, v: &[f32], ints: &[u32], text| add_solid(b, what, v.as_ptr(), v.len(), ints.as_ptr(), ints.len(), CStrRef::new(text));
            part(0, &[size, 1.0, 1.0, 0.0], &[], "");
            part(2, &[0.5], &[], "");
            part(22, &[], &[], "");
            part(17, &[], &[], "a.png");
            part(1, &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0], &[], "");
            part(24, &[], &[], "Bone");
            if !ctx.is_null() {
                part(20, &[], &[3], "");
            }
        }
        let f = CField { name: CStrRef::new("size"), kind: 0, offset: 0 };
        let mut app = App::new();
        let id = register_component(&mut app, CStrRef::new("Thing"), 4, 4, &f, 1, 2f32.to_ne_bytes().as_ptr());
        let e = app.world.spawn(Transform::default());
        let mut made = |ctx: usize| {
            set_body(&mut app, id, body, ctx as *mut c_void);
            add_component(&mut app.world, e, id as u16);
            app.update(0.0, false);
            let w = &app.world;
            w.resource::<Models>().unwrap().solid(w, w.str(shown_mesh(w, e).unwrap().0))
        };
        let expected = Solid::Group(vec![
            Cuboid(2.0, 1.0, 1.0).subtracting(Sphere(0.5)).texture("a.png"),
            Solid::Bone("Bone".into(), Lathe([vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0)]).into()),
        ]);
        assert_eq!(made(0), Ok(expected));
        assert!(made(1).unwrap_err().contains("part 20"), "there are not three");
    }
}
