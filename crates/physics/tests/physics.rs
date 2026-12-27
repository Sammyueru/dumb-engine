use dumb_engine::*;

fn app() -> App {
    let mut a = App::new();
    dumb_physics::install(&mut a);
    a
}
fn run(a: &mut App, secs: f32) {
    for _ in 0..(secs * 60.0) as u32 { a.update(1.0 / 60.0, true); }
}
fn y(a: &App, e: Entity) -> f32 { a.world.get::<Transform>(e).unwrap().position.y }

#[test]
fn box3d_shapes_rest_on_floor() {
    let mut a = app();
    let floor = a.world.spawn((Transform::at(0.0, -0.5, 0.0), Collider { size: vec3(50.0, 1.0, 50.0), ..Default::default() }));
    let mut es = vec![];
    for (i, (shape, rest)) in [(Shape::Box, 0.5), (Shape::Sphere, 0.5), (Shape::Capsule, 1.0)].into_iter().enumerate() {
        let size = if shape == Shape::Capsule { vec3(1.0, 2.0, 1.0) } else { Vec3::ONE };
        es.push((a.world.spawn((Transform::at(i as f32 * 4.0, 3.0, 0.0), Collider { shape, size, ..Default::default() }, RigidBody { lock_rotation: true, ..Default::default() })), rest));
    }
    run(&mut a, 3.0);
    for (e, rest) in es { assert!((y(&a, e) - rest).abs() < 0.03, "{} vs {rest}", y(&a, e)); }
    let hit = a.world.raycast(vec3(20.0, 5.0, 20.0), vec3(0.0, -10.0, 0.0)).unwrap();
    assert_eq!(hit.entity, floor);
    assert!(hit.point.y.abs() < 1e-3 && hit.normal.y > 0.99);
}

#[test]
fn box2d_shapes_rest_on_floor() {
    let mut a = app();
    a.world.spawn((Transform::at(0.0, -0.5, 0.0), Collider2D { size: vec2(50.0, 1.0), ..Default::default() }));
    let mut es = vec![];
    for (i, (shape, rest)) in [(Shape2D::Box, 0.5), (Shape2D::Circle, 0.5), (Shape2D::Capsule, 1.0)].into_iter().enumerate() {
        let size = if shape == Shape2D::Capsule { vec2(1.0, 2.0) } else { Vec2::ONE };
        es.push((a.world.spawn((Transform::at(i as f32 * 4.0, 3.0, -7.0), Collider2D { shape, size, ..Default::default() }, RigidBody2D { lock_rotation: true, ..Default::default() })), rest));
    }
    run(&mut a, 3.0);
    for (e, rest) in es {
        assert!((y(&a, e) - rest).abs() < 0.03, "{} vs {rest}", y(&a, e));
        assert_eq!(a.world.get::<Transform>(e).unwrap().position.z, -7.0, "depth is preserved");
    }
    assert!(a.world.raycast2d(vec2(20.0, 5.0), vec2(0.0, -10.0)).is_some());
}

#[test]
fn events_forces_and_teleport() {
    let mut a = app();
    a.world.spawn((Transform::at(0.0, -0.5, 0.0), Collider { size: vec3(50.0, 1.0, 50.0), ..Default::default() }));
    let zone = a.world.spawn((Transform::at(0.0, 2.0, 0.0), Collider { sensor: true, ..Default::default() }));
    let ball = a.world.spawn((Transform::at(0.0, 5.0, 0.0), Collider { shape: Shape::Sphere, density: 1.0, ..Default::default() }, RigidBody::default(), Velocity::default()));
    a.world.insert_resource(Vec::<Collision>::new());
    a.add_system(Stage::Update, "collect", |w| { let b = w.resource::<Collisions>().unwrap().began.clone(); w.resource_mut::<Vec<Collision>>().unwrap().extend(b); });
    run(&mut a, 0.5);
    assert!(a.world.get::<Velocity>(ball).unwrap().linear.y < -3.0, "velocity is written back");
    run(&mut a, 1.5);
    let ev = a.world.resource::<Vec<Collision>>().unwrap();
    assert!(ev.iter().any(|c| c.sensor && c.a == zone && c.b == ball), "{ev:?}");
    assert!(ev.iter().any(|c| !c.sensor), "{ev:?}");
    a.world.push(ball, Push::Impulse(vec3(0.0, 5.0, 0.0)));
    run(&mut a, 0.2);
    assert!(y(&a, ball) > 1.0);
    a.world.get_mut::<Transform>(ball).unwrap().position = vec3(9.0, 20.0, 0.0);
    run(&mut a, 0.1);
    assert!(y(&a, ball) > 18.0 && a.world.get::<Transform>(ball).unwrap().position.x > 8.9);
    a.world.despawn(ball);
    run(&mut a, 0.1);
}

#[test]
fn kinematic_pushes_dynamic_and_rebuilds() {
    let mut a = app();
    a.world.set_gravity(Vec3::ZERO);
    let k = a.world.spawn((Transform::at(-2.0, 0.0, 0.0), Collider::default(), RigidBody { kind: BodyKind::Kinematic, ..Default::default() }));
    let d = a.world.spawn((Transform::default(), Collider::default(), RigidBody::default()));
    a.add_system(Stage::FixedUpdate, "move", move |w| { let dt = w.dt(); w.get_mut::<Transform>(k).unwrap().position.x += 2.0 * dt; });
    run(&mut a, 1.5);
    assert!(a.world.get::<Transform>(d).unwrap().position.x > 1.5);
    a.world.get_mut::<Transform>(d).unwrap().scale = Vec3::splat(2.0);
    a.world.get_mut::<Collider>(d).unwrap().shape = Shape::Sphere;
    run(&mut a, 0.2);
    assert_eq!(a.world.get::<Transform>(d).unwrap().scale, Vec3::splat(2.0));
}

#[test]
fn play_stop_restores_exactly() {
    let mut a = app();
    let e = a.world.spawn((Transform::at(0.0, 5.0, 0.0), Collider::default(), RigidBody::default()));
    let snap = a.world.snapshot();
    for _ in 0..3 {
        run(&mut a, 0.5);
        assert!(y(&a, e) < 4.5);
        a.world.restore(&snap);
        dumb_physics::reset(&mut a.world);
        assert_eq!(y(&a, e), 5.0);
    }
}

/// What another machine simulates follows the network, but still pushes things here.
#[test]
fn remote_bodies_are_not_pushed() {
    let mut a = app();
    let e = a.world.spawn((Transform::at(0.0, 5.0, 0.0), Collider::default(), RigidBody::default(), Velocity::default(), Remote {}));
    let flat = a.world.spawn((Transform::at(9.0, 5.0, 0.0), Collider2D::default(), RigidBody2D::default(), Remote {}));
    let ball = a.world.spawn((Transform::at(0.0, 7.0, 0.0), Collider::default(), RigidBody::default()));
    run(&mut a, 2.0);
    assert_eq!((y(&a, e), y(&a, flat)), (5.0, 5.0));
    assert!((y(&a, ball) - 6.0).abs() < 0.05, "it rests on top: {}", y(&a, ball));
    a.world.remove::<Remote>(e);
    run(&mut a, 1.0);
    assert!(y(&a, e) < 3.0, "falls once it is ours");
}
