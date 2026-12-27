# Programming in Rust

Write systems that move your game, with the same API the engine uses itself.

## A first system

```rust
use dumb_engine::*;

component! {
    pub struct Spin { pub speed: f32 = 1.0 }
}

pub fn setup(app: &mut App) {
    app.register::<Spin>();
    app.add_system(Stage::Update, "spin", spin);
}
dumb_engine::export_module!(setup);

fn spin(w: &mut World) {
    let dt = w.dt();
    w.query_mut::<(&mut Transform, &Spin)>()
        .for_each(|(t, s)| t.rotation = Quat::from_rotation_y(s.speed * dt) * t.rotation);
}
```

`setup` tells the engine about your components and systems. It runs again when the code is reloaded, so it should not create entities: do that in `Stage::Start`.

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
