use crate::*;
use std::collections::HashMap;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Move {
    pos: [f32; 2],
    cs: [f32; 2],
    lin: [f32; 2],
    ang: f32,
    pad: u32,
    user: u64,
    body: u64,
}

unsafe extern "C" {
    fn dumb2_world_create(gravity: *const f32) -> u32;
    fn dumb2_world_destroy(w: u32);
    fn dumb2_world_gravity(w: u32, g: *const f32);
    fn dumb2_world_step(w: u32, dt: f32, substeps: i32);
    fn dumb2_body_create(w: u32, kind: i32, pos: *const f32, cs: *const f32, lin: *const f32, ang: f32, gs: f32, ld: f32, ad: f32, lock: i32, bullet: i32, user: u64) -> u64;
    fn dumb2_body_destroy(b: u64);
    fn dumb2_shape(b: u64, kind: i32, size: *const f32, off: *const f32, density: f32, friction: f32, rest: f32, sensor: i32) -> i32;
    fn dumb2_body_teleport(b: u64, pos: *const f32, cs: *const f32);
    fn dumb2_body_target(b: u64, pos: *const f32, cs: *const f32, dt: f32);
    fn dumb2_body_velocity(b: u64, lin: *const f32, ang: f32);
    fn dumb2_body_push(b: u64, kind: i32, v: *const f32);
    fn dumb2_moves(w: u32, from: i32, out: *mut Move, cap: i32) -> i32;
    fn dumb2_contacts(w: u32, from: i32, out: *mut RawContact, cap: i32) -> i32;
    fn dumb2_raycast(w: u32, o: *const f32, r: *const f32, out: *mut f32, user: *mut u64) -> i32;
}

struct Body {
    id: u64,
    kind: BodyKind,
    collider: Collider2D,
    body: Option<RigidBody2D>,
    scale: Vec2,
    pos: Vec2,
    angle: f32,
    vel: Velocity2D,
}

pub struct Physics2D {
    world: u32,
    bodies: HashMap<Entity, Body>,
}

impl Drop for Physics2D {
    fn drop(&mut self) {
        // SAFETY: our world.
        let _one = crate::WORLDS.lock();
        unsafe { dumb2_world_destroy(self.world) }
    }
}

fn decompose(a: Affine3A) -> (Vec2, f32, Vec2) {
    let (s, r, p) = a.to_scale_rotation_translation();
    (s.truncate(), angle_z(r), p.truncate())
}
fn angle_z(r: Quat) -> f32 {
    let x = r * Vec3::X;
    x.y.atan2(x.x)
}
fn cs(a: f32) -> [f32; 2] {
    [a.cos(), a.sin()]
}
fn angle_diff(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(std::f32::consts::TAU);
    d.min(std::f32::consts::TAU - d)
}

impl Physics2D {
    fn new() -> Self {
        // SAFETY: plain call.
        let _one = crate::WORLDS.lock();
        Physics2D { world: unsafe { dumb2_world_create([0.0f32, -9.81].as_ptr()) }, bodies: HashMap::new() }
    }
    fn destroy(&mut self, e: Entity) {
        if let Some(b) = self.bodies.remove(&e) {
            // SAFETY: our body.
            unsafe { dumb2_body_destroy(b.id) }
        }
    }

    fn create(&mut self, w: &mut World, e: Entity, c: Collider2D, rb: Option<RigidBody2D>, a: Affine3A) {
        let (scale, angle, pos) = decompose(a);
        let vel = w.get::<Velocity2D>(e).copied().unwrap_or_default();
        let kind = rb.map_or(BodyKind::Static, |b| b.kind);
        let r = rb.unwrap_or_default();
        let s = scale.abs();
        let tiny = |v: f32| (v * 0.5).max(0.005);
        let (k, size) = match c.shape {
            Shape2D::Circle => (1, [tiny(c.size.x * s.max_element()), 0.0]),
            Shape2D::Capsule => {
                let radius = tiny(c.size.x * s.x);
                (2, [radius, (c.size.y * s.y * 0.5 - radius).max(0.005)])
            }
            _ => (0, [tiny(c.size.x * s.x), tiny(c.size.y * s.y)]),
        };
        // SAFETY: arrays have the lengths the shim reads.
        unsafe {
            let id = dumb2_body_create(
                self.world, kind.0 as i32, pos.to_array().as_ptr(), cs(angle).as_ptr(), vel.linear.to_array().as_ptr(), vel.angular,
                r.gravity_scale, r.linear_damping, r.angular_damping, r.lock_rotation as i32, r.bullet as i32, crate::user(e),
            );
            dumb2_shape(id, k, size.as_ptr(), (c.offset * scale).to_array().as_ptr(), c.density, c.friction, c.restitution, c.sensor as i32);
            self.bodies.insert(e, Body { id, kind, collider: c, body: rb, scale, pos, angle, vel });
        }
    }

