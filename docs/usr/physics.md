# Physics

Let things fall, bounce and collide, with Box3D in 3D and Box2D in 2D.

## Bodies and colliders

A `Collider` gives an entity a solid shape. On its own it does not move, like a wall or a floor. Add a `RigidBody` on the same entity and it is simulated.

| Kind of body | Behaviour |
| --- | --- |
| `Dynamic` | Falls, is pushed, collides |
| `Kinematic` | Moves only as you tell it to, and pushes dynamic bodies |
| `Static` | Never moves |

| Shape | `size` means |
| --- | --- |
| `Box` | Width, height and depth |
| `Sphere` | x is the diameter |
| `Capsule` | x is the diameter, y the full height |
| `Hull` | The outline of a mesh without its dents, times `size` |
| `Mesh` | The exact mesh. Only for things that do not move |

Sizes are multiplied by the scale of the `Transform`. `density` is in kilograms per cubic metre, and water has 1000. That makes a cube of one metre weigh a ton, so forces need to be large as well.

`RigidBody2D` and `Collider2D` work the same way on the XY plane, with the shapes `Box`, `Circle` and `Capsule`. 2D and 3D can be used in the same scene, but do not touch each other.

## Forces

```rust
use dumb_engine::*;

fn kick(w: &mut World, ball: Entity) {
    w.push(ball, Push::Impulse(vec3(0.0, 300.0, -900.0))); // a single kick
    w.push(ball, Push::Force(vec3(50.0, 0.0, 0.0))); // for this moment; repeat it to keep pushing
    w.set_gravity(vec3(0.0, -1.62, 0.0)); // the moon
}
```

To set the speed directly, add a `Velocity` component and write to it. Physics also writes to it, so it tells you how fast something goes.

## Collisions

```rust
use dumb_engine::*;

fn listen(w: &mut World) {
    let hits = w.resource::<Collisions>().map_or(vec![], |c| c.began.clone());
    for c in hits {
        println!("{:?} touches {:?}", c.a, c.b);
    }
}
```

A [behavior](rust.md#a-first-behavior) has `collision_enter(other)` and `collision_exit(other)` for this. `began` and `ended` hold what happened in this frame. Turn on `sensor` for shapes that report touches without being solid, for example for doors and pickups. Circuits use `event.collision`.

## Rays

`w.raycast(origin, ray)` finds the first thing in a direction. The length of `ray` is how far it looks. It returns the entity, the point, the direction of the surface, and how far along the ray it was, from 0 to 1. `raycast2d` does the same in 2D.

## Steps

Physics moves in fixed steps, 60 per second unless the [export](exporting.md) sets another `tick_rate`. Put code that applies forces every step into `Stage::FixedUpdate`, so that the result does not depend on the frame rate.

If small, fast things go through others, turn on `bullet`. They already never go through anything that is static.

> Note: Joints and wheels of Box3D and Box2D are not available as components yet.
