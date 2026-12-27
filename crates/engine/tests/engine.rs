use dumb_engine::*;

fn world() -> World {
    App::new().world
}

#[test]
fn scene_roundtrip() {
    let mut w = world();
    let name = Name { value: w.intern("Big \"Box\" \\ é\n") };
    let mesh = w.asset("builtin:cube");
    let a = w.spawn((name, Transform::at(1.0, -0.1, 1e-7), MeshRenderer { mesh, metallic: 0.1, ..Default::default() }));
    let b = w.spawn((Transform::default(), Parent { entity: a }, RigidBody { kind: BodyKind::Kinematic, lock_rotation: true, ..Default::default() }));
    w.spawn((Transform::default(), Generated::default()));
    let s = save_scene(&w, None);
    let mut w2 = world();
    let (es, warn) = load_scene(&mut w2, &s).unwrap();
    assert!(warn.is_empty(), "{warn:?}");
    assert_eq!(es.len(), 2, "generated entities are not saved");
    assert_eq!(save_scene(&w2, None), s);
    assert_eq!(w2.name(es[0]), w.name(a));
    assert_eq!(w2.get::<Parent>(es[1]).unwrap().entity, es[0]);
    assert_eq!(w2.get::<RigidBody>(es[1]), w.get::<RigidBody>(b));
    assert!(s.contains("\nTransform\n"), "defaults are omitted:\n{s}");
}

#[test]
fn unknown_components_survive_and_resolve() {
    let src = "dumbscene 1\n@1\nTransform\n@2\nMystery hp=5 target=@1\n";
    let mut w = world();
    let (es, warn) = load_scene(&mut w, src).unwrap();
    assert_eq!(warn.len(), 1);
    mod later {
        use dumb_engine::*;
        component! { pub struct Mystery { pub hp: i32 = 1, pub target: Entity = Entity::NONE } }
    }
    w.register::<later::Mystery>();
    resolve_unknown(&mut w);
    assert_eq!(*w.get::<later::Mystery>(es[1]).unwrap(), later::Mystery { hp: 5, target: es[0] });
}

#[test]
fn unknown_components_are_saved_back() {
    let src = "dumbscene 1\n@5\nTransform\n@9\nMystery hp=5 target=@5\n";
    let mut w = world();
    load_scene(&mut w, src).unwrap();
    assert_eq!(save_scene(&w, None), src, "ids are kept");
}

#[test]
fn bad_scenes_do_not_panic() {
    for s in ["", "x", "dumbscene 9", "dumbscene 1\nTransform", "dumbscene 1\n@x", "dumbscene 1\n@1\n@1"] {
        assert!(load_scene(&mut world(), s).is_err(), "{s:?}");
    }
    for l in ["Transform position=1,2", "Transform position", "Transform nope=1", "Name value=\"", "Camera projection=Fish", "Camera priority=1.5"] {
        let (_, warn) = load_scene(&mut world(), &format!("dumbscene 1\n@1\n{l}")).unwrap();
        assert_eq!(warn.len(), 1, "{l}");
    }
}

#[test]
fn hierarchy_propagates() {
    let mut app = App::new();
    let w = &mut app.world;
    let a = w.spawn(Transform::at(1.0, 0.0, 0.0).with_scale(Vec3::splat(2.0)));
    let b = w.spawn((Transform::at(1.0, 0.0, 0.0), Parent { entity: a }));
    let c = w.spawn((Transform::at(0.0, 1.0, 0.0), Parent { entity: b }));
    app.update(0.01, false);
    let at = |app: &App, e| app.world.get::<GlobalTransform>(e).unwrap().t;
    assert_eq!(at(&app, c), vec3(3.0, 2.0, 0.0));
    app.world.get_mut::<Transform>(a).unwrap().position.x = 5.0;
    app.update(0.01, false);
    assert_eq!(at(&app, c), vec3(7.0, 2.0, 0.0));
    set_world_affine(&mut app.world, c, Affine3A::from_translation(vec3(9.0, 9.0, 9.0)));
    app.update(0.01, false);
    assert!(at(&app, c).distance(vec3(9.0, 9.0, 9.0)) < 1e-5);
    // Cycles must not hang.
    app.world.insert(a, Parent { entity: c });
    app.update(0.01, false);
}

