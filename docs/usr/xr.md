# XR Games

Make games for headsets that work with controllers, gloves and bare hands.

The engine uses OpenXR, the standard that nearly all headsets support, and draws with Vulkan. A game is an XR game when its export preset says `xr = true`. To try it from your computer:

```sh
dumb run my-game --xr
```

If there is no headset, the game opens in a window.

Headsets with a browser can also play it [on the web](web.md#xr), with WebXR.

## The player

Create an entity with an `XrOrigin` where the player's floor should be. Move it to move the player, and use its `scale` to make them a giant or an ant. Without one, the floor is placed under the main camera.

For hands, create two entities with `XrHand`, one `Left` and one `Right`, and give them a mesh or anything else as a child. They follow the player's hands.

## Showing the room

Turn on `passthrough` of the `XrOrigin`, and players see their own room where the scene has nothing, instead of the camera's background. You can switch it while the game runs:

```rust
use dumb_engine::*;

fn toggle_room(w: &mut World) {
    w.query_mut::<&mut XrOrigin>().for_each(|o| o.passthrough = !o.passthrough);
}
```

Leave out floors, walls and skies, since they would cover the room. Transparent things let it through.

It needs a headset whose OpenXR runtime offers the `ALPHA_BLEND` blend mode, such as the Steam Frame, whose cameras see in shades of grey. `w.input().xr.can_passthrough` says whether it works. Where it does not, players see the background as usual. Meta's own passthrough extension is not supported.

## Grabbing

Add `Grabbable` to things with a `RigidBody` or without, and players can pick them up, by squeezing the grip, pulling the trigger, making a fist or pinching. Bodies still bump into the world while they are held, and keep their speed when let go, multiplied by `throw_scale`.

## Panels and menus

[User interfaces](ui.md#in-xr) work with rays and fingertips. A canvas can float in front of the player or have a place in the world.

## One hand, any device

You do not need to know what the player holds. Controllers, gloves and tracked hands all fill in the same values:

| Value | Controller | Hand or glove |
| --- | --- | --- |
| `select` | Trigger | Index finger pinch |
| `grab` | Squeeze | Fist |
| `primary` | A or X, or down on the D-pad | Middle finger pinch |
| `secondary` | B or Y, or up on the D-pad | Ring finger pinch |
| `stick` | Thumbstick | Always zero |
| `stick_down` | Thumbstick pressed down | Never |

```rust
use dumb_engine::*;

fn laser(w: &mut World) {
    let right = w.input().xr.hands[1];
    if right.active() && right.select > 0.7 {
        let origin = xr_origin(w);
        let from = origin.transform_point3(right.aim.position);
        let ray = origin.transform_vector3(right.aim.forward() * 20.0);
        if let Some(hit) = w.raycast(from, ray) {
            w.log(Level::Info, format!("Hit {}", hit.point));
        }
    }
}
```

Poses are relative to the player's space, and `xr_origin` takes them to the world. `aim` is for pointing, `grip` for holding. With hands or gloves, `joints` has all 26 joints. Some runtimes, such as that of the Steam Frame, also make up joints from how a controller is held.

Because hands have no sticks, offer another way to move around if you want people to play without controllers.

> Note: Gloves work if their software provides the standard OpenXR hand joints, as most do.

## Comfort and speed

- Set `tick_rate` to the refresh rate of the headset, so that physics is as smooth as the picture. The `headset` feature preset in new projects uses 72.
- Never move the camera entity in XR; the player's head does that. Move the `XrOrigin`.
- How sharp the picture is adapts by itself. The engine starts with the size that the headset recommends, draws up to a quarter more in each direction while the graphics card has time left, and less when frames come late. So everything that makes drawing faster also makes it sharper.
- Missed frames look blurry or double as soon as the head moves. Try your game as a release export before judging: debug builds are much slower.
- Both eyes together have about 11 milliseconds at 90 Hz. Shadows are the first thing to turn off on standalone headsets.

You can also [build your scenes in the headset](xr-editor.md).
