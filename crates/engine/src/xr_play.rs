//! XR at play time: hands follow the tracking, and `Grabbable`s can be picked up and thrown.

use crate::*;

/// World from tracking space: the `XrOrigin` entity, or failing that a spot under the main camera.
pub fn xr_origin(w: &World) -> Affine3A {
    if let Some((o, g)) = w.query::<(&XrOrigin, &GlobalTransform)>().iter().next() {
        return g.affine() * Affine3A::from_scale(Vec3::splat(o.scale.max(1e-3)));
    }
    let Some((_, g)) = w.query::<(&Camera, &GlobalTransform)>().iter().max_by_key(|(c, _)| c.priority) else {
        return Affine3A::IDENTITY;
    };
    let f = g.forward();
    Affine3A::from_rotation_translation(Quat::from_rotation_y(f32::atan2(-f.x, -f.z)), g.t - Vec3::Y * 1.6)
}

/// Whether to show the player's room now.
pub fn xr_passthrough(w: &World) -> bool {
    w.input().xr.can_passthrough && w.query::<&XrOrigin>().iter().next().is_some_and(|o| o.passthrough)
}

fn rigid(a: Affine3A) -> Affine3A {
    let (_, r, t) = a.to_scale_rotation_translation();
    Affine3A::from_rotation_translation(r, t)
}

/// Moves `XrHand` entities onto the tracked hands.
pub fn follow_hands(w: &mut World) {
    let xr = w.input().xr;
    if !xr.active {
        return;
    }
    let origin = xr_origin(w);
    let hands: Vec<(Entity, Hand)> = w.query::<(Entity, &XrHand)>().iter().map(|(e, h)| (e, h.hand)).collect();
    for (e, h) in hands {
        let s = &xr.hands[(h == Hand::Right) as usize];
        if s.active() {
            let scale = world_affine(w, e).to_scale_rotation_translation().0;
            set_world_affine(w, e, rigid(origin * s.grip.affine()) * Affine3A::from_scale(scale));
        }
    }
}

#[derive(Default)]
struct Held {
    /// (entity, entity relative to hand) per hand.
    hands: [Option<(Entity, Affine3A)>; 2],
    was: [bool; 2],
}

/// How close a hand must be to something to grab it, beyond the object's own size, in metres.
const REACH: f32 = 0.08;

/// Grabbing works the same for controllers (squeeze or trigger), pinches and fists. Bodies are
/// pulled along by velocity, so they still collide, and keep that velocity when let go.
pub fn grab(w: &mut World) {
    if !w.input().xr.active {
        return;
    }
    w.resource_or_default::<Held>();
    w.with_resource::<Held, _>(|w, held| {
        let (xr, origin, dt) = (w.input().xr, xr_origin(w), w.dt().max(1e-3));
        for i in 0..2 {
            let h = &xr.hands[i];
            // Hysteresis: tracking noise must not drop things.
            let limit = if held.was[i] { 0.35 } else { 0.7 };
            let closed = h.active() && h.grab.max(h.select) > limit;
            let hand = rigid(origin * h.grip.affine());
            let pos: Vec3 = hand.translation.into();
            if closed && !held.was[i] {
                let near = w
                    .query::<(Entity, &GlobalTransform, Option<&Collider>)>()
                    .with::<Grabbable>()
                    .iter()
                    .map(|(e, g, c)| {
                        if let Some(p) = w.get::<UiPlace>(e) {
                            // Pinching is for what is on the canvas.
                            let at = p.affine(w).inverse().transform_point3(pos);
                            let off = at - at.clamp(-p.size.extend(0.0) * 0.5, p.size.extend(0.0) * 0.5);
                            return (e, if h.grab > limit { p.affine(w).transform_vector3(off).length() } else { f32::MAX });
                        }
                        let r = c.map_or(Vec3::ONE, |c| c.size) * vec3(g.x.length(), g.y.length(), g.z.length()) * 0.5;
                        (e, g.t.distance(pos) - r.min_element())
                    })
                    .filter(|(_, d)| *d < REACH)
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((e, _)) = near {
                    // Taking something from the other hand releases it there.
                    held.hands.iter_mut().filter(|o| o.is_some_and(|o| o.0 == e)).for_each(|o| *o = None);
                    held.hands[i] = Some((e, hand.inverse() * world_affine(w, e)));
                    if w.has::<RigidBody>(e) && !w.has::<Velocity>(e) {
                        w.insert(e, Velocity::default());
                    }
                }
            }
            held.was[i] = closed;
            let Some((e, offset)) = held.hands[i].filter(|h| w.contains(h.0)) else {
                held.hands[i] = None;
                continue;
            };
            if !closed {
                let k = w.get::<Grabbable>(e).map_or(1.0, |g| g.throw_scale);
                if let Some(v) = w.get_mut::<Velocity>(e) {
                    v.linear *= k;
                }
                held.hands[i] = None;
                continue;
            }
            let target = hand * offset;
            if w.get::<RigidBody>(e).is_some_and(|b| b.kind == BodyKind::Dynamic) && w.resource::<PhysicsApi>().is_some() {
                let (_, r0, p0) = world_affine(w, e).to_scale_rotation_translation();
                let (_, r1, p1) = target.to_scale_rotation_translation();
                let d = r1 * r0.inverse();
                let (axis, angle) = (if d.w < 0.0 { -d } else { d }).to_axis_angle();
                // Slightly soft, or stiff contacts would jitter.
                let k = 0.8 / dt;
                w.insert(e, Velocity { linear: ((p1 - p0) * k).clamp_length_max(30.0), angular: axis * (angle * k).min(40.0) });
            } else {
                set_world_affine(w, e, target);
            }
        }
    });
}
