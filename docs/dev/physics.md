# Physics Integration

How Box3D and Box2D are kept in step with components.

Both are C libraries by Erin Catto. They are compiled by [build.rs](../../crates/physics/build.rs) together with a thin layer each, [shim3d.c](../../crates/physics/src/shim3d.c) and [shim2d.c](../../crates/physics/src/shim2d.c). The layer passes plain numbers and arrays, so Rust does not have to repeat the libraries' structs, which change between versions.

## A step

1. Entities whose body or collider is new or changed get a new body. Those that are gone lose theirs.
2. Transforms and velocities that game code wrote are passed on.
3. Forces from `PhysicsCommands` are applied.
4. The library steps, with 4 substeps. Box3D uses up to 4 threads.
5. Bodies that moved write back to `Transform` and `Velocity`. Sleeping ones cost nothing.
6. Touches are added to `Collisions`.

To tell its own writes from those of the game, physics remembers what it wrote last.

Bodies are never saved. They can always be made from the components, so stopping the game or undoing something only has to drop them.

Entities with `Remote`, which another machine simulates, become kinematic. They push others, but are not pushed.

## Only one copy

Game code is a library of its own while developing. If it linked Box3D as well, there would be two copies with separate worlds. That is why games call physics through the `PhysicsApi` table, and why `dumb_engine` does not depend on this crate.

Both libraries keep their worlds in a global table without locks. Creating and destroying worlds is guarded by a mutex, which matters for tests that run side by side.
