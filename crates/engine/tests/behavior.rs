#![allow(unexpected_cfgs)] // `hot` is a feature of games, not of this crate

use dumb_engine::*;

behavior! {
    namespace test;

    /// Uses everything there is.
    pub struct Mover {
        /// Without a default.
        pub velocity: Vec3,
        pub starts: i32,
        pub updates: u32 = 0,
        pub seconds: f32,
        data: f32 = 2.5,
        tint: Color,
    }

    impl Mover {
        fn start() {
            assert_eq!(self.updates, 0);
            assert_eq!((self.data, self.tint), (2.5, Color::WHITE));
            self.starts += 1;
            self.velocity = vec3(1.0, 0.0, 0.0);
        }
        fn update(mut delta: f64) {
            delta *= 1.0;
            assert_eq!(self.starts, 1, "start comes first");
            self.updates += 1;
            self.transform.position += self.velocity * delta as f32;
            let sum = self.count(delta as f32, |a, b| a + b);
            self.seconds = sum;
        }
        /// One of its own, with `self` written out.
        pub fn count<F: Fn(f32, f32) -> f32>(&self, x: f32, f: F) -> f32 {
            f(self.seconds, x)
        }
    }

    pub struct Bomb { pub hits: i32, pub left: i32 }
    impl Bomb {
        fn collision_enter(&mut self, other: Entity) {
            self.hits += 1;
            self.world.despawn(other);
            if self.hits == 2 {
                self.despawn();
            }
        }
        fn collision_exit() { self.left += 1; }
    }

    struct Spawner { }
    impl Spawner {
        fn update(&mut self) {
            self.world.spawn(Mover::default());
        }
        fn fixed_update(delta: f32) {
            assert_eq!(delta, self.world.time().fixed_dt);
        }
        fn late_update(_delta: f32) {}
    }

    /// Without functions it is an ordinary component. This way of writing it is fine too.
    struct Plain(Behavior) { x: i32 = 3 }
}

// The old way, next to it.
component! {
    struct Old { n: i32 = 0 }
}

mod whole_game {
    use super::*;
    dumb_engine::game!(Mover, Bomb);
}

fn app() -> App {
    let mut app = App::new();
    app.add_behavior::<Mover>().add_behavior::<Bomb>().add_behavior::<Spawner>().add_behavior::<Plain>();
    app.register::<Old>().add_system(Stage::Update, "old", |w| w.query_mut::<(&mut Old, &Mover)>().for_each(|(o, m)| o.n = m.updates as i32));
    app
}

fn no_errors(app: &App) {
    assert_eq!(app.world.resource::<Log>().unwrap().lines, []);
}

#[test]
fn runs_and_writes_back() {
    let mut app = app();
    let e = app.world.spawn((Mover::default(), Old::default()));
    app.update(0.5, false);
    assert_eq!(app.world.get::<Mover>(e), Some(&Mover::default()), "nothing runs in edit mode");
    app.update(0.5, true);
    app.update(0.5, true);
    let m = *app.world.get::<Mover>(e).unwrap();
    assert_eq!((m.starts, m.updates, m.seconds), (1, 2, 1.0));
    assert_eq!(app.world.get::<Transform>(e).unwrap().position, vec3(1.0, 0.0, 0.0), "it got a transform");
    assert_eq!(app.world.get::<Old>(e).unwrap().n, 2);
    assert_eq!((Mover::NAME, Plain::NAME, Plain::default().x), ("test::Mover", "test::Plain", 3));
    no_errors(&app);
}

#[test]
fn start_runs_again_after_stopping() {
    let mut app = app();
    let e = app.world.spawn(Mover::default());
    let before = app.world.snapshot();
    for _ in 0..2 {
        app.update(0.5, true);
        assert_eq!(app.world.get::<Mover>(e).unwrap().starts, 1);
        assert!(!save_scene(&app.world, None).contains("Started"));
        assert!(app.world.restore(&before));
    }
    // A reload adds the systems again, but the world stays.
    app.update(0.5, true);
    app.schedule = Schedule::default();
    app.add_behavior::<Mover>();
    app.update(0.5, true);
    assert_eq!(app.world.get::<Mover>(e).unwrap().starts, 1);
    no_errors(&app);
}

#[test]
fn spawning_and_despawning_inside() {
    let mut app = app();
    app.world.spawn(Spawner::default());
    for _ in 0..3 {
        app.update(0.1, true);
    }
    assert_eq!(app.world.query::<&Mover>().count(), 3);
    assert_eq!(app.world.query::<&Mover>().iter().map(|m| m.starts).sum::<i32>(), 2, "the last one starts in the next frame");
    no_errors(&app);
}

#[test]
fn collisions() {
    let mut app = app();
    let bomb = app.world.spawn(Bomb::default());
    let others = [app.world.spawn(()), app.world.spawn(())];
    // `App::update` clears collisions, and physics fills them in. Here a system does.
    app.add_system(Stage::FixedUpdate, "touch", move |w| {
        let i = w.time().frame as usize;
        let c = Collision { a: others[i], b: bomb, sensor: false };
        w.insert_resource(Collisions { began: vec![c], ended: vec![c] });
    });
    app.update(1.0 / 60.0, true);
    assert_eq!(app.world.get::<Bomb>(bomb), Some(&Bomb { hits: 1, left: 1 }));
    assert!(!app.world.contains(others[0]));
    app.update(1.0 / 60.0, true);
    assert!(!app.world.contains(bomb));
    no_errors(&app);
}

