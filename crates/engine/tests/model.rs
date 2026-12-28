#![allow(unexpected_cfgs)] // `hot` is a feature of games, not of this crate

use dumb_engine::*;

behavior! {
    pub struct Leg { pub height: f32 = 1.0 }
    impl Leg {
        fn body(&self) { Cylinder(0.05, self.height).anchor(0.0, -1.0, 0.0) }
    }

    /// Everything the notation can do.
    pub struct Table { pub legs: i32 = 4, pub cloth: bool, pub style: i32, pub turns: i32 }
    impl Table {
        /// With a comment.
        fn body() {
            let size = vec2(1.0, 0.5);
            let mut n = 0;
            Cuboid(size.x, 0.1, size.y)
                .offset(0.0, 1.0, 0.0)
                .color(Color::WHITE)
            for i in 0..self.legs {
                if i == 100 { continue }
                n += 1
                Leg { height: 2.0 }.rotate_y(i as f32)
                Leg::default()
            }
            if self.cloth { Plane(1.0, 1.0) } else if n > 100 { return; } else { HStack { Sphere(1.0) Sphere(2.0); } }
            match self.style {
                0 => Sphere(0.1),
                1 if n > 0 => { Sphere(0.2) Sphere(0.3) }
                _ => {}
            }
            Cuboid(1.0, 1.0, 1.0).subtracting { Sphere(0.1) Sphere(0.2) }
            Group { }
            if let Leg { height } = Leg::default() && height > 100.0 { Sphere(height) }
            Cuboid(1.0, 1.0, 1.0).intersecting(Group { Sphere(1.0) VStack(0.5) { Sphere(1.0) } })
        }
        fn update() { self.turns += 1; }
    }
    struct Plain { x: f32 }
    struct Bad { x: f32 }
    impl Bad { fn body() { let v: Vec<f32> = vec![]; Sphere(v[self.x as usize]) } }
}

fn app() -> App {
    let mut app = App::new();
    app.add_behavior::<Leg>().add_behavior::<Table>().add_behavior::<Plain>().add_behavior::<Bad>();
    app
}
fn path(w: &World, e: Entity) -> &str {
    w.str(shown_mesh(w, e).unwrap().0)
}
fn models(w: &World) -> usize {
    w.resource::<Models>().unwrap().meshes().count()
}

#[test]
fn parts_are_listed_like_views() {
    let cube = || Cuboid(1.0, 1.0, 1.0);
    let leg = |h| Cylinder(0.05, h).anchor(0.0, -1.0, 0.0);
    let expected = Solid::Group(vec![
        Cuboid(1.0, 0.1, 0.5).offset(0.0, 1.0, 0.0).color(Color::WHITE),
        leg(2.0).rotate_y(0.0),
        leg(1.0),
        Solid::Stack { direction: Vec3::X, spacing: 0.0, parts: vec![Sphere(1.0), Sphere(2.0)] },
        Solid::Group(vec![Sphere(0.2), Sphere(0.3)]),
        cube().subtracting(Solid::Group(vec![Sphere(0.1), Sphere(0.2)])),
        cube().intersecting(Solid::Group(vec![Sphere(1.0), Solid::Stack { direction: Vec3::NEG_Y, spacing: 0.5, parts: vec![Sphere(1.0)] }])),
    ]);
    let Solid::Group(mut all) = expected else { unreachable!() };
    // `match` adds its parts to the same list.
    let Solid::Group(pair) = all.remove(4) else { unreachable!() };
    all.splice(4..4, pair);
    assert_eq!(Table { legs: 1, style: 1, ..Default::default() }.solid(), Solid::Group(all));
    assert_eq!(solid! { Leg { height: 3.0 } }, leg(3.0));
    assert_eq!(solid! { Leg::default().scale(2.0) Sphere(1.0) }, Solid::Group(vec![leg(1.0).scale(2.0), Sphere(1.0)]));
}

