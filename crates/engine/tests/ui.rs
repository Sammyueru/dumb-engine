use dumb_engine::*;

behavior! {
    struct Counter { clicks: i32, changes: i32 }
    impl Counter {
        fn ui_click() { self.clicks += 1; }
        fn ui_change() { self.changes += 1; }
    }
}

/// An app with a canvas of 400 x 200 units, shown at twice the size.
fn app() -> (App, Entity) {
    let mut app = App::new();
    app.add_behavior::<Counter>();
    app.world.resource_mut::<Input>().unwrap().viewport = vec2(800.0, 400.0);
    let canvas = app.world.spawn((Transform::default(), UiCanvas { size: vec2(400.0, 200.0), ..Default::default() }));
    (app, canvas)
}
fn step(app: &mut App) {
    app.update(0.01, true);
}
fn rect(app: &App, e: Entity) -> [f32; 4] {
    let p = app.world.get::<UiPlace>(e).unwrap();
    [p.min.x, p.min.y, p.size.x, p.size.y]
}
/// Moves the mouse to a point in units, and presses or lets go.
fn mouse(app: &mut App, x: f32, y: f32, down: bool) {
    let i = app.world.resource_mut::<Input>().unwrap();
    i.cursor = vec2(x, y) * 2.0;
    i.mouse.set(0, down);
    step(app);
}
fn click(app: &mut App, x: f32, y: f32) {
    mouse(app, x, y, true);
    mouse(app, x, y, false);
}
fn small(x: UiAlign, y: UiAlign) -> UiBox {
    UiBox { x, y, size: vec2(100.0, 20.0), ..Default::default() }
}

#[test]
fn boxes_align() {
    let (mut app, entity) = app();
    let mut add = |b: UiBox| app.world.spawn((Parent { entity }, UiBox { offset: vec2(10.0, 5.0), ..b }));
    let all = [add(small(UiAlign::Start, UiAlign::End)), add(small(UiAlign::Center, UiAlign::Center)), add(small(UiAlign::End, UiAlign::Fill))];
    step(&mut app);
    assert_eq!(all.map(|e| rect(&app, e)), [[10.0, 175.0, 100.0, 20.0], [160.0, 95.0, 100.0, 20.0], [290.0, 5.0, 100.0, 190.0]]);
    // A wider window gives more room on that side only.
    app.world.resource_mut::<Input>().unwrap().viewport = vec2(1200.0, 400.0);
    step(&mut app);
    assert_eq!((rect(&app, entity), rect(&app, all[2])[0]), ([0.0, 0.0, 600.0, 200.0], 490.0));
    // Hidden boxes are nowhere, and neither is what is in them.
    let inner = app.world.spawn((Parent { entity: all[1] }, UiBox::default()));
    step(&mut app);
    assert!(app.world.has::<UiPlace>(inner));
    app.world.get_mut::<UiBox>(all[1]).unwrap().visible = false;
    step(&mut app);
    assert!(!app.world.has::<UiPlace>(inner) && !app.world.has::<UiPlace>(all[1]));
}

#[test]
fn stacks_share_their_room() {
    let (mut app, entity) = app();
    app.world.insert(entity, UiStack { flow: UiFlow::Row, gap: 10.0, padding: 20.0, align: UiAlign::Center });
    let mut add = |order, grow| app.world.spawn((Parent { entity }, UiBox { order, grow, ..small(UiAlign::Fill, UiAlign::Start) }));
    let (b, a) = (add(1, 0.0), add(0, 0.0));
    step(&mut app);
    assert_eq!([a, b].map(|e| rect(&app, e)), [[95.0, 20.0, 100.0, 20.0], [205.0, 20.0, 100.0, 20.0]]);
    app.world.get_mut::<UiBox>(b).unwrap().grow = 2.0;
    step(&mut app);
    assert_eq!([a, b].map(|e| rect(&app, e)), [[20.0, 20.0, 100.0, 20.0], [130.0, 20.0, 250.0, 20.0]]);
    app.world.get_mut::<UiBox>(b).unwrap().grow = 0.0;
    app.world.get_mut::<UiStack>(entity).unwrap().align = UiAlign::Fill;
    step(&mut app);
    assert_eq!(rect(&app, b)[0], 280.0);
}