#[test]
fn unchanged_data_is_not_written() {
    let mut app = app();
    app.world.spawn((Bomb::default(), Transform::default()));
    app.update(0.1, true);
    let v = app.world.version();
    app.update(0.1, true);
    assert!(!app.world.changed_since::<Transform>(v) && !app.world.changed_since::<Bomb>(v));
}

#[test]
fn a_game_in_one_line() {
    let mut app = App::new();
    whole_game::setup(&mut app);
    assert!(app.world.id_of::<Mover>().is_some() && app.world.id_of::<Bomb>().is_some());
}

behavior! {
    struct Bullet { speed: f32 = 2.0, frames: i32, steps: i32 }
    impl Bullet {
        fn start() { self.speed += 1.0; }
        fn update_fast(mut transform: &mut Transform, delta: f64, velocity: Option<&Velocity>, e: Entity) {
            assert_ne!(e, Entity::NONE);
            self.frames += 1;
            transform.position.x += self.speed * delta as f32 + velocity.map_or(0.0, |v| v.linear.x);
            transform = &mut *transform;
            transform.position.y = self.double();
        }
        fn fixed_update_fast() { self.steps += 1; }
        // Next to an ordinary one.
        fn update() { self.transform.position.z += 1.0; }
    }

    struct Watcher { limit: f32 = 1.0 }
    impl Watcher {
        fn late_update_fast(&self, t: &mut Transform) { t.position.y = t.position.y.min(self.limit); }
    }
}
/// For both kinds of functions.
impl Bullet {
    fn double(&self) -> f32 {
        self.speed * 2.0
    }
}

#[test]
fn fast_functions() {
    // Few, and enough for several threads.
    for n in [10, if cfg!(miri) { 2000 } else { 5000 }] {
        let mut app = App::new();
        app.add_behavior::<Bullet>().add_behavior::<Watcher>();
        let all: Vec<_> = (0..n).map(|_| app.world.spawn((Bullet::default(), Transform::default()))).collect();
        let plain = app.world.spawn(Bullet::default());
        let moving = app.world.spawn((Bullet::default(), Transform::default(), Velocity { linear: Vec3::X, ..Default::default() }));
        let watcher = app.world.spawn((Watcher::default(), Transform::at(0.0, 9.0, 0.0)));
        app.update(1.0 / 60.0, true);
        app.update(0.5, true);
        let x = 3.0 * (0.5 + 1.0 / 60.0);
        for e in all {
            let (b, t) = (app.world.get::<Bullet>(e).unwrap(), app.world.get::<Transform>(e).unwrap());
            assert!(b.speed == 3.0 && b.frames == 2 && b.steps > 1, "{b:?}");
            assert!((t.position - vec3(x, 6.0, 2.0)).length() < 1e-4, "{t:?}");
        }
        assert!((app.world.get::<Transform>(moving).unwrap().position.x - x - 2.0).abs() < 1e-4);
        let b = app.world.get::<Bullet>(plain).unwrap();
        assert!(b.steps > 1, "asks for nothing else, so it runs");
        assert_eq!(app.world.get::<Transform>(watcher).unwrap().position.y, 1.0);
        let v = app.world.version();
        app.update(0.1, true);
        assert!(!app.world.changed_since::<Watcher>(v), "only read");
        no_errors(&app);
    }
}

mod health {
    use super::*;
    component! { pub struct Armor { pub thickness: i32 = 4 } }
    behavior! {
        pub struct Health requires Armor, super::Zombie { pub now: f32 = 100.0 }
    }
}
behavior! {
    pub struct Zombie requires health::Health, Collider, { saw: f32, frames: i32 }
    impl Zombie {
        fn start() {
            self.saw = self.get::<health::Health>().unwrap().now;
            assert!(self.get::<health::Armor>().is_some() && self.get::<Collider>().is_some());
        }
    }
    // No `start`, but what it requires is there just the same.
    struct Ghost requires Light { frames: i32 }
    impl Ghost {
        fn update() {
            assert!(self.get::<Light>().is_some());
            self.world.spawn(Ghost2::default());
        }
        fn update_fast(_l: &Light) { self.frames += 1; }
    }
    struct Ghost2(Behavior) requires Light {}
    impl Ghost2 {
        fn update() { assert!(self.get::<Light>().is_some()); }
    }
}

#[test]
fn requirements() {
    let mut app = App::new();
    app.add_behavior::<Zombie>().add_behavior::<health::Health>().add_behavior::<Ghost>().add_behavior::<Ghost2>();
    let new = app.world.spawn(Zombie::default());
    let own = app.world.spawn((Zombie::default(), health::Health { now: 7.0 }));
    let ghost = app.world.spawn(Ghost::default());
    app.update(0.1, false);
    assert!(!app.world.has::<health::Health>(new), "not in edit mode");
    app.update(0.1, true);
    app.update(0.1, true);
    assert_eq!(app.world.get::<Zombie>(new).unwrap().saw, 100.0);
    assert_eq!(app.world.get::<Zombie>(own).unwrap().saw, 7.0, "what is there stays");
    assert!(app.world.has::<health::Armor>(own), "Health asks for its own");
    assert_eq!(app.world.get::<Ghost>(ghost).unwrap().frames, 2);
    no_errors(&app);
}