#[test]
fn equal_models_share_a_mesh() {
    let mut app = app();
    let leg = |height| (Leg { height }, MeshRenderer::default());
    let [a, b, c] = [leg(1.0), leg(1.0), leg(2.0)].map(|l| app.world.spawn(l));
    app.update(0.0, false);
    let mesh = |app: &App, e| shown_mesh(&app.world, e).unwrap();
    assert_eq!(mesh(&app, a), mesh(&app, b));
    assert_ne!(mesh(&app, a), mesh(&app, c));
    assert_eq!(models(&app.world), 2);
    assert!(!save_scene(&app.world, None).contains("model:"));

    let before = app.world.snapshot();
    let old = mesh(&app, c);
    let version = |app: &App, m: Asset| app.world.resource::<Models>().unwrap().version(app.world.str(m.0)).unwrap();
    let was = version(&app, old);
    app.world.insert(c, Leg { height: 1.0 });
    app.update(0.0, false);
    assert_eq!((mesh(&app, c), models(&app.world)), (mesh(&app, a), 1));
    // The name is used again, for something else.
    app.world.insert(a, Leg { height: 5.0 });
    app.update(0.0, false);
    assert_eq!(mesh(&app, a), old);
    assert_ne!(version(&app, old), was);
    // And back.
    app.world.restore(&before);
    app.update(0.0, false);
    assert_eq!((mesh(&app, a), models(&app.world)), (mesh(&app, b), 2));
    let m = app.world.resource::<Models>().unwrap();
    assert_eq!(m.solid(&app.world, app.world.str(mesh(&app, c).0)).unwrap(), Leg { height: 2.0 }.solid());

    app.world.remove::<Leg>(a);
    app.world.despawn(b);
    app.update(0.0, false);
    assert!(!app.world.has::<ModelMesh>(a));
    assert_eq!(models(&app.world), 1);
}

#[test]
fn animated_models_do_not_pile_up() {
    let mut app = app();
    let e = app.world.spawn(Table::default());
    for _ in 0..50 {
        app.update(0.01, true);
    }
    assert!(app.world.has::<MeshRenderer>(e), "required by a body");
    assert_eq!(models(&app.world), 1);
    let names = (0..99).filter(|i| app.world.asset(&format!("model:{i}")).0.0 < app.world.asset("never used").0.0);
    assert!(names.count() <= 2);
}

#[test]
fn the_first_of_two_wins_and_panics_are_caught() {
    let mut app = app();
    let e = app.world.spawn((Table::default(), Leg::default(), MeshRenderer::default()));
    app.update(0.0, false);
    let leg = app.world.id_of::<Leg>().unwrap() as u32;
    assert_eq!(app.world.get::<ModelMesh>(e).unwrap().component, leg);
    app.world.remove::<Leg>(e);
    app.update(0.0, false);
    app.update(0.0, false);
    assert!(app.world.get::<ModelMesh>(e).is_some_and(|m| m.component != leg));

    let bad = app.world.spawn((Bad::default(), MeshRenderer::default()));
    app.update(0.0, false);
    let r = app.world.resource::<Models>().unwrap().solid(&app.world, path(&app.world, bad));
    assert_eq!(r.unwrap_err(), "the body of Bad panicked");
}

#[test]
fn baked_names_do_not_depend_on_the_run() {
    let name = |first: Leg| {
        let mut app = app();
        app.world.spawn(first);
        let e = app.world.spawn((Leg { height: 3.0 }, MeshRenderer::default()));
        app.update(0.0, false);
        app.world.resource::<Models>().unwrap().baked_path(&app.world, path(&app.world, e)).unwrap()
    };
    assert_eq!(name(Leg::default()), name(Leg { height: 3.0 }));
}

#[test]
fn randomness_repeats() {
    let mut r = [Random::new(1), Random::new(1), Random::new(2)];
    let v = r.each_mut().map(|r| (0..1000).map(|_| r.range(2.0, 4.0)).collect::<Vec<_>>());
    assert_eq!(v[0], v[1]);
    assert_ne!(v[0], v[2]);
    assert!(v[0].iter().all(|x| (2.0..=4.0).contains(x)) && (v[0].iter().sum::<f32>() / 1000.0 - 3.0).abs() < 0.1);
    let n = |x| noise(vec3(x, 0.3, -7.7));
    assert!((0..1000).all(|i| n(i as f32 * 0.1).abs() <= 1.0 && (n(i as f32 * 0.1) - n(i as f32 * 0.1 + 1e-3)).abs() < 0.01));
}
