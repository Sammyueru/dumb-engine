use crate::*;
use std::{collections::HashMap, ffi::c_void};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Move {
    pos: [f32; 3],
    rot: [f32; 4],
    lin: [f32; 3],
    ang: [f32; 3],
    user: u64,
    body: u64,
}

unsafe extern "C" {
    fn dumb3_world_create(gravity: *const f32, workers: i32) -> u32;
    fn dumb3_world_destroy(w: u32);
    fn dumb3_world_gravity(w: u32, g: *const f32);
    fn dumb3_world_step(w: u32, dt: f32, substeps: i32);
    fn dumb3_body_create(w: u32, kind: i32, pos: *const f32, rot: *const f32, lin: *const f32, ang: *const f32, gs: f32, ld: f32, ad: f32, lock: i32, bullet: i32, user: u64) -> u64;
    fn dumb3_body_destroy(b: u64);
    fn dumb3_shape_primitive(b: u64, kind: i32, size: *const f32, off: *const f32, density: f32, friction: f32, rest: f32, sensor: i32) -> i32;
    fn dumb3_shape_hull(b: u64, pts: *const f32, n: i32, density: f32, friction: f32, rest: f32, sensor: i32) -> i32;
    fn dumb3_shape_mesh(b: u64, pts: *const f32, n: i32, idx: *const i32, tris: i32, friction: f32, rest: f32) -> *mut c_void;
    fn dumb3_mesh_destroy(m: *mut c_void);
    fn dumb3_body_teleport(b: u64, pos: *const f32, rot: *const f32);
    fn dumb3_body_target(b: u64, pos: *const f32, rot: *const f32, dt: f32);
    fn dumb3_body_velocity(b: u64, lin: *const f32, ang: *const f32);
    fn dumb3_body_push(b: u64, kind: i32, v: *const f32);
    fn dumb3_moves(w: u32, from: i32, out: *mut Move, cap: i32) -> i32;
    fn dumb3_contacts(w: u32, from: i32, out: *mut RawContact, cap: i32) -> i32;
    fn dumb3_raycast(w: u32, o: *const f32, r: *const f32, out: *mut f32, user: *mut u64) -> i32;
}

struct Body {
    id: u64,
    kind: BodyKind,
    collider: Collider,
    body: Option<RigidBody>,
    scale: Vec3,
    /// What physics last wrote, to notice when something else moved the entity.
    pos: Vec3,
    rot: Quat,
    vel: Velocity,
    mesh: *mut c_void,
    source: Option<(Asset, u32)>,
}

/// The mesh that a collider is made from, if it is, and its version.
fn source(w: &World, e: Entity, c: &Collider) -> Option<(Asset, u32)> {
    if !matches!(c.shape, Shape::Hull | Shape::Mesh) {
        return None;
    }
    let mesh = if c.mesh.0 == Str::EMPTY { shown_mesh(w, e)? } else { c.mesh };
    Some((mesh, w.resource::<Models>().and_then(|m| m.version(w.str(mesh.0))).unwrap_or(0)))
}

pub struct Physics3D {
    world: u32,
    bodies: HashMap<Entity, Body>,
}
// SAFETY: Box3D worlds may be used from any one thread at a time; the World resource ensures that.
unsafe impl Send for Physics3D {}

impl Drop for Physics3D {
    fn drop(&mut self) {
        // SAFETY: the world goes first, then the meshes its shapes referenced.
        unsafe {
            let _one = crate::WORLDS.lock();
            dumb3_world_destroy(self.world);
            self.bodies.values().filter(|b| !b.mesh.is_null()).for_each(|b| dumb3_mesh_destroy(b.mesh));
        }
    }
}

impl Physics3D {
    fn new(workers: usize) -> Self {
        // SAFETY: plain call.
        let _one = crate::WORLDS.lock();
        let world = unsafe { dumb3_world_create([0.0f32, -9.81, 0.0].as_ptr(), workers.clamp(1, 4) as i32) };
        Physics3D { world, bodies: HashMap::new() }
    }
    fn destroy(&mut self, e: Entity) {
        if let Some(b) = self.bodies.remove(&e) {
            // SAFETY: the id is ours; the mesh is only referenced by the body destroyed first.
            unsafe {
                dumb3_body_destroy(b.id);
                if !b.mesh.is_null() {
                    dumb3_mesh_destroy(b.mesh);
                }
            }
        }
    }

