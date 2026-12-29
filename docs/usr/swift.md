# Programming in Swift

Write game code in Swift, on its own or next to Rust.

Create a project with `dumb new my-game --swift`, or add a `swift` folder to one you have. All `.swift` files in it are compiled together with the engine's small SDK, so there is nothing to import.

```swift
struct Spin: Component {
    var speed: Float = 1
}

func setup(_ app: App) {
    app.register(Spin.self)
    app.system("spin") { world in
        world.each(Transform.self, reading: Spin.self) { _, transform, spin in
            transform.rotation = Quat(angle: spin.speed * world.dt, axis: .up) * transform.rotation
        }
    }
}
```

`setup` runs again on every reload. Systems run in the `.update` stage unless you name another: `.start`, `.preUpdate`, `.fixedUpdate` or `.postUpdate`.

## Going through entities

| Call | What it gives you |
| --- | --- |
| `world.each(A.self) { entity, a in }` | Every `A`, to change |
| `world.each(A.self, reading: B.self) { entity, a, b in }` | `A` to change, `B` to read |
| `world.each(A.self, B.self) { entity, a, b in }` | Both to change |
| `world.entities(with: A.self)` | A list, for when you want to change the world while looping |

These work directly on the engine's memory; nothing is copied or converted.

> Important: Do not spawn, despawn, or add and remove components inside `each`. Loop over `entities(with:)` instead.

## Single entities

```swift
func drop(_ world: World) {
    let ball = world.spawn()
    world.set(ball, Transform(0, 5, 0))

    world.update(ball, Transform.self) { $0.position.y += 1 }
    if let t = world.get(ball, Transform.self), t.position.y < 0 {
        world.despawn(ball)
    }

    let tree = world.instantiate("scenes/tree.scene", at: Vec3(2, 0, -3))
    world.log("Planted \(tree)")
}
```

## Input and physics

```swift
func jump(_ world: World, _ player: Entity) {
    let move = world.movement // WASD, arrow keys or the left XR stick
    world.push(player, .force, Vec3(move.x, 0, -move.y) * 20)
    if world.keyPressed("Space") {
        world.push(player, .impulse, Vec3(0, 5, 0))
    }
    if let hit = world.raycast(from: Vec3(0, 5, 0), along: Vec3(0, -10, 0)) {
        world.log("There is something at \(hit.point)")
    }
}
```

`world.hand(right: true)` gives you a [tracked hand](xr.md).

## User interfaces

```swift
func menu(_ world: World) {
    guard let play = world.find("Play") else { return }
    if world.clicked(play) {
        world.log("Here we go")
    }
}
```

There are also `world.changed(_:)` and `world.isOverUI`. See [User Interfaces](ui.md).

## Texts and assets

`Str` and `Asset` are numbers that stand for text. `world.str("...")` and `world.asset("...")` make them, `world.string(_:)` reads them.

```swift
func paint(_ world: World, _ e: Entity) {
    var sprite = Sprite()
    sprite.texture = world.asset("images/flag.svg")
    world.set(e, sprite)
}
```

## Models

A component that is a `Model` describes a mesh with parts and modifiers, like a view in SwiftUI:

```swift
struct Lamp: Model {
    var height: Float = 1.5

    var body: Solid {
        Cylinder(0.03, height).anchor(0, -1, 0)
        Cone(0.3, 0.15, 0.3).offset(0, height, 0).color(Color(0.8, 0.6, 0.2))
    }
}
```

The mesh follows the fields. See [Models in Code](models.md#in-swift).

## Built-in components

The SDK has `Name`, `Transform`, `Parent`, `Velocity`, `Velocity2D`, `MeshRenderer`, `Sprite`, `Text`, `UiBar`, `UiToggle`, `UiSlider`, `SceneInstance` and `Networked`. For another one, declare a struct with the same name and fields; it will be the same component. If the fields do not match, the console says so.

## What Swift cannot do

- Swift has no way to add chips for circuits. Use Rust for that, or let a circuit read a component that your Swift code writes.
- Swift code runs when you play on your own machine, and can be exported for it. Exporting Swift to another platform needs a Swift toolchain that can compile for it, which the exporter does not set up. A preset with `swift = false` leaves the Swift code out on purpose; without that the export stops instead of quietly making a different game.
