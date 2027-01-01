# XR

OpenXR on Vulkan, and one description for all kinds of hands.

## Starting

OpenXR wants to create the Vulkan device itself. [openxr_vulkan.rs](../../crates/xr/src/openxr_vulkan.rs) does that through `XR_KHR_vulkan_enable2`, and hands the device and the headset's images to wgpu. The normal renderer then draws into them.

A frame waits for the headset (`begin`), updates the game with the predicted poses, draws both eyes, waits until the graphics card is done, and submits (`end`). The loader is opened at runtime, so a game with XR also starts where there is none, and opens a window.

On Linux the loader is looked for next to the program, then in the system's library path. On ARM64 the last place is `/opt/steamvr/bin/linuxarm64`, since the Steam Frame has a loader only as part of SteamVR.

## WebXR

[webxr.rs](../../crates/xr/src/webxr.rs) has the same `Xr`, `Frame` and `Status` as the OpenXR session, so the player's code for a frame is the same. What is JavaScript anyway is in the page that [web.rs](../../crates/export/src/web.rs) writes: it starts the session when the player presses its button, makes the layer, and asks for frames. For each frame it fills an array with the poses, the projections, the viewports and the hands, and calls `dumb_xr_frame`. That calls the player, which calls `begin`, `targets` and `end` as usual. The layouts of that array are in both files, and must stay the same. This needs none of web-sys's unstable WebXR bindings, and little code in the WebAssembly.

With WebGPU, the layer comes from `XRGPUBinding`, as an array with one layer per eye, and wgpu wraps its textures (`create_texture_from_webgpu_handle`). The device must come from an adapter asked for with `xrCompatible`, which wgpu does not know, so the page adds it to `requestAdapter` before the game starts.

Most browsers in headsets have no `XRGPUBinding` yet, so the page loads the build with WebGL 2 there. It draws each eye into a texture of its own and copies them into the `XRWebGLLayer`'s framebuffer with wgpu's GL context, where both eyes are side by side. The copy encodes sRGB itself, since the layer has no sRGB encoding, and turns the image upside down, since GL counts rows from the bottom.

The session uses the renderer of the window. It takes it when the session starts, and gives it back when the session ends, and the game goes on in the window. Sessions are `immersive-ar` where the headset has that, so that passthrough works, and `immersive-vr` elsewhere. `Sharpness` is not used: browsers choose the size.

## Handing over images