    fn create(&mut self, w: &mut World, e: Entity, c: Collider, rb: Option<RigidBody>, a: Affine3A) {
        let (scale, rot, pos) = a.to_scale_rotation_translation();
        let vel = w.get::<Velocity>(e).copied().unwrap_or_default();
        let mut kind = rb.map_or(BodyKind::Static, |b| b.kind);
        if c.shape == Shape::Mesh && kind == BodyKind::Dynamic {
            w.log(Level::Warn, format!("{}: mesh colliders are static only; use Hull for moving bodies", w.name(e)));
            kind = BodyKind::Static;
        }
        let r = rb.unwrap_or_default();
        let source = source(w, e, &c);
        let (size, s) = (c.size * scale.abs(), scale.abs());
        let off = c.offset * scale;
        let tiny = |v: f32| (v * 0.5).max(0.005);
        // SAFETY: arrays have the lengths the shim reads.
        unsafe {
            let id = dumb3_body_create(
                self.world, kind.0 as i32, pos.as_ref().as_ptr(), rot.to_array().as_ptr(), vel.linear.as_ref().as_ptr(),
                vel.angular.as_ref().as_ptr(), r.gravity_scale, r.linear_damping, r.angular_damping, r.lock_rotation as i32,
                r.bullet as i32, crate::user(e),
            );
            let mut mesh = std::ptr::null_mut();
            let prim = |k: i32, v: [f32; 3]| {
                dumb3_shape_primitive(id, k, v.as_ptr(), off.as_ref().as_ptr(), c.density, c.friction, c.restitution, c.sensor as i32) != 0
            };
            let ok = match c.shape {
                Shape::Sphere => prim(1, [tiny(c.size.x * s.max_element()), 0.0, 0.0]),
                Shape::Capsule => {
                    let radius = tiny(c.size.x * s.x.max(s.z));
                    prim(2, [radius, (size.y * 0.5 - radius).max(0.005), 0.0])
                }
                Shape::Hull | Shape::Mesh => {
                    let path = source.map_or("", |s| w.str(s.0.0)).to_string();
                    let data = w.with_resource::<CollisionMeshes, _>(|w, m| (m.0)(w, &path)).flatten();
                    match data {
                        Some((pts, idx)) if !pts.is_empty() => {
                            let pts: Vec<Vec3> = pts.iter().map(|p| *p * scale + off).collect();
                            if c.shape == Shape::Hull {
                                dumb3_shape_hull(id, pts.as_ptr() as _, pts.len() as i32, c.density, c.friction, c.restitution, c.sensor as i32) != 0
                            } else {
                                // Mirroring flips winding, and Box3D triangles are one-sided.
                                let mut idx: Vec<i32> = idx.iter().map(|i| *i as i32).collect();
                                if scale.x * scale.y * scale.z < 0.0 {
                                    idx.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
                                }
                                mesh = dumb3_shape_mesh(id, pts.as_ptr() as _, pts.len() as i32, idx.as_ptr(), idx.len() as i32 / 3, c.friction, c.restitution);
                                !mesh.is_null()
                            }
                        }
                        _ => false,
                    }
                }
                _ => prim(0, [tiny(size.x), tiny(size.y), tiny(size.z)]),
            };
            if !ok {
                w.log(Level::Warn, format!("{}: could not build its {:?} collider", w.name(e), c.shape));
            }
            self.bodies.insert(e, Body { id, kind, collider: c, body: rb, scale, pos, rot, vel, mesh, source });
        }
    }

