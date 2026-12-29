# User Interfaces

Make menus, health bars and panels, on the screen and in the world.

A user interface consists of ordinary entities. A canvas holds boxes, and boxes can hold others. The plus button in [the editor](editor.md) has the common ones ready: HUD, Spatial Panel, Panel, List, Label, Button, Toggle, Slider, Bar, Text Field and Picture. They go into what is selected, or into a new HUD if there is no canvas yet.

## Canvases

`UiCanvas` has a `space`:

| Space | Where it is |
| --- | --- |
| `Hud` | Over the picture. In a headset it floats in front of the player and follows their head |
| `Spatial` | In the world, at the entity's `Transform`, for screens on walls or panels to hold |

`size` is in units. A HUD is scaled so that all of its `size` fits into the window. If the window has another shape, there is more room on two sides, so attach things to the edges. In the world and in a headset, a unit is a millimetre. `layer` decides which HUD is in front.

The editor shows a HUD in the scene as well, as a panel where its entity is. Its `Transform` matters for nothing else.

## Boxes

`UiBox` puts an entity into a canvas or another box. It has no `Transform`; if there is one, it is ignored.

| Field | What it does |
| --- | --- |
| `x`, `y` | Which side it is attached to: `Start` is left or top, `End` right or bottom. `Fill` takes all of the room |
| `offset` | Distance from there, towards the inside. With `Fill`, the margin on both sides |
| `size` | Width and height |
| `grow` | Its share of what is left over in a stack. 0 keeps its size |
| `order` | Position among its siblings: later in a stack, and in front elsewhere |
| `visible` | Off hides it with everything in it |

`UiStack` on a box or canvas places its children in a `Column` or a `Row`, with a `gap` between them and `padding` around them. Add a `UiScroll` as well for a list that can be longer than its box. Drag it, or use the wheel or a stick.

## Controls

Put these on a box. The size always comes from the box.

| Component | What it does |
| --- | --- |
| `UiPanel` | A surface with round corners and a border. `fill` picks a colour from the theme, or `Custom` for `color` |
| `UiButton` | Can be clicked. With a `UiPanel` it lights up under the pointer |
| `UiToggle` | A switch, with `on` |
| `UiSlider` | A `value` from `min` to `max`. `step` makes it snap |
| `UiBar` | Shows a `value` from 0 to 1, such as health |
| `UiInput` | Lets the player type into the `Text` on the same entity, up to `limit` characters |
| `Text`, `Sprite` | The same as [in the world](graphics.md), with sizes in units |

Text needs a font file in `assets/`, as everywhere in games. A white `Text` takes the colour of the theme.

`enabled` on a control turns it off and dims it.

## Reacting

A [behavior](rust.md) on the control has two functions for this:

```rust
use dumb_engine::*;

behavior! {
    pub struct Volume { pub value: f32 = 1.0 }

    impl Volume {
        fn ui_change() {
            if let Some(slider) = self.get::<UiSlider>() {
                self.value = slider.value;
            }
        }
    }

    pub struct Quit {}

    impl Quit {
        fn ui_click() {
            self.world.log(Level::Info, "Goodbye");
        }
    }
}

dumb_engine::game!(Volume, Quit);
```

`ui_click` also comes when the player confirms a text field with Enter. In circuits, use `event.click` and `event.change` on the control. In systems, and to know more:

```rust
use dumb_engine::*;

fn menu(w: &mut World) {
    let Some(play) = w.find("Play") else { return };
    if w.ui().clicked(play) {
        w.log(Level::Info, "Here we go");
    }
    // A click on the interface should not shoot as well.
    if w.input().mouse.pressed(0) && !w.ui().over {
        // shoot
    }
}
```

To show something, change the components: `UiBar::value` for health, `Text::value` for a score, `UiBox::visible` to open a menu.

## Themes

Without a theme, everything looks like the editor in its dark colours. Add a `UiTheme` to change colours, borders, corners and the font. It counts for its entity and all that is in it, so put it on the canvas, or on a single panel that should stand out.

`UiTheme::light()` has the editor's light colours. For the whole game, set it once:

```rust
use dumb_engine::*;

fn start(w: &mut World) {
    w.insert_resource(UiTheme { accent: Color::hex(0xE0508C), ..UiTheme::light() });
}
```

## In XR

Players point at a canvas and pull the trigger or pinch, or touch it with a fingertip. The ray needs an `XrOrigin`; see [XR Games](xr.md).

- A HUD floats `distance` metres away. It stays still while the player looks around a little, and comes along when they turn further. Things that are closer can hide it.
- A `Spatial` canvas with a `Grabbable` can be moved with a fist or by squeezing. The editor's Spatial Panel has one. A pinch clicks instead.

> Tip: A canvas 600 units wide is 60 centimetres in the world, a good size for a panel at arm's length. Make buttons at least 40 units high for fingers.

## Limits

- Boxes do not grow with their text. Leave room for [translations](translations.md).
- The cursor of a text field is always at the end. There is no on-screen keyboard, and no input of languages that need more than single keys, such as Japanese.
- Keyboard and gamepad cannot move between controls.
- Objects in front of a spatial canvas do not stop the pointer.