`Xr::end` waits for the graphics card before it releases the image. OpenXR does not ask for this, but developers of other programs [found](https://github.com/Nobbie248/PrimedGun/pull/41) that SteamVR on the Steam Frame shows an image the moment it is released, finished or not. Then parts of it, mostly in the right eye, which is drawn last, are still an older picture, and everything looks double.

So the processor and the graphics card take turns, and both have to fit into one frame. If that gets too slow, a thread could wait, release and end the frame instead.

## Sharpness

On the Steam Frame, SteamVR is reported to recommend 1728 pixels per eye, for displays of 2160. At that size everything is a bit soft. Drawing more at a fixed size makes frames late in heavy scenes, and then SteamVR shows an old picture again, moved to fit the head. That is what looks blurry or double in motion.

`Sharpness` in [lib.rs](../../crates/xr/src/lib.rs) picks a size for each frame, from 0.8 to 1.25 times the recommended one. The images have the largest size, and a frame draws to a part of them (`Target::area`) and tells the runtime which. So a change costs nothing. It looks at the time between the runtime's display times to see missed frames, and at the renderer's `gpu_time`, from timestamps, compared to what the processor leaves of the frame. Without timestamps it tries, and waits longer after each time it failed. It does not make things smaller when the graphics card has time left and the processor is late, since that would not help.

Set `DUMB_XR_STATS=1` to print the size, the time the processor and the graphics card need and the number of late frames every two seconds.

Other things that keep frames on time:

- The editor's window on the desktop is only drawn when something happens to it. While a game played it used to be drawn all the time, waiting for the screen.
- The panel is only drawn often while it is used or something on it moves.
- `Xr::targets` waits for an image of the headset right before drawing, not before the game's update.
- Games advance by `Frame::dt`, the time between two pictures in the headset. The time between two calls shakes, and then so does everything that moves.

## Passthrough

This is OpenXR's own `ALPHA_BLEND` environment blend mode, which SteamVR has on the Steam Frame. There is no code for `XR_FB_passthrough`, which the Steam Frame lacks. `Xr::end` picks the mode for each frame, so it can change at any time. Otherwise it uses `OPAQUE`, even if the runtime lists another one first.

The room shows where the picture's alpha is 0. The renderer clears to `CameraView::background` multiplied by its alpha, and its blending leaves colours multiplied in the same way, so the layer does not have the flag for unpremultiplied alpha. Opaque meshes always write an alpha of 1, whatever their texture says.

## Hands

`XrHandState` has the same fields for everything. Controllers fill them from OpenXR actions. Bare hands and gloves come as 26 joints, or through the hand interaction extension where a runtime has it, and `from_joints` works out how far a hand is pinched or closed. Code for games and the editor only looks at the result.

The Steam Frame's controllers have their own profile behind `XR_VALVE_frame_controller_interaction`. Without it they pretend to be Touch controllers, with poses that do not quite fit. Its runtime also makes up joints for hands that hold a controller. `source` says what is real: only with `Hands` are the joints used for poking and drawing.

Pinching and grabbing have two thresholds, one to begin and a lower one to end. Tracking is never quite still, and with one threshold things would drop from your hand.

## The editor in XR

[xr_mode.rs](../../crates/editor/src/xr_mode.rs) has three parts. `Hands` takes poses and changes the scene. It knows nothing of OpenXR or graphics, so tests can drive it with made-up hands. `Stage` adds the interfaces and draws them. `Session` connects that to the headset. `dumb shot --headset` uses a `Stage` without one.

There are four flat surfaces to point at, touch and grab, each with its own egui context and texture:

| Surface | What it shows | When you move |
| --- | --- | --- |
| `PANEL` | The usual interface | Comes along |
| `BOARD` | The open circuit. Transparent, so it lies over the scene | Stays in the scene |
| `KEYS` | [The keyboard](../../crates/editor/src/xr_keyboard.rs), while a text has the focus | Comes along |
| `MENU` | The menu of something in the scene, until something is pressed | Stays in the scene |

All but the panel get their textures when they are first needed. They are drawn again when something points at them, and otherwise twice a second.

The keyboard is our own, since OpenXR has no way to ask SteamVR for the system's. It puts the usual egui events into the interface that has the focus.

## Real keyboards

OpenXR knows nothing of keyboards. On a desktop, the editor's window gets the keys and hands them to the `Stage`. On Android, the activity gets them.

On the Steam Frame, gamescope gives keys to the window that has the focus, and what runs in XR has none. So [keyboard.rs](../../crates/runtime/src/keyboard.rs) reads the devices in `/dev/input` itself. It does so only in a gamescope session, and drops everything unless the OpenXR session is `focused`, so that nobody's keys arrive in a program they do not see. SteamOS lets the user of the headset read those files. libxkbcommon turns keys into text, and is opened at runtime.

`Keyboards::read` gives `KeyPress`es for `Input` in games, and for `Typist` ([keys.rs](../../crates/editor/src/keys.rs)) in the editor. Devices are opened on threads, because that can take long for those that sleep.

A pointer in the air is not a mouse, so a few things help it:

- `Steady` smooths the aim when the hand is slow, and holds it still while the trigger closes, since pulling it turns the hand a little.
- The trigger and the grip are separate. Fingers that rest on the grip do not get in the way of a click.
- Only one hand has egui's pointer. The other gets it by pressing.
- What was selected starts to move only after the hand clearly does.
- Pressing a stick is egui's right button. It holds the aim still like the trigger does, and does not scroll.
- Bare hands are touches for egui, which has menus for those that are held still. That begins when it is too late for a click, so `hold_still` allows less time for clicks than controllers have.
- `comfort` lets clicks in egui land a bit beside a button and move a bit while pressed.

A file that is dragged leaves the panel's interface when the beam does. `Stage` tells `Hands` that there is one, `Hands` says where in the scene it was let go, and `Stage` takes it from egui before the panel hears of the release.

Text on a surface gets blurry easily, since it is resampled on its way to the eye. So the textures have about one and a half times the pixels that a headset shows of them, and `panel_fs` takes four samples for each. egui multiplies colours by alpha in sRGB, which `panel_fs` undoes before blending.

The handles in [xr_gizmo.rs](../../crates/editor/src/xr_gizmo.rs) always slide along a line. For turning this is the tangent of the ring, which also works when the ring is seen from its edge.

Two hands in empty space move, turn and scale the user, not the world: `two_point` finds the change that keeps both hands at the places they hold.
