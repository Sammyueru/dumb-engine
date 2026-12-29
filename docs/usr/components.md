# Entities and Components

Describe everything in your game with components, and make your own.

An entity is only a number. What it is follows from its components: small groups of values such as a position, a mesh or a health bar. Systems are functions that go through all entities with certain components. This is why the engine is fast and small in memory: components of the same kind lie next to each other, without any objects around them.

## Built-in components

| Component | What it does |
| --- | --- |
| `Name` | A name, to find the entity by |
| `Transform` | Position, rotation and scale, relative to the parent |
| `Parent` | Makes an entity move along with another one |
| `Camera` | The player's view. The one with the highest `priority` is used |
| `MeshRenderer`, `Light` | See [Graphics](graphics.md) |
| `Joint` | Moves a bone of a [model made in code](models.md#bones-and-joints) |
| `Sprite`, `SpriteAnimation`, `Text` | See [Graphics](graphics.md) |
| `UiCanvas`, `UiBox` and others with `Ui` | See [User Interfaces](ui.md) |
| `RigidBody`, `Collider`, `Velocity` | See [Physics](physics.md); also with `2D` at the end |
| `Circuit` | Runs a [circuit](circuits.md) |
| `SceneInstance` | [Places a scene](scenes.md) |
| `Networked` | Shared with everyone in a [multiplayer game](multiplayer.md) |
| `XrOrigin`, `XrHand`, `Grabbable` | See [XR Games](xr.md) |

The engine also computes `GlobalTransform` for everything with a `Transform`: where it is in the world, with its parents taken into account.

## Your own

In Rust:

```rust
use dumb_engine::*;

component! {
    /// Shown in the inspector.
    pub struct Health {
        pub now: f32 = 100.0,
        pub max: f32 = 100.0,
    }
}
```

In Swift:

```swift
struct Health: Component {
    var now: Float = 100
    var max: Float = 100
}
```

Register it in `setup`. If it should also do something by itself, make it a [behavior](rust.md#a-first-behavior) instead. From then on the inspector shows it, scenes save it, multiplayer games share it, and circuits can read and write it. A component made in one language can be used in the other: they are the same if name and fields are.

Fields can be these types:

| Rust | Swift |
| --- | --- |
| `f32`, `i32`, `u32`, `bool` | `Float`, `Int32`, `UInt32`, `Bool` |
| `Vec2`, `Vec3`, `Quat`, `Color` | the same |
| `Vec4`, and enums made with `field_enum!` | - |
| `Str`, `Asset`, `Entity` | the same |

`Str` is a number that stands for a text. `w.intern("hello")` makes one and `w.str(s)` reads it. This keeps components free of memory that has to be managed, so saving, copying and undoing them is a plain copy of bytes. Keep larger things, such as lists, in a [resource](rust.md#resources).

## Namespaces

Two libraries can both have a `Health`. Put yours in a namespace to keep them apart:

```rust
use dumb_engine::*;

component! {
    namespace combat;
    pub struct Health { pub now: f32 = 100.0 }
}
```

Scenes and circuits call this one `combat::Health`. Namespaces can be nested, as in `namespace my_studio::combat;`. In Swift, a type inside another one gets a namespace by itself:

```swift
enum combat {
    struct Health: Component { var now: Float = 100 }
}
```

> Important: A component is recognised by its full name. If you rename one or move it to another namespace, scenes still say the old name. Replace it in the scene files too; they are text.

## Data that is not saved

Write `transient` before `pub struct` for components that only matter while the game runs. They are not written to scenes, nor sent over the network.
