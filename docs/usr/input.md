# Input

Read keys, the mouse, touches and XR controllers.

All input is in one place, `w.input()`, and tells you the state in this frame.

```rust
use dumb_engine::*;

fn controls(w: &mut World) {
    let i = w.input();

    let _direction = i.movement(); // WASD, arrow keys and the left XR stick, at most 1 long
    let _jump = i.key_pressed(Key::Space); // only in the frame it goes down
    let _running = i.key(Key::ShiftLeft); // as long as it is held

    let _fire = i.mouse.pressed(0); // 0 left, 1 right, 2 middle
    let _look = i.cursor_delta;
    let _zoom = i.scroll.y;

    for t in &i.touches {
        if t.began {
            println!("finger {} at {}", t.id, t.position);
        }
    }
}
```

What was typed in this frame is in `text`, with the player's layout, `\u{8}` for Backspace and `\n` for Enter. For [text fields](ui.md#controls) you do not need it. While the player types in one, keys do not reach your game.

Keys are named by their place on a US keyboard, so `KeyW` is above `KeyA` and `KeyS` on every layout. Positions are in pixels from the top left, and `viewport` is the size of the game in pixels.

In [Swift](swift.md), use `world.movement`, `world.key("Space")` and `world.keyPressed("Space")`. In circuits, use `input.movement`, `input.key` and `event.key`.

Hands and controllers are described in [XR Games](xr.md).

> Note: Gamepads are not supported yet.
