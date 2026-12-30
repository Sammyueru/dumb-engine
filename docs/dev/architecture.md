# Architecture

What each crate does, and what happens in a frame.

## Crates

They build on each other from top to bottom; nothing refers upwards.

| Crate | What it does |
| --- | --- |
| [dumb_ecs](../../crates/ecs) | Entities, components, queries, snapshots, systems |
| [dumb_engine](../../crates/engine) | What games see: components, input, scenes, translations, the C API. No operating system and no graphics card |
| [dumb_macros](../../crates/macros) | The `behavior!` macro, used through dumb_engine |
| [dumb_circuits](../../crates/circuits) | Visual scripting: files, compiler, virtual machine |
| [dumb_physics](../../crates/physics) | Box3D and Box2D |
| [dumb_net](../../crates/net) | Multiplayer |
| [dumb_render](../../crates/render) | wgpu renderer, meshes, vector images, text |
| [dumb_xr](../../crates/xr) | OpenXR |
| [dumb_runtime](../../crates/runtime) | Windows, main loop, asset files, loading game code |
| [dumb_export](../../crates/export) | Projects, presets, building games |
| [dumb_editor](../../crates/editor) | The `dumb` program, and the same as an app for Android |
| [dumb_deps](../../crates/deps), [dumb_syntax](../../crates/syntax), [dumb_docs](../../crates/docs) | Downloads, highlighting, this website |

Game code only depends on `dumb_engine`. This is what makes rebuilding it fast: neither the renderer nor physics are linked into it. Where a game needs them, for example for a raycast, the engine keeps a function table (`PhysicsApi`) that the runtime fills in.

## A frame

1. The window or the headset writes to `Input`.
2. `PreUpdate`: the user interface takes its input, network data comes in, scenes change, placed scenes get their contents, hands follow tracking.
3. `FixedUpdate`, zero or more times: game systems, then physics.
4. `Update`: circuits, sprite animation, game systems.
5. `PostUpdate`: global transforms, the layout of user interfaces, then what the network sends.
6. The renderer reads the world. It never writes to it.

[GameLoop](../../crates/runtime/src/game.rs) does this for exported games and the editor alike. In edit mode only the few systems added with `add_always` run, such as the one for transforms.

Systems run one after another. What uses all cores is inside: `par_for_each` and Box3D's solver. That avoids having to declare what every system touches, and for the sizes of games this engine aims at, the work inside systems is what matters.

## Component data

Every component is plain data with a table of its fields, made by the `component!` macro. Scene files, the inspector, undo, circuits, multiplayer and Swift all work with that table, so none of them has code for particular components. When you add a component to the engine, all of them know it.

## Behaviors

`behavior!` makes a component with `component!`, and a list of its functions (`Behavior::HOOKS`). `App::add_behavior` adds one ordinary system for each of them, so there is no second kind of game code: [behavior.rs](../../crates/engine/src/behavior.rs) is all there is. The functions get a `This`, with a copy of the component and the transform. Only what changed is written back, so that change tracking keeps working. `World::visit` does the [walking](ecs.md#visiting).

The `_fast` functions are different: their parameters become the types of a query, and the function is built into its loop. They have references into the chunks, and that is why they cannot have the world: with it they could move or remove what they refer to.

That `start` has run is in a transient component, `Name::Started`. Stopping the game therefore undoes it, and a hot reload does not run it again. What a behavior `requires` is added in that same moment, by `add_component`, which the editor uses too. A behavior with either of them takes two of the 512 types of components.

It is a procedural macro, because `macro_rules!` cannot make a `self` that the bodies can see. It has no dependencies.

## Models in code

A `body` of a behavior returns a `Solid`: a description, not triangles. The macro turns the list of parts into calls ([parts.rs](../../crates/macros/src/parts.rs)). `Hook::Body` is not a system, but goes into the resource `Models` ([model.rs](../../crates/engine/src/model.rs)). Swift [does the same](swift.md#models) through the C API. [Circuits](circuits.md#models) hand over finished descriptions instead, because what they make does not depend on one component alone. How it becomes a mesh is in [Rendering](rendering.md#models-in-code).

## User interfaces

[ui.rs](../../crates/engine/src/ui.rs) has all of it except for drawing. `layout_ui` runs in edit mode as well, and gives every visible box a transient `UiPlace`: its canvas, its rectangle there, what of it can be seen, its order, and who has its theme. Drawing, picking and input only look at that, so boxes need no `Transform`. `world_affine` knows about it, which is why gizmos work on boxes.

`ui_input` runs only while playing, with the layout of the frame before, which is the one that the player saw. The mouse, a touch, the ray of a hand and a fingertip all become a point on a canvas first; from there on they are the same. What happened is in the resource `Ui`, and hooks and circuits read it from there. It takes the keys out of `Input` while a text field has them, so games do not have to check.

Boxes are measured from the outside in: nothing gets its size from its contents. That needs one pass, and no fonts in `dumb_engine`.

## Text

Components hold a `Str`, an index into the world's table of texts. The table only grows. That is a deliberate limit: do not intern a new text every frame, such as a formatted time, in a game that runs for days.