#[test]
fn clicks_reach_what_is_on_top() {
    let (mut app, entity) = app();
    let place = small(UiAlign::Start, UiAlign::Start);
    let button = app.world.spawn((Parent { entity }, place, UiPanel::default(), UiButton::default(), Counter::default()));
    // Something in the button does not get in its way.
    app.world.spawn((Parent { entity: button }, small(UiAlign::Fill, UiAlign::Fill), UiPanel::default()));
    step(&mut app);
    let clicks = |app: &App| app.world.get::<Counter>(button).unwrap().clicks;
    mouse(&mut app, 50.0, 10.0, false);
    assert!(app.world.ui().hovered == button && app.world.ui().over);
    click(&mut app, 50.0, 10.0);
    assert_eq!(clicks(&app), 1);
    step(&mut app);
    assert_eq!(clicks(&app), 1, "once");
    // Let go somewhere else, and pressed somewhere else.
    mouse(&mut app, 50.0, 10.0, true);
    mouse(&mut app, 50.0, 100.0, false);
    assert!(!app.world.ui().over);
    mouse(&mut app, 50.0, 100.0, true);
    mouse(&mut app, 50.0, 10.0, false);
    assert_eq!(clicks(&app), 1);
    // Behind a panel, and turned off.
    let cover = app.world.spawn((Parent { entity }, place, UiPanel::default()));
    step(&mut app);
    click(&mut app, 50.0, 10.0);
    app.world.despawn(cover);
    app.world.get_mut::<UiButton>(button).unwrap().enabled = false;
    step(&mut app);
    click(&mut app, 50.0, 10.0);
    assert_eq!(clicks(&app), 1);
    // Fingers do the same.
    app.world.get_mut::<UiButton>(button).unwrap().enabled = true;
    app.world.resource_mut::<Input>().unwrap().touches = vec![Touch { id: 7, position: vec2(100.0, 20.0), began: true }];
    step(&mut app);
    app.world.resource_mut::<Input>().unwrap().touches.clear();
    step(&mut app);
    assert_eq!(clicks(&app), 2);
}

#[test]
fn toggles_sliders_and_scrolling() {
    let (mut app, entity) = app();
    let toggle = app.world.spawn((Parent { entity }, small(UiAlign::Start, UiAlign::Start), UiToggle::default(), Counter::default()));
    let slider = app.world.spawn((Parent { entity }, small(UiAlign::Start, UiAlign::End), UiSlider { min: 10.0, max: 20.0, step: 5.0, ..Default::default() }, Counter::default()));
    let list = app.world.spawn((Parent { entity }, UiBox { size: vec2(100.0, 50.0), ..small(UiAlign::End, UiAlign::Fill) }, UiStack { gap: 0.0, ..Default::default() }, UiScroll::default()));
    let rows: Vec<Entity> = (0..20).map(|_| app.world.spawn((Parent { entity: list }, small(UiAlign::Fill, UiAlign::Start), UiButton::default(), Counter::default()))).collect();
    step(&mut app);
    click(&mut app, 10.0, 10.0);
    assert!(app.world.get::<UiToggle>(toggle).unwrap().on);
    assert_eq!(*app.world.get::<Counter>(toggle).unwrap(), Counter { clicks: 1, changes: 1 });

    let value = |app: &App| app.world.get::<UiSlider>(slider).unwrap().value;
    mouse(&mut app, 52.0, 190.0, true);
    assert_eq!(value(&app), 15.0);
    mouse(&mut app, 390.0, 30.0, true); // still held, though not on it
    assert_eq!(value(&app), 20.0);
    mouse(&mut app, 390.0, 30.0, false);
    assert_eq!(app.world.get::<Counter>(slider).unwrap().changes, 2);

    // Dragging a row scrolls and does not click. Neither goes further than the end.
    let position = |app: &App| app.world.get::<UiScroll>(list).unwrap().position;
    mouse(&mut app, 350.0, 150.0, true);
    mouse(&mut app, 350.0, 110.0, true);
    mouse(&mut app, 350.0, 110.0, false);
    assert_eq!(position(&app), 40.0);
    assert!(rows.iter().all(|r| app.world.get::<Counter>(*r).unwrap().clicks == 0));
    click(&mut app, 350.0, 10.0);
    assert_eq!(app.world.get::<Counter>(rows[2]).unwrap().clicks, 1);
    app.world.resource_mut::<Input>().unwrap().scroll = vec2(0.0, -100.0);
    step(&mut app);
    assert_eq!(position(&app), 200.0);
}

