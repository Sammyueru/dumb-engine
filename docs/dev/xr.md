# XR

OpenXR on Vulkan, and one description for all kinds of hands.

## Starting

OpenXR wants to create the Vulkan device itself. [openxr_vulkan.rs](../../crates/xr/src/openxr_vulkan.rs) does that through `XR_KHR_vulkan_enable2`, and hands the device and the headset's images to wgpu. The normal renderer then draws into them.

A frame waits for the headset (`begin`), updates the game with the predicted poses, draws both eyes, and submits (`end`). The loader is opened at runtime, so a game with XR also starts where there is none, and opens a window.

On Linux the loader is looked for next to the program, then in the system's library path. On ARM64 the last place is `/opt/steamvr/bin/linuxarm64`, since the Steam Frame has a loader only as part of SteamVR.

## Passthrough

This is OpenXR's own `ALPHA_BLEND` environment blend mode, which SteamVR has on the Steam Frame. There is no code for `XR_FB_passthrough`, which the Steam Frame lacks. `Xr::end` picks the mode for each frame, so it can change at any time. Otherwise it uses `OPAQUE`, even if the runtime lists another one first.

The room shows where the picture's alpha is 0. The renderer clears to `CameraView::background` multiplied by its alpha, and its blending leaves colours multiplied in the same way, so the layer does not have the flag for unpremultiplied alpha. Opaque meshes always write an alpha of 1, whatever their texture says.

## Hands

`XrHandState` has the same fields for everything. Controllers fill them from OpenXR actions. Bare hands and gloves come as 26 joints, or through the hand interaction extension where a runtime has it, and `from_joints` works out how far a hand is pinched or closed. Code for games and the editor only looks at the result.

The Steam Frame's controllers have their own profile behind `XR_VALVE_frame_controller_interaction`. Without it they pretend to be Touch controllers, with poses that do not quite fit. Its runtime also makes up joints for hands that hold a controller. `source` says what is real: only with `Hands` are the joints used for poking and drawing.

Pinching and grabbing have two thresholds, one to begin and a lower one to end. Tracking is never quite still, and with one threshold things would drop from your hand.

## The editor in XR

[xr_mode.rs](../../crates/editor/src/xr_mode.rs) has three parts. `Hands` takes poses and changes the scene. It knows nothing of OpenXR or graphics, so tests can drive it with made-up hands. `Stage` adds the interfaces and draws them. `Session` connects that to the headset. `dumb shot --headset` uses a `Stage` without one.

There are three flat surfaces to point at, touch and grab, each with its own egui context and texture:

| Surface | What it shows | When you move |
| --- | --- | --- |
| `PANEL` | The usual interface | Comes along |
| `BOARD` | The open circuit. Transparent, so it lies over the scene | Stays in the scene |
| `KEYS` | [The keyboard](../../crates/editor/src/xr_keyboard.rs), while a text has the focus | Comes along |

The board and the keyboard get their textures when they are first needed. They are drawn again when something points at them, and otherwise twice a second.

The keyboard is our own, since OpenXR has no way to ask SteamVR for the system's. It puts the usual egui events into the interface that has the focus.

A pointer in the air is not a mouse, so a few things help it:

- `Steady` smooths the aim when the hand is slow, and holds it still while the trigger closes, since pulling it turns the hand a little.
- The trigger and the grip are separate. Fingers that rest on the grip do not get in the way of a click.
- Only one hand has egui's pointer. The other gets it by pressing.
- What was selected starts to move only after the hand clearly does.
- `comfort` lets clicks in egui land a bit beside a button and move a bit while pressed.

Text on a surface gets blurry easily, since it is resampled on its way to the eye. So the textures have about one and a half times the pixels that a headset shows of them, and `panel_fs` takes four samples for each. egui multiplies colours by alpha in sRGB, which `panel_fs` undoes before blending.

The handles in [xr_gizmo.rs](../../crates/editor/src/xr_gizmo.rs) always slide along a line. For turning this is the tangent of the ring, which also works when the ring is seen from its edge.

Two hands in empty space move, turn and scale the user, not the world: `two_point` finds the change that keeps both hands at the places they hold.
