# XR

OpenXR on Vulkan, and one description for all kinds of hands.

## Starting

OpenXR wants to create the Vulkan device itself. [openxr_vulkan.rs](../../crates/xr/src/openxr_vulkan.rs) does that through `XR_KHR_vulkan_enable2`, and hands the device and the headset's images to wgpu. The normal renderer then draws into them.

A frame waits for the headset (`begin`), updates the game with the predicted poses, draws both eyes, and submits (`end`). The loader is opened at runtime, so a game with XR also starts where there is none, and opens a window.

On Linux the loader is looked for next to the program, then in the system's library path. On ARM64 the last place is `/opt/steamvr/bin/linuxarm64`, since the Steam Frame has a loader only as part of SteamVR.

## Hands

`XrHandState` has the same fields for everything. Controllers fill them from OpenXR actions. Bare hands and gloves come as 26 joints, or through the hand interaction extension where a runtime has it, and `from_joints` works out how far a hand is pinched or closed. Code for games and the editor only looks at the result.

Pinching and grabbing have two thresholds, one to begin and a lower one to end. Tracking is never quite still, and with one threshold things would drop from your hand.

## The editor in XR

[xr_mode.rs](../../crates/editor/src/xr_mode.rs) has two parts. `Hands` takes poses and changes the scene. It knows nothing of OpenXR or graphics, so tests can drive it with made-up hands. `Session` connects it to the headset, and draws the usual egui interface into a texture on a panel.

Two hands in empty space move, turn and scale the user, not the world: `two_point` finds the change that keeps both hands at the places they hold.