#[test]
fn typing() {
    let (mut app, entity) = app();
    let field = app.world.spawn((Parent { entity }, small(UiAlign::Start, UiAlign::Start), UiInput { limit: 3, ..Default::default() }, Text::default(), Counter::default()));
    step(&mut app);
    let keys = |app: &mut App, s: &str| {
        let i = app.world.resource_mut::<Input>().unwrap();
        i.text = s.into();
        i.keys.set(Key::KeyW as u32, true);
        step(app);
    };
    let text = |app: &App| app.world.str(app.world.get::<Text>(field).unwrap().value).to_string();
    keys(&mut app, "x");
    assert_eq!(text(&app), "");
    assert!(app.world.input().key(Key::KeyW));
    click(&mut app, 10.0, 10.0);
    assert_eq!(app.world.ui().focused, field);
    keys(&mut app, "aé\u{8}\u{1b}bcd");
    assert_eq!(text(&app), "abc");
    assert!(!app.world.input().key(Key::KeyW), "keys are for the field");
    keys(&mut app, "\u{8}\u{8}\u{8}\u{8}ok\nmore");
    assert_eq!((text(&app), app.world.ui().focused), ("ok".into(), Entity::NONE));
    assert_eq!(*app.world.get::<Counter>(field).unwrap(), Counter { clicks: 1, changes: 2 });
}

/// A right hand that points along -Z.
fn hand(app: &mut App, at: Vec3, source: HandSource, select: f32) {
    let aim = Pose { position: at, ..Default::default() };
    let joints = (source == HandSource::Hands).then_some([aim; joint::COUNT]);
    let xr = &mut app.world.resource_mut::<Input>().unwrap().xr;
    xr.active = true;
    xr.hands[1] = XrHandState { source, aim, grip: aim, select, joints, ..Default::default() };
    step(app);
}

#[test]
fn hands_point_and_poke() {
    let mut app = App::new();
    app.add_behavior::<Counter>();
    app.world.spawn((Transform::default(), XrOrigin::default()));
    let entity = app.world.spawn((Transform::at(0.0, 1.0, -1.0), UiCanvas { space: UiSpace::Spatial, size: vec2(400.0, 200.0), ..Default::default() }));
    let button = app.world.spawn((Parent { entity }, small(UiAlign::Center, UiAlign::Start), UiButton::default(), Counter::default()));
    let clicks = |app: &App| app.world.get::<Counter>(button).unwrap().clicks;
    step(&mut app);
    // The button is 9 cm above the middle.
    let there = |z| vec3(0.0, 1.09, z);
    hand(&mut app, there(0.0), HandSource::Controller, 0.0);
    assert_eq!(app.world.ui().hovered, button);
    hand(&mut app, there(0.0), HandSource::Controller, 1.0);
    hand(&mut app, there(0.0), HandSource::Controller, 0.0);
    assert_eq!(clicks(&app), 1);
    // From behind there is nothing to use.
    hand(&mut app, there(-2.0), HandSource::Controller, 0.0);
    assert!(!app.world.ui().over);
    for z in [-0.97, -1.01, -0.97] {
        hand(&mut app, there(z), HandSource::Hands, 0.0);
    }
    assert_eq!(clicks(&app), 2, "a finger");
}