    fn sync(&mut self, w: &mut World, dt: f32) {
        let gone: Vec<Entity> = self.bodies.keys().filter(|e| !w.has::<Collider>(**e)).copied().collect();
        gone.into_iter().for_each(|e| self.destroy(e));
        let items: Vec<_> = w.query::<(Entity, &Collider, Option<&RigidBody>, Option<&Velocity>, &Transform, Option<&Parent>)>().iter()
            .map(|(e, c, r, v, t, p)| {
                let (mut r, mut v) = (r.copied(), v.copied());
                // Moved over the network, so nothing here can push it.
                if w.has::<Remote>(e) {
                    v = None;
                    r = r.map(|r| RigidBody { kind: if r.kind == BodyKind::Dynamic { BodyKind::Kinematic } else { r.kind }, ..r });
                }
                (e, *c, r, v, p.is_none().then(|| t.affine()))
            })
            .collect();
        for (e, c, rb, vel, a) in items {
            let a = a.unwrap_or_else(|| world_affine(w, e));
            let (scale, rot, pos) = a.to_scale_rotation_translation();
            let Some(b) = self.bodies.get_mut(&e) else {
                self.create(w, e, c, rb, a);
                continue;
            };
            if b.collider != c || b.body != rb || b.source != source(w, e, &c) || !b.scale.abs_diff_eq(scale, 1e-4 * b.scale.abs().max_element().max(1.0)) {
                self.destroy(e);
                self.create(w, e, c, rb, a);
                continue;
            }
            // Parented bodies go through a matrix roundtrip, so allow for rounding.
            let moved = !b.pos.abs_diff_eq(pos, 1e-4) || b.rot.dot(rot).abs() < 0.999_999;
            // SAFETY: b.id is a live body of our world.
            unsafe {
                if moved {
                    let (p, r) = (pos.to_array(), rot.to_array());
                    if b.kind == BodyKind::Kinematic {
                        dumb3_body_target(b.id, p.as_ptr(), r.as_ptr(), dt)
                    } else {
                        dumb3_body_teleport(b.id, p.as_ptr(), r.as_ptr())
                    }
                    (b.pos, b.rot) = (pos, rot);
                } else if b.kind == BodyKind::Kinematic && vel.is_none() {
                    dumb3_body_velocity(b.id, [0.0f32; 3].as_ptr(), [0.0f32; 3].as_ptr());
                }
                if let Some(v) = vel.filter(|v| *v != b.vel) {
                    dumb3_body_velocity(b.id, v.linear.to_array().as_ptr(), v.angular.to_array().as_ptr());
                    b.vel = v;
                }
            }
        }
    }

    fn write_back(&mut self, w: &mut World) {
        let mut buf = [Move::default(); 256];
        let mut at = 0;
        loop {
            // SAFETY: cap matches the buffer.
            let n = unsafe { dumb3_moves(self.world, at, buf.as_mut_ptr(), buf.len() as i32) };
            for m in &buf[..n as usize] {
                let e = crate::entity(w, m.user);
                let Some(b) = self.bodies.get_mut(&e) else { continue };
                let (pos, rot) = (Vec3::from(m.pos), Quat::from_array(m.rot));
                (b.pos, b.rot) = (pos, rot);
                b.vel = Velocity { linear: m.lin.into(), angular: m.ang.into() };
                if w.has::<Velocity>(e) {
                    w.insert(e, b.vel);
                }
                if w.has::<Parent>(e) {
                    set_world_affine(w, e, Affine3A::from_scale_rotation_translation(b.scale, rot, pos));
                } else if let Some(t) = w.get_mut::<Transform>(e) {
                    (t.position, t.rotation) = (pos, rot);
                }
            }
            if n < buf.len() as i32 {
                return;
            }
            at += n;
        }
    }
}

pub fn step(w: &mut World, cmds: &[(Entity, Push)]) {
    if w.resource::<Physics3D>().is_none() {
        if w.query::<&Collider>().count() == 0 {
            return;
        }
        let p = Physics3D::new(w.pool.workers() + 1);
        w.insert_resource(p);
    }
    w.with_resource::<Physics3D, _>(|w, p| {
        let dt = w.dt();
        p.sync(w, dt);
        // SAFETY: live world and bodies.
        unsafe {
            for (e, c) in cmds {
                if let Some(b) = p.bodies.get(e) {
                    let (k, v) = push_parts(*c);
                    dumb3_body_push(b.id, k, v.to_array().as_ptr());
                }
            }
            dumb3_world_step(p.world, dt, SUBSTEPS);
        }
        p.write_back(w);
        push_contacts(w, |at, buf| unsafe { dumb3_contacts(p.world, at, buf.as_mut_ptr(), buf.len() as i32) as usize });
    });
}

pub fn raycast(w: &World, o: Vec3, r: Vec3) -> Option<RayHit> {
    let p = w.resource::<Physics3D>()?;
    let (mut out, mut user) = ([0f32; 7], 0);
    // SAFETY: out has the 7 floats the shim writes.
    (unsafe { dumb3_raycast(p.world, o.to_array().as_ptr(), r.to_array().as_ptr(), out.as_mut_ptr(), &mut user) } != 0).then(|| RayHit {
        entity: crate::entity(w, user),
        point: vec3(out[0], out[1], out[2]),
        normal: vec3(out[3], out[4], out[5]),
        fraction: out[6],
    })
}

pub fn set_gravity(w: &mut World, g: Vec3) {
    if w.resource::<Physics3D>().is_none() {
        let p = Physics3D::new(w.pool.workers() + 1);
        w.insert_resource(p);
    }
    // SAFETY: live world.
    unsafe { dumb3_world_gravity(w.resource::<Physics3D>().unwrap().world, g.to_array().as_ptr()) }
}
