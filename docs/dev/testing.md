# Testing

What is tested, how to run it, and what needs a person.

```sh
cargo test                   # everything
cargo test -p dumb_net       # one crate
cargo run -p dumb_editor -- build examples/playground
```

No test needs a window, a headset or a network connection beyond the machine itself. The renderer's tests need a Vulkan driver, for which a software one such as lavapipe is enough.

| Where | What |
| --- | --- |
| `crates/ecs/tests` | Storage, queries, snapshots, changing layouts |
| `crates/engine/tests` | Scenes there and back, placed scenes and what is changed in them, transforms, input, behaviors, layout and input of user interfaces, the notation of models and who shares a mesh |
| `crates/circuits/tests` | Whole circuits, run on a world, and the models they describe. Also that every chip is in the reference |
| `crates/physics/tests` | Falling, rays, sensors, hulls |
| `crates/net/tests` | Real connections on this machine, with lost and garbage packets, wrong certificates and players who cheat |
| `crates/render/tests` | Pictures: draws scenes and looks at pixels |
| `crates/render/src` | Meshes made in code: that they are closed, face outwards and have the right volume, and which bones their points follow |
| `crates/editor/src` | The editor without its window: undo, play mode, building, XR gestures from made-up hands, translations, git in temporary repositories, and conversations with a made-up language server |
| `crates/docs/src` | That this documentation has no broken links |

## Headsets without a headset

Monado has a simulated headset, which is enough to see that a session starts and draws:

```sh
XR_RUNTIME_JSON=/path/to/openxr_monado-dev.json XRT_COMPOSITOR_NULL=1 XRT_COMPOSITOR_NULL_FPS=90 SIMULATED_ENABLE=1 dumb run my-game --xr
```

Gestures are tested in [xr_mode.rs](../../crates/editor/src/xr_mode.rs) with hands made from numbers. How it feels takes a real one.

## Not covered

- Windows, macOS and iOS have not been run. The code for them has to be tried by someone who has the machines.
- The [editor for Android](exporting.md#the-editor-for-android) was started as a window in Lepton, the Android of SteamOS: touch, typing, playing, new projects and changing between them. It has not been started on a phone or a Quest, nor in XR. Exported games have not been started on Android at all.
- Real keyboards in XR on the Steam Frame: reading the devices was tried with a made-up one, and the rest is tested without a headset.
- OpenGL ES, which needs `gles = true`, has not been tried with vector images.