#[test]
fn a_hud_follows_the_head() {
    let mut app = App::new();
    app.world.spawn((Transform::at(5.0, 0.0, 0.0), XrOrigin::default()));
    let hud = app.world.spawn((Transform::default(), UiCanvas { distance: 2.0, ..Default::default() }));
    let look = |app: &mut App, yaw: f32| {
        let xr = &mut app.world.resource_mut::<Input>().unwrap().xr;
        (xr.active, xr.head) = (true, Pose { position: vec3(0.0, 1.6, 0.0), rotation: Quat::from_rotation_y(yaw) });
    };
    look(&mut app, 0.0);
    step(&mut app);
    step(&mut app);
    let at = |app: &App| Vec3::from(world_affine(&app.world, hud).translation);
    assert!(at(&app).abs_diff_eq(vec3(5.0, 1.6, -2.0), 1e-3), "{}", at(&app));
    look(&mut app, std::f32::consts::FRAC_PI_2);
    step(&mut app);
    assert!(at(&app).x > 4.5, "not at once");
    (0..300).for_each(|_| step(&mut app));
    assert!(at(&app).abs_diff_eq(vec3(3.0, 1.6, 0.0), 1e-2), "{}", at(&app));
}

#[test]
fn spatial_canvases_can_be_clicked_from_a_window() {
    let (mut app, _) = app();
    app.world.spawn((Transform::at(0.0, 0.0, 2.0), Camera { fov: 90.0, ..Default::default() }));
    let entity = app.world.spawn((Transform::default().with_scale(Vec3::splat(10.0)), UiCanvas { space: UiSpace::Spatial, size: vec2(400.0, 200.0), ..Default::default() }));
    let button = app.world.spawn((Parent { entity }, small(UiAlign::End, UiAlign::Center), UiButton::default()));
    step(&mut app);
    // It is from 1 to 2 metres on the right, 2 metres away, so half of that from the middle in halves of the height.
    let cursor = |app: &mut App, x: f32| {
        app.world.resource_mut::<Input>().unwrap().cursor = vec2(400.0 + 200.0 * x, 200.0);
        step(app);
        app.world.ui().hovered
    };
    assert_eq!([0.45, 0.55, 0.95, 1.05].map(|x| cursor(&mut app, x)), [Entity::NONE, button, button, Entity::NONE]);
}

#[test]
fn themes_apply_to_what_is_below() {
    let (mut app, entity) = app();
    let red = UiTheme { accent: Color::rgb(1.0, 0.0, 0.0), ..Default::default() };
    let panel = app.world.spawn((Parent { entity }, UiBox::default(), red, UiPanel { fill: UiFill::Accent, ..Default::default() }));
    let label = app.world.spawn((Parent { entity: panel }, UiBox::default(), Text::default()));
    let other = app.world.spawn((Parent { entity }, UiBox::default(), Text::default()));
    step(&mut app);
    let place = |app: &App, e| *app.world.get::<UiPlace>(e).unwrap();
    assert_eq!((UiTheme::of(&app.world, &place(&app, label)), place(&app, label).on), (red, UiFill::Accent));
    assert_eq!((UiTheme::of(&app.world, &place(&app, other)), place(&app, other).on), (UiTheme::default(), UiFill::Surface));
    app.world.insert_resource(UiTheme::light());
    assert_eq!(UiTheme::of(&app.world, &place(&app, other)), UiTheme::light());
}

#[test]
fn odd_values_do_no_harm() {
    let (mut app, entity) = app();
    let bad = [f32::NAN, f32::INFINITY, -1e30, 0.0];
    for v in bad {
        app.world.insert(entity, UiCanvas { size: Vec2::splat(v), ..Default::default() });
        app.world.insert(entity, UiStack { gap: v, padding: v, ..Default::default() });
        app.world.insert(entity, UiScroll { position: v });
        app.world.spawn((Parent { entity }, UiBox { size: Vec2::splat(v), offset: Vec2::splat(v), grow: v, ..Default::default() }, UiSlider { min: v, max: v, step: v, ..Default::default() }));
        click(&mut app, 100.0, 50.0);
    }
    // Canvases in boxes of each other.
    let a = app.world.spawn((Transform::default(), UiCanvas::default(), UiBox::default()));
    let b = app.world.spawn((UiCanvas::default(), UiBox::default(), Parent { entity: a }));
    app.world.insert(a, Parent { entity: b });
    step(&mut app);
    step(&mut app);
}
