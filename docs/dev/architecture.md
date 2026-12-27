# Architecture

What each crate does, and what happens in a frame.

## Crates

They build on each other from top to bottom; nothing refers upwards.

| Crate | What it does |
| --- | --- |
| [dumb_ecs](../../crates/ecs) | Entities, components, queries, snapshots, systems |
| [dumb_engine](../../crates/engine) | What games see: components, input, scenes, translations, the C API. No operating system and no graphics card |
| [dumb_circuits](../../crates/circuits) | Visual scripting: files, compiler, virtual machine |
| [dumb_physics](../../crates/physics) | Box3D and Box2D |
| [dumb_net](../../crates/net) | Multiplayer |
| [dumb_render](../../crates/render) | wgpu renderer, meshes, vector images, text |
| [dumb_xr](../../crates/xr) | OpenXR |
| [dumb_runtime](../../crates/runtime) | Windows, main loop, asset files, loading game code |
| [dumb_export](../../crates/export) | Projects, presets, building games |
| [dumb_editor](../../crates/editor) | The `dumb` program |
| [dumb_deps](../../crates/deps), [dumb_syntax](../../crates/syntax), [dumb_docs](../../crates/docs) | Downloads, highlighting, this website |

Game code only depends on `dumb_engine`. This is what makes rebuilding it fast: neither the renderer nor physics are linked into it. Where a game needs them, for example for a raycast, the engine keeps a function table (`PhysicsApi`) that the runtime fills in.

## A frame

1. The window or the headset writes to `Input`.
2. `PreUpdate`: network data comes in, scenes change, placed scenes get their contents, hands follow tracking.
3. `FixedUpdate`, zero or more times: game systems, then physics.
4. `Update`: circuits, sprite animation, game systems.
5. `PostUpdate`: global transforms, then what the network sends.
6. The renderer reads the world. It never writes to it.

[GameLoop](../../crates/runtime/src/game.rs) does this for exported games and the editor alike. In edit mode only the few systems added with `add_always` run, such as the one for transforms.

Systems run one after another. What uses all cores is inside: `par_for_each` and Box3D's solver. That avoids having to declare what every system touches, and for the sizes of games this engine aims at, the work inside systems is what matters.

## Component data

Every component is plain data with a table of its fields, made by the `component!` macro. Scene files, the inspector, undo, circuits, multiplayer and Swift all work with that table, so none of them has code for particular components. When you add a component to the engine, all of them know it.

## Text

Components hold a `Str`, an index into the world's table of texts. The table only grows. That is a deliberate limit: do not intern a new text every frame, such as a formatted time, in a game that runs for days.
