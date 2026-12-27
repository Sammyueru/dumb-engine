use dumb_engine::*;

component! {
    /// Rolls a body around with WASD, the arrow keys or the left stick.
    pub struct Player { pub force: f32 = 6000.0, pub jump: f32 = 2600.0 }

    /// Turns around an axis, in radians per second.
    pub struct Spin { pub speed: f32 = 1.0, pub axis: Vec3 = Vec3::Y }
}

pub fn setup(app: &mut App) {
    app.register::<Player>().register::<Spin>();
    app.add_system(Stage::Update, "player", player);
    app.add_system(Stage::Update, "spin", spin);
}
dumb_engine::export_module!(setup);

fn player(w: &mut World) {
    let (dir, jump) = (w.input().movement(), w.input().key_pressed(Key::Space));
    let players: Vec<(Entity, Player, Vec3)> = w.query::<(Entity, &Player, &GlobalTransform)>().iter().map(|(e, p, g)| (e, *p, g.t)).collect();
    for (e, p, at) in players {
        w.push(e, Push::Force(vec3(dir.x, 0.0, -dir.y) * p.force));
        // Start the ray below the ball, so it does not hit itself.
        if jump && w.raycast(at - Vec3::Y * 0.52, Vec3::NEG_Y * 0.2).is_some() {
            w.push(e, Push::Impulse(Vec3::Y * p.jump));
        }
    }
}

fn spin(w: &mut World) {
    let dt = w.dt();
    w.query_mut::<(&mut Transform, &Spin)>().for_each(|(t, s)| t.rotation = Quat::from_axis_angle(s.axis.normalize_or(Vec3::Y), s.speed * dt) * t.rotation);
}
