# Dumb Engine

Cross-platform 3D/2D/XR game engine and editor in Rust. CC0 or MIT, as the user prefers. Games are written in Rust, Swift or circuits (visual scripting).

## Commands

```sh
cargo run -p dumb_editor -- examples/playground         # the editor (binary: dumb)
cargo run -p dumb_editor -- build examples/playground   # build and check a project without a window
cargo run -p dumb_editor -- shot examples/playground /tmp/a.png --select Pickup   # picture of the editor; look at it after UI changes
cargo test -p dumb_net                                  # one crate; without -p, everything
cargo run -p dumb_docs                                  # docs website to dist/docs; also checks links
```

- Building the editor bakes in `docs/`; a broken link there fails the build. `--no-default-features` skips it.
- Debug editors use this repository for games. Release ones use the sources baked in by `crates/export/build.rs` (`PARTS`): add new crates that games need there.
- `third_party/` is downloaded by build scripts from `crates/deps/deps.lock`. Never edit or commit it.
- `DUMB_FRAMES=100` makes windows close by themselves.

## Where things are

`crates/`: `ecs` (storage, queries), `macros` (`behavior!`) < `engine` (game API, components, scenes, translations, C API) < `circuits`, `physics`, `net`, `render`, `xr` < `runtime` (loop, assets, module loading) < `export` (projects, presets, packaging) < `editor`. Also `deps`, `syntax`, `docs`. `sdk/swift` mirrors `crates/engine/src/capi.rs`. Details: `docs/dev/architecture.md`.

## Rules

- Priorities: memory, then speed, then size. Prefer less code, and avoid new dependencies.
- `dumb_engine` must not depend on the renderer, physics or network: game code links it, and that is what keeps rebuilds fast. Hand functions over in a table, as with `PhysicsApi`.
- Components are plain data made with `component!`, or `behavior!` when they have functions. Never write code per component type in the editor, scenes, circuits or network; use the field tables.
- Scene changes in the editor go through `Editor::change`, so they can be undone. No waiting on the UI thread.
- Everything from the network is hostile: no panics, no unbounded memory, no NaN.
- `unsafe` needs a comment that says why it is right.
- Every text in the editor goes through `t`, `tf` or `tn`, and needs a line in each file of `crates/editor/lang`. Component, field and chip names stay English.
- UI shapes come from `theme.rs` (squircles, palette). Check light and dark.
- Plain characters in code, UI and docs: hyphens, `...`, straight quotes, `->`. No em dashes, curly quotes or ellipsis characters. Letters of real languages are fine.
- When behaviour changes, update `docs/usr` or `docs/dev`. New chips go in `docs/usr/chips.md`, new export settings in `docs/usr/exporting.md`.
- C API changes: append to the table, raise `VERSION`, and update `dumb_engine.h` and `DumbEngine.swift`.
- Network format changes: raise `PROTOCOL` in `crates/net/src/session.rs`.
- Do not claim that Windows, macOS, iOS or devices work unless someone tried them.
