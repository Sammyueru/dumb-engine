# Models in Code

Describe a mesh with parts and modifiers, much like a view in SwiftUI, and change it while the game runs.

This page uses Rust. [Swift](#in-swift) has the same parts and modifiers, and [circuits](#in-circuits) have chips for most of them.

A model is a [behavior](rust.md#a-first-behavior) with a `body`. The body lists parts one after another:

```rust
use dumb_engine::*;

behavior! {
    pub struct Table {
        pub width: f32 = 1.4,
        pub depth: f32 = 0.8,
        pub height: f32 = 0.75,
        pub wood: Color = Color::rgb(0.35, 0.18, 0.08),
    }

    impl Table {
        fn body() {
            RoundedCuboid(self.width, 0.05, self.depth, 0.02)
                .offset(0.0, self.height, 0.0)

            for x in [-1.0, 1.0] {
                for z in [-1.0, 1.0] {
                    Cylinder(0.03, self.height)
                        .anchor(0.0, -1.0, 0.0)
                        .offset(x * (self.width / 2.0 - 0.08), 0.0, z * (self.depth / 2.0 - 0.08))
                }
            }
        }
    }
}

dumb_engine::game!(Table);
```

Add `Table` to an entity in the editor, and it is there. It gets a `MeshRenderer` as well, which has the material; its `mesh` is not used. Change `width` in the inspector and the table follows. Change the code, and it follows too, as soon as it is built.

## When it is made

The mesh depends on the fields and on nothing else. When a field changes, whether by a slider, a circuit, another player or your own `update`, the `body` runs again and a new mesh takes the place of the old one. This is how to animate a model:

```rust
use dumb_engine::*;

behavior! {
    pub struct Fan { pub open: f32, pub speed: f32 = 0.5 }

    impl Fan {
        fn update(delta: f32) {
            self.open = (self.open + self.speed * delta).min(1.0);
        }
        fn body() {
            for i in 0..9 {
                Cuboid(0.1, 1.0, 0.01).offset(0.0, 0.5, i as f32 * 0.01).rotate_z((i as f32 - 4.0) * 0.3 * self.open)
            }
        }
    }
}
```

Entities with the same values share one mesh, so a forest of five kinds of trees takes the memory of five trees, and is drawn as fast as any other mesh.

[Exporting](exporting.md#size-and-content) makes the meshes of all models in your scenes in advance, with the values they have there. The game then only loads them. Those with other values, such as models that your code spawns or changes, are made when they are needed. You do not have to do anything for either.

> Tip: Making a mesh happens between two frames. That is no problem for a table, but do not change a model of a hundred thousand triangles in every frame. To move, turn or scale something as a whole, change its `Transform` instead.

## Shapes

Everything is centred on the origin. Sizes are in metres.

| Shape | What it is |
| --- | --- |
| `Cuboid(x, y, z)`, `RoundedCuboid(x, y, z, radius)` | A box |
| `Sphere(radius)` | |
| `Cylinder(radius, height)` | |
| `Cone(bottom, top, height)` | A cone, with its radius at the bottom and at the top |
| `Capsule(radius, height)` | The height includes the round ends |
| `Torus(radius, tube)` | A ring that lies flat |
| `Plane(x, z)` | A flat rectangle that faces up |
| `Lathe(points)` | A line turned around the Y axis, for vases and wheels. Its points are `vec2(distance, height)` |
| `Extrude(outline, depth)` | An outline of `Vec2` points with some depth along Z |
| `Tube(points, start, end)` | A pipe along `Vec3` points, with its radius at both ends |
| `Surface(columns, rows, f)` | A sheet, where `f(u, v)` returns the points. Both go from 0 to 1 |
| `Triangles(points, indices)` | Your own triangles |

A behavior with a `body` is a shape as well. Use it with its fields, such as `Table { width: 2.0, ..Default::default() }`, or `Table::default()`.

## Modifiers

They go behind a shape or a container, and work from the inside out: `.offset(1.0, 0.0, 0.0).rotate_y(0.5)` moves first and then turns around the origin.

| Modifier | What it does |
| --- | --- |
| `offset(x, y, z)` | Moves |
| `rotate_x(angle)`, `rotate_y`, `rotate_z`, `rotate(quat)` | Turns, in radians |
| `scale(by)`, `stretch(x, y, z)` | Resizes. Negative numbers mirror |
| `anchor(x, y, z)` | Moves this point of the bounding box to the origin, where -1 is left, bottom or back, and 1 is right, top or front. `anchor(0.0, -1.0, 0.0)` puts something on the ground |
| `color(color)` | Is multiplied with the colour of the `MeshRenderer` |
| `segments(n)` | How many sides round things have. 32 without it, and 12 for tubes |
| `flat()` | Shows the triangles instead of smoothing them |
| `texture("images/brick.png")` | Shows a [picture](#pictures) |
| `tile(metres)`, `uv(left, top, width, height)` | How the picture lies on it |
| `skin(softness)` | Bends at [joints](#bones-and-joints) |
| `subtracting { ... }` | Cuts parts out |
| `intersecting { ... }` | Leaves only what is in both |

`color`, `texture`, `segments`, `flat` and `skin` are for everything inside. A part with a `color`, `texture`, `segments` or `skin` of its own keeps it.

Only cut closed shapes, not a `Plane` or a `Surface`. What is cut out leaves its own colour on the new surface.

## Containers

| Container | What it does |
| --- | --- |
| `Group { ... }` | Makes one part out of several, to modify them together |
| `HStack(spacing) { ... }` | Places parts next to each other, from left to right |
| `VStack(spacing) { ... }` | From top to bottom |
| `ZStack(spacing) { ... }` | From back to front |
| `Bone(name) { ... }` | Moves with a [joint](#bones-and-joints) |

Stacks look at how large each part is, and are centred on the origin. In the other two directions, parts stay where they are.

```rust
use dumb_engine::*;

behavior! {
    pub struct Tower { pub floors: i32 = 3 }

    impl Tower {
        fn body() {
            VStack {
                Cone(1.3, 0.0, 1.5).color(Color::rgb(0.5, 0.06, 0.03))
                for floor in 0..self.floors {
                    Cylinder(1.0, 1.0).subtracting {
                        Cylinder(0.9, 1.0)
                        Cuboid(0.3, 0.5, 3.0).rotate_y(floor as f32)
                    }
                }
            }
            .anchor(0.0, -1.0, 0.0)
        }
    }
}
```

## Pictures

Parts without a `texture` show the one of the `MeshRenderer`. Others bring their own, so one model can have several:

```rust
use dumb_engine::*;

behavior! {
    pub struct Hut { pub size: f32 = 3.0 }

    impl Hut {
        fn body() {
            Cuboid(self.size, 2.0, self.size)
                .subtracting { Cuboid(0.8, 1.6, self.size).offset(0.0, -0.2, self.size * 0.5) }
                .tile(1.0)
                .texture("images/brick.png")
                .anchor(0.0, -1.0, 0.0)
            Cone(self.size * 0.8, 0.0, 1.2)
                .segments(4).flat().rotate_y(0.7854)
                .tile(0.5)
                .texture("images/roof.png")
                .offset(0.0, 2.6, 0.0)
        }
    }
}
```

A picture fills every side of a box once, and goes once around a sphere, a lathe or a tube. Two modifiers change that:

- `tile(metres)` lays it flat onto each side and repeats it after this distance, however large the part is. Good for walls, wood and ground. Put it before a `rotate` if the pattern should turn along, and after it if not.
- `uv(left, top, width, height)` shows a part of the picture, with numbers from 0 to 1. This way many parts can share one picture that has everything on it.

Each different picture in a model is drawn separately, so a few shared ones are faster than many small ones. Their colours are multiplied with `color`. Roughness and the rest of the material are the same for the whole model.

## Bones and joints

To move parts of a model without making it again, put them into a `Bone`. It turns around its origin, so move the whole bone to where the joint is. Bones inside a bone move along with it.

```rust
use dumb_engine::*;

behavior! {
    pub struct Tentacle { pub speed: f32 = 2.0 }

    impl Tentacle {
        fn start() {
            self.world.add_joints(self.entity);
        }
        fn update() {
            let time = self.world.time().elapsed as f32 * self.speed;
            for (i, name) in ["Low", "Middle", "High"].iter().enumerate() {
                if let Some(joint) = self.world.joint(self.entity, name)
                    && let Some(t) = self.world.get_mut::<Transform>(joint)
                {
                    t.rotation = Quat::from_rotation_z((time - i as f32).sin() * 0.6);
                }
            }
        }
        fn body() {
            // One skin over all bones that bends softly within 0.4 metres of each joint.
            Tube((0..=30).map(|i| vec3(0.0, i as f32 * 0.1, 0.0)), 0.3, 0.05).skin(0.4)

            Bone("Low") {
                Bone("Middle") {
                    Bone("High") {
                        // Stiff, because it has no skin.
                        Sphere(0.15).color(Color::rgb(0.8, 0.1, 0.1)).offset(0.0, 1.0, 0.0)
                    }
                    .offset(0.0, 1.0, 0.0)
                }
                .offset(0.0, 1.0, 0.0)
            }
        }
    }
}
```

A joint is an ordinary entity with the component `Joint`, which has the model and the name of the bone. Where the entity is, the bone is. `add_joints` makes one for every bone that has none, as children of the model and of each other. In the editor, `Add Joints` in the menu of the component does the same, to pose a model by hand. You can do with them what you do with other entities:

- Animate them in code, in circuits, or by hand in the editor.
- Give one a child, such as a sword in a hand.
- Give them a `RigidBody` and a `Collider`, and the model follows the physics.
- Make a joint yourself, anywhere in the scene. It does not have to be a child of the model.
- Leave one out. That bone keeps its place in the one around it.

Models that differ only in their pose still share one mesh and are drawn together. The graphics card moves the points, so posing a hundred characters costs little.

> Note: Colliders of the shape `Mesh` keep the pose in which the model was made.

### Skins

Without a `skin`, everything in a `Bone` moves stiffly with it. `skin(softness)` is for parts that cover several bones, and bends them within that distance of each joint.

Put a skin where it begins. It covers the bones that are next to it in the list and all bones inside of those. What is not past any of their joints stays with the `Bone` that the skin is written in, or with the model itself if it is in none. So the skin of a tree goes outside of all bones, because its foot stays in the ground, and that of an animal goes into the hips:

```rust
use dumb_engine::*;

behavior! {
    pub struct Legs { pub width: f32 = 0.4 }

    impl Legs {
        fn body() {
            Bone("Hips") {
                // Two tubes that are one skin, for the hips and both legs.
                Group {
                    for side in [-0.5, 0.5] {
                        let x = side * self.width;
                        Tube((0..=20).map(|i| vec3(x, 0.1 - i as f32 * 0.05, 0.0)), 0.12, 0.06)
                    }
                }
                .skin(0.08)

                for (name, side) in [("Left", -0.5), ("Right", 0.5)] {
                    Bone(name) {
                        Bone(format!("{name} knee")) { }.offset(0.0, -0.45, 0.0)
                    }
                    .offset(side * self.width, 0.0, 0.0)
                }
            }
            .offset(0.0, 0.9, 0.0)
        }
    }
}
```

Where bones fork, as they do here, each point goes to those close to it, and what is between them is shared. A point can follow up to four bones.

A skin needs points to bend: give `Tube` and `Lathe` several along their length. A `Bone` can be empty, as the knees are. It is only a joint then.

## Code between the parts

`let`, `if`, `for`, `match` and the rest work as always, and what is inside them is a list of parts again. There is no comma or semicolon between parts, though a semicolon does no harm. You need one in front of a line that begins with `*`, `&` or `-`, since it could be a calculation otherwise.

`self` is only the component, as in [fast functions](rust.md#fast-functions): there is no `self.world`. For functions that you use in several bodies there is `solid!`, which takes the same list:

```rust
use dumb_engine::*;

fn ladder(steps: i32) -> Solid {
    solid! {
        for x in [-0.25, 0.25] {
            Cylinder(0.03, steps as f32 * 0.3).offset(x, 0.0, 0.0)
        }
        VStack(0.25) {
            for _ in 0..steps { Cuboid(0.5, 0.05, 0.05) }
        }
    }
}
```

## Randomness

A body must give the same result for the same fields, or what you see in the editor would not be what players get. So there are random numbers that begin with a seed:

```rust
use dumb_engine::*;

behavior! {
    pub struct Hills { pub size: f32 = 20.0, pub height: f32 = 2.0, pub trees: i32 = 30, pub seed: i32 }

    impl Hills {
        fn body() {
            let at = |x: f32, z: f32| vec3(x, noise(vec3(x * 0.2, self.seed as f32, z * 0.2)) * self.height, z);
            Surface(64, 64, |u, v| at((u - 0.5) * self.size, (v - 0.5) * self.size)).color(Color::rgb(0.1, 0.3, 0.05))

            let mut random = Random::new(self.seed);
            for _ in 0..self.trees {
                let p = at(random.range(-0.5, 0.5) * self.size, random.range(-0.5, 0.5) * self.size);
                Cone(0.4, 0.0, random.range(1.0, 2.0)).segments(7).flat()
                    .anchor(0.0, -1.0, 0.0)
                    .offset(p.x, p.y, p.z)
                    .color(Color::rgb(0.02, 0.15, 0.05))
            }
        }
    }
}
```

`noise` gives soft hills from -1 to 1. Add it to itself at other scales for finer detail.

## In Swift

A component that is a `Model` has a `body`. Register it like any other component, and it is there:

```swift
struct Table: Model {
    var width: Float = 1.4
    var depth: Float = 0.8
    var height: Float = 0.75

    var body: Solid {
        Cuboid(width, 0.05, depth, radius: 0.02)
            .offset(0, height, 0)

        for x: Float in [-1, 1] {
            for z: Float in [-1, 1] {
                Cylinder(0.03, height)
                    .anchor(0, -1, 0)
                    .offset(x * (width / 2 - 0.08), 0, z * (depth / 2 - 0.08))
            }
        }
    }
}

func setup(_ app: App) {
    app.register(Table.self)
}
```

Everything on this page has the same name, written the Swift way:

- `rotateX`, `rotateY` and `rotateZ` instead of `rotate_x` and so on
- `Cuboid(x, y, z, radius: r)` instead of `RoundedCuboid`
- `world.addJoints(entity)` and `world.joint(entity, "Low")` for [joints](#bones-and-joints)
- `Random(seed)` in a `var`, and `noise(Vec3(...))`. They give the same numbers as in Rust

For parts that you use in several bodies, write a function with `@ModelBuilder` that returns a `Solid`:

```swift
@ModelBuilder func ladder(_ steps: Int) -> Solid {
    for x: Float in [-0.25, 0.25] {
        Cylinder(0.03, Float(steps) * 0.3).offset(x, 0, 0)
    }
    VStack(0.25) {
        for _ in 0..<steps { Cuboid(0.5, 0.05, 0.05) }
    }
}
```

## In circuits

A [circuit](circuits.md) with the chip `event.body` describes a model for the entity that it is on. The entity needs a `MeshRenderer` as well.

1. Add `event.body`, and connect its `then` to a `model.add`.
2. Add a shape, such as `model.box`, and connect its `out` to the `part` of `model.add`.
3. Put modifiers, such as `model.move` or `model.color`, on the wire between them.

This makes stairs:

```circuit
dumbcircuit 1
var steps Int 8
chip 1 event.body 0,0
chip 2 flow.for 200,0
chip 3 var.get:steps 0,120
chip 4 math.multiply 400,120 b=0.2
chip 5 math.multiply 400,240 b=-0.3
chip 6 vec.make 600,120
chip 7 model.box 600,0 size=1,0.1,0.3 radius=0.02
chip 8 model.move 800,0
chip 9 model.add 1000,0
wire 1.then 2.run
wire 3.value 2.count
wire 2.body 9.run
wire 2.index 4.a
wire 2.index 5.a
wire 4.out 6.y
wire 5.out 6.z
wire 7.out 8.part
wire 6.out 8.by
wire 8.out 9.part
```

`model.group` is for loops inside of parts: what its `body` adds comes out of `solid` as one part, which you can then turn, cut or put into a `model.bone`.

A body can read anything: variables, components of this or other entities, the time. It runs in every frame, also while you edit, but a new mesh is only made when the result is different. What it changes in variables is forgotten afterwards, and chips that do something to the game, such as `physics.impulse`, cannot run in it. `math.random` gives the same numbers in the same order each time.

There are no lists in circuits, so `Lathe`, `Extrude`, `Surface` and `Triangles` are only for code. `model.tube` goes through three points. [Chip Reference](chips.md#models) has all chips.

## Physics

A [`Collider`](physics.md) whose `shape` is `Mesh` or `Hull`, and whose `mesh` is empty, takes the model. It is made again when the model changes, which takes time as well: for something that is always moving, a few boxes are better.

## Limits

- An entity shows one model. Use children for more, or a `body` that puts both together.
- In Rust and Swift, texts and entities in fields cannot be looked up, because there is no world. Circuits can.
- A model has up to 4096 bones, and each name once. Use a `body` with bones only once inside another, or make the names with `format!`.
- Cutting takes up to 20000 triangles on each side.