    fn sync(&mut self, w: &mut World, dt: f32) {
        let gone: Vec<Entity> = self.bodies.keys().filter(|e| !w.has::<Collider2D>(**e)).copied().collect();
        gone.into_iter().for_each(|e| self.destroy(e));
        let items: Vec<_> = w.query::<(Entity, &Collider2D, Option<&RigidBody2D>, Option<&Velocity2D>, &Transform, Option<&Parent>)>().iter()
            .map(|(e, c, r, v, t, p)| {
                let (mut r, mut v) = (r.copied(), v.copied());
                // Moved over the network, so nothing here can push it.
                if w.has::<Remote>(e) {
                    v = None;
                    r = r.map(|r| RigidBody2D { kind: if r.kind == BodyKind::Dynamic { BodyKind::Kinematic } else { r.kind }, ..r });
                }
                (e, *c, r, v, p.is_none().then(|| t.affine()))
            })
            .collect();
        for (e, c, rb, vel, a) in items {
            let a = a.unwrap_or_else(|| world_affine(w, e));
            let (scale, angle, pos) = decompose(a);
            let Some(b) = self.bodies.get_mut(&e) else {
                self.create(w, e, c, rb, a);
                continue;
            };
            if b.collider != c || b.body != rb || !b.scale.abs_diff_eq(scale, 1e-4 * b.scale.abs().max_element().max(1.0)) {
                self.destroy(e);
                self.create(w, e, c, rb, a);
                continue;
            }
            let moved = !b.pos.abs_diff_eq(pos, 1e-4) || angle_diff(b.angle, angle) > 1e-3;
            // SAFETY: live body.
            unsafe {
                if moved {
                    let (p, r) = (pos.to_array(), cs(angle));
                    if b.kind == BodyKind::Kinematic {
                        dumb2_body_target(b.id, p.as_ptr(), r.as_ptr(), dt)
                    } else {
                        dumb2_body_teleport(b.id, p.as_ptr(), r.as_ptr())
                    }
                    (b.pos, b.angle) = (pos, angle);
                } else if b.kind == BodyKind::Kinematic && vel.is_none() {
                    dumb2_body_velocity(b.id, [0.0f32; 2].as_ptr(), 0.0);
                }
                if let Some(v) = vel.filter(|v| *v != b.vel) {
                    dumb2_body_velocity(b.id, v.linear.to_array().as_ptr(), v.angular);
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
            let n = unsafe { dumb2_moves(self.world, at, buf.as_mut_ptr(), buf.len() as i32) };
            for m in &buf[..n as usize] {
                let e = crate::entity(w, m.user);
                let Some(b) = self.bodies.get_mut(&e) else { continue };
                b.pos = m.pos.into();
                b.angle = m.cs[1].atan2(m.cs[0]);
                b.vel = Velocity2D { linear: m.lin.into(), angular: m.ang };
                if w.has::<Velocity2D>(e) {
                    w.insert(e, b.vel);
                }
                // Depth and scale are not physics' business.
                let (s, _, p) = world_affine(w, e).to_scale_rotation_translation();
                let rot = Quat::from_rotation_z(b.angle);
                set_world_affine(w, e, Affine3A::from_scale_rotation_translation(s, rot, b.pos.extend(p.z)));
            }
            if n < buf.len() as i32 {
                return;
            }
            at += n;
        }
    }
}

pub fn step(w: &mut World, cmds: &[(Entity, Push)]) {
    if w.resource::<Physics2D>().is_none() {
        if w.query::<&Collider2D>().count() == 0 {
            return;
        }
        w.insert_resource(Physics2D::new());
    }
    w.with_resource::<Physics2D, _>(|w, p| {
        let dt = w.dt();
        p.sync(w, dt);
        // SAFETY: live world and bodies.
        unsafe {
            for (e, c) in cmds {
                if let Some(b) = p.bodies.get(e) {
                    let (k, v) = push_parts(*c);
                    dumb2_body_push(b.id, k, v.to_array().as_ptr());
                }
            }
            dumb2_world_step(p.world, dt, SUBSTEPS);
        }
        p.write_back(w);
        push_contacts(w, |at, buf| unsafe { dumb2_contacts(p.world, at, buf.as_mut_ptr(), buf.len() as i32) as usize });
    });
}

pub fn raycast(w: &World, o: Vec2, r: Vec2) -> Option<RayHit> {
    let p = w.resource::<Physics2D>()?;
    let (mut out, mut user) = ([0f32; 5], 0);
    // SAFETY: out has the 5 floats the shim writes.
    (unsafe { dumb2_raycast(p.world, o.to_array().as_ptr(), r.to_array().as_ptr(), out.as_mut_ptr(), &mut user) } != 0).then(|| RayHit {
        entity: crate::entity(w, user),
        point: vec3(out[0], out[1], 0.0),
        normal: vec3(out[2], out[3], 0.0),
        fraction: out[4],
    })
}

pub fn set_gravity(w: &mut World, g: Vec2) {
    if w.resource::<Physics2D>().is_none() {
        w.insert_resource(Physics2D::new());
    }
    // SAFETY: live world.
    unsafe { dumb2_world_gravity(w.resource::<Physics2D>().unwrap().world, g.to_array().as_ptr()) }
}