#[test]
fn idle_frames_write_nothing() {
    let mut app = App::new();
    app.world.spawn(Transform::default());
    app.update(0.01, false);
    app.update(0.01, false);
    let v = app.world.version();
    app.update(0.01, false);
    assert!(!app.world.changed_since::<GlobalTransform>(v));
}

#[test]
fn fixed_steps_and_input_edges() {
    let mut app = App::new();
    app.world.insert_resource((0u32, 0u32));
    app.add_system(Stage::FixedUpdate, "f", |w| w.resource_mut::<(u32, u32)>().unwrap().0 += 1);
    app.add_system(Stage::Update, "u", |w| if w.input().key_pressed(Key::Space) { w.resource_mut::<(u32, u32)>().unwrap().1 += 1 });
    app.world.resource_mut::<Input>().unwrap().keys.set(Key::Space as u32, true);
    for _ in 0..61 { app.update(1.0 / 60.0, true); }
    let r = *app.world.resource::<(u32, u32)>().unwrap();
    assert!((60..=61).contains(&r.0), "{r:?}");
    assert_eq!(r.1, 1, "pressed is true for one frame");
    assert_eq!(Key::from_name("w"), Some(Key::KeyW));
}

#[test]
fn hands_pinch_and_fist() {
    let mut j = [Pose::default(); joint::COUNT];
    let set = |j: &mut [Pose; joint::COUNT], i: usize, p: Vec3| j[i].position = p;
    set(&mut j, joint::WRIST, vec3(0.0, 0.0, 0.08));
    set(&mut j, joint::INDEX_PROXIMAL, vec3(0.0, 0.0, -0.03));
    for (i, t) in [joint::INDEX_TIP, joint::MIDDLE_TIP, joint::RING_TIP, joint::LITTLE_TIP].into_iter().enumerate() {
        set(&mut j, t, vec3(i as f32 * 0.02, 0.0, -0.11));
    }
    set(&mut j, joint::THUMB_TIP, vec3(-0.07, 0.0, -0.03));
    let open = XrHandState::from_joints(j);
    assert!(open.select < 0.1 && open.grab < 0.1, "{open:?}");
    assert!(open.aim.forward().dot(Vec3::NEG_Z) > 0.99);
    set(&mut j, joint::THUMB_TIP, vec3(-0.01, 0.0, -0.11));
    let pinch = XrHandState::from_joints(j);
    assert!(pinch.select > 0.9 && pinch.grab < 0.1, "{pinch:?}");
    for t in [joint::INDEX_TIP, joint::MIDDLE_TIP, joint::RING_TIP, joint::LITTLE_TIP] { set(&mut j, t, vec3(0.0, -0.03, 0.0)); }
    let fist = XrHandState::from_joints(j);
    assert!(fist.grab > 0.9 && fist.select < 0.2, "{fist:?}");
}

#[test]
fn sprite_animation_frames() {
    let a = |mode, count, time| SpriteAnimation { columns: 4, rows: 2, first: 1, count, fps: 10.0, mode, time, ..Default::default() }.frames(8);
    assert_eq!(a(Playback::Loop, 0, 0.71).0, 1);
    assert_eq!(a(Playback::Loop, 3, 0.25), (3, 1, a(Playback::Loop, 3, 0.25).2));
    assert_eq!(a(Playback::Once, 3, 99.0), (3, 3, a(Playback::Once, 3, 99.0).2));
    assert_eq!((0..6).map(|i| a(Playback::PingPong, 3, i as f32 * 0.1 + 0.05).0).collect::<Vec<_>>(), [1, 2, 3, 2, 1, 2]);
    let s = SpriteAnimation { columns: 4, rows: 2, first: 5, count: 1, ..Default::default() };
    assert_eq!(s.cell(Vec2::ZERO, Vec2::ONE), (vec2(0.25, 0.5), vec2(0.5, 1.0)));
    assert_eq!(SpriteAnimation { columns: 0, rows: -3, first: 9, count: -1, fps: -1.0, ..Default::default() }.frames(1).0, 0);
}
