//! Keeps Box3D and Box2D worlds in sync with components.
//!
//! Bodies are created lazily from `Collider`/`RigidBody` components on the first step and rebuilt
//! when those components change. The worlds are a resource, so stopping play mode simply drops them.
//!
//! userData is an entity's bits, so pointers must be 64-bit; all supported targets are.

#[cfg(not(target_pointer_width = "64"))]
compile_error!("dumb_physics needs a 64-bit target");

use dumb_engine::*;

#[cfg(feature = "box2d")]
mod dim2;
#[cfg(feature = "box3d")]
mod dim3;

const SUBSTEPS: i32 = 4;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawContact {
    a: u64,
    b: u64,
    begin: i32,
    sensor: i32,
}

/// Loads collision geometry: triangle vertices and indices for a mesh asset.
pub struct CollisionMeshes(pub Box<dyn FnMut(&World, &str) -> Option<(Vec<Vec3>, Vec<u32>)> + Send>);

fn push_contacts(w: &mut World, mut fetch: impl FnMut(i32, &mut [RawContact]) -> usize) {
    let mut buf = [RawContact::default(); 256];
    let mut at = 0;
    loop {
        let n = fetch(at, &mut buf);
        let out = w.resource_or_default::<Collisions>();
        for c in &buf[..n] {
            // Shapes destroyed since the step report as invalid.
            if c.a != u64::MAX && c.b != u64::MAX {
                let v = Collision { a: Entity::from_bits(c.a), b: Entity::from_bits(c.b), sensor: c.sensor != 0 };
                if c.begin != 0 { out.began.push(v) } else { out.ended.push(v) }
            }
        }
        if n < buf.len() {
            return;
        }
        at += n as i32;
    }
}

/// Box2D and Box3D keep their worlds in global tables without locking, so creating or destroying two
/// worlds at once (as parallel tests do) would corrupt them. Everything else is per world.
static WORLDS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Adds the physics systems and API to an app.
pub fn install(app: &mut App) {
    app.world.insert_resource(PhysicsApi { raycast, raycast2d, set_gravity });
    app.add_system(Stage::FixedUpdate, "physics", step);
}

/// Drops all bodies; they are rebuilt from components on the next step.
pub fn reset(w: &mut World) {
    #[cfg(feature = "box3d")]
    w.remove_resource::<dim3::Physics3D>();
    #[cfg(feature = "box2d")]
    w.remove_resource::<dim2::Physics2D>();
}

fn step(w: &mut World) {
    // For those that were made since the last frame.
    update_models(w);
    // Bodies are placed in world space, so global transforms must be current.
    let cmds = std::mem::take(&mut w.resource_or_default::<PhysicsCommands>().0);
    #[cfg(feature = "box3d")]
    dim3::step(w, &cmds);
    #[cfg(feature = "box2d")]
    dim2::step(w, &cmds);
    let _ = cmds;
}

fn raycast(_w: &World, _o: Vec3, _r: Vec3) -> Option<RayHit> {
    #[cfg(feature = "box3d")]
    return dim3::raycast(_w, _o, _r);
    #[cfg(not(feature = "box3d"))]
    None
}
fn raycast2d(_w: &World, _o: Vec2, _r: Vec2) -> Option<RayHit> {
    #[cfg(feature = "box2d")]
    return dim2::raycast(_w, _o, _r);
    #[cfg(not(feature = "box2d"))]
    None
}
fn set_gravity(_w: &mut World, _g: Vec3) {
    #[cfg(feature = "box3d")]
    dim3::set_gravity(_w, _g);
    #[cfg(feature = "box2d")]
    dim2::set_gravity(_w, _g.truncate());
}

fn push_parts(p: Push) -> (i32, Vec3) {
    match p {
        Push::Force(v) => (0, v),
        Push::Impulse(v) => (1, v),
        Push::Torque(v) => (2, v),
        Push::AngularImpulse(v) => (3, v),
    }
}
