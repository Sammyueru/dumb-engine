# Programming in Rust

Write systems that move your game, with the same API the engine uses itself.

## A first behavior

A behavior is a component with functions that the engine calls for every entity that has it:

```rust
use dumb_engine::*;

behavior! {
    pub struct Spin {
        pub speed: f32 = 1.0,
    }

    impl Spin {
        fn start() {
            self.world.log(Level::Info, "Here we go");
        }
        fn update(delta: f32) {
            self.transform.rotation = Quat::from_rotation_y(self.speed * delta) * self.transform.rotation;
        }
    }
}

dumb_engine::game!(Spin);
```

`game!` lists the behaviors of your game, and there is nothing else to register. Add `Spin` to an entity in the inspector and press play.

| Function | When |
| --- | --- |
| `start()` | Once for each entity, before anything else is called. For entities made while playing, at the beginning of the next frame |
| `update(delta)` | Every frame |
| `fixed_update(delta)` | At a fixed rate, together with physics |
| `late_update(delta)` | Every frame, last |
| `collision_enter(other)`, `collision_exit(other)` | When it begins or stops touching the entity `other` |
| `ui_click()`, `ui_change()` | When the player clicks or changes this [control](ui.md#reacting) |
| `body()` | Describes a mesh, see [Models in Code](models.md). When the fields change |

Leave out what you do not need, also parameters. `delta` is in seconds, as `f32` or `f64`. Other functions are yours, to call as `self.name()`.

All of them have a `self`. Write `&mut self` as the first parameter or leave it out; it is the same. It has:

| | |
| --- | --- |
| `self.speed` | Your own fields. They are in the inspector and in scenes |
| `self.transform` | Position, rotation and scale, relative to the parent |
| `self.entity` | The entity it is on |
| `self.get::<Light>()`, `self.get_mut::<Light>()` | Its other components, if it has them |
| `self.world` | Everything else: input, other entities, physics. See [below](#talking-to-the-engine) |
| `self.despawn()` | Removes the entity and its children |

Fields can have the types that [components](components.md#your-own) can. One without a default starts at zero, or what is closest to it.

> Note: Your fields and `self.transform` are copies that are written back when the function ends, if you changed them. Until then `self.world` still shows the old values of this entity.

### Using other behaviors

Behaviors do not inherit from each other. Give an entity several, each for one thing, and say which ones belong together:

```rust
use dumb_engine::*;

behavior! {
    pub struct Health { pub now: f32 = 100.0 }

    impl Health {
        fn update() {
            if self.now <= 0.0 {
                self.despawn();
            }
        }
    }

    pub struct Zombie requires Health, Collider { pub burn: f32 = 5.0 }

    impl Zombie {
        fn update(delta: f32) {
            let burn = self.burn * delta;
            if let Some(health) = self.get_mut::<Health>() {
                health.damage(burn);
            }
        }
    }
}

// Functions for others to call go outside of `behavior!`.
impl Health {
    pub fn damage(&mut self, amount: f32) {
        self.now -= amount;
    }
}

dumb_engine::game!(Health, Zombie);
```

When you add a `Zombie` in the editor, it adds a `Health` and a `Collider` as well, if there are none yet. Entities that lack them when the game runs, such as those made with `spawn`, get them before `start`. Anything can be required, also components of the engine, and what those require comes along.

> Note: `requires` only adds. You can still remove a `Health` afterwards, which is why `get` returns an `Option`.

`game!` still has to list all behaviors, or their functions do not run.

### Fast functions

For things there are thousands of, such as bullets, there are `update_fast`, `fixed_update_fast` and `late_update_fast`. They get references to components instead of copies, and take about as long as a system:

```rust
use dumb_engine::*;

behavior! {
    pub struct Bullet { pub speed: f32 = 20.0, pub age: f32 }

    impl Bullet {
        fn update_fast(transform: &mut Transform, delta: f32) {
            self.age += delta;
            transform.position.z -= self.speed * delta;
        }
    }
}
```

- Ask for the components you need as parameters: `&mut Light` to change one, `&Light` to read it, `Option<&Light>` if not every entity has it. Up to seven, in any order. Entities without them are skipped.
- `self` has only your own fields. There is no `self.world`, `self.entity` or `self.transform`, so these functions cannot see other entities or input. For the entity itself, add a parameter `entity: Entity`.
- With many entities they run on all processor cores at once, in any order.
- Everything you ask for with `&mut` counts as changed. That includes your own fields, unless you write `&self` as the first parameter.

A behavior can have both kinds. They cannot call each other's functions, but both can use those in an ordinary `impl Bullet { ... }` outside of `behavior!`.

A behavior is an ordinary component as well, so circuits, scenes, multiplayer and the systems below can use it. In a [multiplayer game](multiplayer.md) its functions run on every machine; begin with `if !self.world.is_mine(self.entity) { return; }` where only the owner should act.

## Systems

Behaviors are the easiest way to write what one entity does. A system is a function that goes through all entities at once. Use one for rules of the whole game, and where tens of thousands of entities do something every frame: it takes a fraction of the time per entity that `update` does. You can mix them:

```rust
use dumb_engine::*;

component! {
    pub struct Spin { pub speed: f32 = 1.0 }
}

pub fn setup(app: &mut App) {
    app.register::<Spin>();
    app.add_system(Stage::Update, "spin", spin);
    // Behaviors go here too: app.add_behavior::<Door>();
}
dumb_engine::export_module!(setup);

fn spin(w: &mut World) {
    let dt = w.dt();
    w.query_mut::<(&mut Transform, &Spin)>()
        .for_each(|(t, s)| t.rotation = Quat::from_rotation_y(s.speed * dt) * t.rotation);
}
```

`setup` tells the engine about your components, behaviors and systems. It takes the place of `game!`, which writes one for you. It runs again when the code is reloaded, so it should not create entities: do that in `Stage::Start`.

## Stages

| Stage | When |
| --- | --- |
| `Start` | Once, when the game begins |
| `PreUpdate` | Every frame, before the others |
| `FixedUpdate` | At a fixed rate, 60 times a second unless the export says otherwise. Physics runs here |
| `Update` | Every frame. Most code belongs here |
| `PostUpdate` | Every frame, last. Good for cameras |

Inside `FixedUpdate`, `w.dt()` is the length of one step.

## Queries

```rust
use dumb_engine::*;

fn examples(w: &mut World) {
    // Reading does not need exclusive access to the world.
    for (e, t) in w.query::<(Entity, &Transform)>().with::<Camera>().iter() {
        println!("{e:?} is at {}", t.position);
    }

    // `Option` for components that not every entity has.
    w.query_mut::<(&mut Transform, Option<&Velocity>)>().without::<Parent>().for_each(|(t, v)| {
        if v.is_none() {
            t.position.y = 0.0;
        }
    });
}
```

For heavy work on thousands of entities, `par_for_each` instead of `for_each` uses all processor cores.

Use `&` for what you only read: the engine keeps track of what may have changed, and skips work for everything else.

To create, destroy or change the components of entities while looping, collect them first:

```rust
use dumb_engine::*;

fn clean_up(w: &mut World) {
    let fallen: Vec<Entity> = w.query::<(Entity, &GlobalTransform)>().iter().filter(|(_, g)| g.t.y < -50.0).map(|(e, _)| e).collect();
    for e in fallen {
        w.despawn_tree(e);
    }
}
```

## Single entities

```rust
use dumb_engine::*;

fn single(w: &mut World) {
    let e = w.spawn((Transform::at(0.0, 2.0, 0.0), Light { kind: LightKind::Point, ..Default::default() }));
    w.insert(e, Velocity::default());
    if let Some(t) = w.get_mut::<Transform>(e) {
        t.position.x += 1.0;
    }
    w.remove::<Velocity>(e);

    if let Some(door) = w.find("Door") {
        w.despawn_tree(door);
    }
}
```

An `Entity` that no longer exists is recognised: `get` returns `None`, even if its number was used again.

## Resources

Anything that is not per entity can be a resource, of any type:

```rust
use dumb_engine::*;

#[derive(Default)]
struct Inventory {
    items: Vec<String>,
}

fn collect(w: &mut World) {
    w.resource_or_default::<Inventory>().items.push("key".into());
}
```

Resources made by game code start over when their type changes in a reload.

## Talking to the engine

| Call | What for |
| --- | --- |
| `w.time()`, `w.dt()` | Time |
| `w.input()` | [Keys, mouse, touch and XR](input.md) |
| `w.ui()` | [What the pointer does with the user interface](ui.md#reacting) |
| `w.log(Level::Info, "...")` | The console |
| `w.read_asset("data/levels.txt")` | Any file in `assets/`, in the editor and in exported games |
| `w.raycast(origin, ray)`, `w.push(...)` | [Physics](physics.md) |
| `w.tr("key")` | [Translations](translations.md) |
| `w.net()`, `w.send(...)` | [Multiplayer](multiplayer.md) |

## New chips for circuits

```rust
use dumb_engine::*;

fn chips(app: &mut App) {
    app.add_chip(ChipDef::pure("game.double", &[("x", Value::Float(0.0))], &[("out", PinType::Float)], |_, i, o| {
        o[0] = Value::Float(i[0].float() * 2.0);
    }));
}
```

Use `ChipDef::action` for chips that change something. They get a `run` and a `then` pin.

## Crates and tests

`code/` is an ordinary crate, so `Cargo.toml` can list whatever you need. Tests are ordinary tests as well. Make an `App`, call `setup`, spawn what you need and run a system on `app.world`.

`dumb build my-game` builds everything the way the editor does and checks that the main scene loads, which is useful on a build server.

> Tip: Exports remove code that is never used, but every crate still adds build time and often size. The editor's export page shows how large the result is.
