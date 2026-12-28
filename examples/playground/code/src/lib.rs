//! A small multiplayer playground. H hosts a game and prints a ticket; start a second copy with that
//! ticket in the environment variable DUMB_TICKET to join. L switches the language.

use dumb_engine::*;

behavior! {
    namespace playground;

    /// Rolls a body around with WASD, the arrow keys or the left stick.
    pub struct Player { pub force: f32 = 6000.0, pub jump: f32 = 2600.0 }

    impl Player {
        fn update() {
            if !self.world.is_mine(self.entity) {
                return; // somebody else's ball
            }
            let (dir, jump) = (self.world.input().movement(), self.world.input().key_pressed(Key::Space));
            self.world.push(self.entity, Push::Force(vec3(dir.x, 0.0, -dir.y) * self.force));
            // Start the ray below the ball, so it does not hit itself.
            if jump && self.world.raycast(self.transform.position - Vec3::Y * 0.52, Vec3::NEG_Y * 0.2).is_some() {
                self.world.push(self.entity, Push::Impulse(Vec3::Y * self.jump));
            }
        }
    }

    /// Turns around an axis, in radians per second.
    pub struct Spin { pub speed: f32 = 1.0, pub axis: Vec3 = Vec3::Y }

    impl Spin {
        fn update(delta: f32) {
            let turn = Quat::from_axis_angle(self.axis.normalize_or(Vec3::Y), self.speed * delta);
            self.transform.rotation = (turn * self.transform.rotation).normalize();
        }
    }
}

// Plain components and systems, for what is not about one entity by itself.
component! {
    namespace playground;

    /// Worth points when a player touches it. Then it moves elsewhere.
    pub struct Pickup { pub points: i32 = 1 }
    /// Kept by the host, seen by everyone.
    pub struct Score { pub points: i32 = 0 }
}

pub fn setup(app: &mut App) {
    app.add_behavior::<Player>().add_behavior::<Spin>();
    app.register::<Pickup>().register::<Score>();
    app.add_system(Stage::Start, "join", join);
    app.add_system(Stage::Update, "session", session);
    app.add_system(Stage::Update, "pickups", pickups);
}
dumb_engine::export_module!(setup);

fn join(w: &mut World) {
    if let Ok(ticket) = std::env::var("DUMB_TICKET") {
        w.join(&ticket);
    }
}

fn session(w: &mut World) {
    if w.input().key_pressed(Key::KeyH) && w.net().status == NetStatus::Offline {
        w.host(HostConfig::default());
    }
    if w.input().key_pressed(Key::KeyL) {
        let next = if w.language() == "nl" { "en" } else { "nl" };
        w.set_language(next);
        let hello = w.tr("hello").to_string();
        w.log(Level::Info, hello);
    }
    if w.net().status != NetStatus::Host {
        return;
    }
    // A ball for everyone who joins. It is theirs to move, and goes when they do.
    for peer in w.net().joined.clone() {
        let ball = w.instantiate("scenes/ball.scene", Transform::at(peer as f32 * 1.5, 1.0, 3.0));
        w.set_owner(ball, peer);
    }
}

fn pickups(w: &mut World) {
    if !w.is_host() {
        return; // the host decides who gets points
    }
    let hits: Vec<Collision> = w.resource::<Collisions>().map_or(vec![], |c| c.began.clone());
    for (a, b) in hits.iter().flat_map(|c| [(c.a, c.b), (c.b, c.a)]) {
        if let (Some(p), Some(_)) = (w.get::<Pickup>(a).copied(), w.get::<Player>(b)) {
            let mut s = w.get::<Score>(b).copied().unwrap_or_default();
            s.points += p.points;
            w.insert(b, s);
            let said = w.tr_count("points", s.points as i64);
            w.log(Level::Info, said);
            // Somewhere else on the floor, from the clock.
            let t = w.time().elapsed as f32 * 7.0;
            if let Some(t2) = w.get_mut::<Transform>(a) {
                t2.position = vec3(t.sin() * 6.0, 0.8, t.cos() * 6.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touching_a_pickup_scores() {
        let mut app = App::new();
        setup(&mut app);
        let ball = app.world.spawn((Transform::default(), Player::default()));
        let pickup = app.world.spawn((Transform::default(), Pickup { points: 3 }));
        app.world.insert_resource(Collisions { began: vec![Collision { a: ball, b: pickup, sensor: true }], ended: vec![] });
        pickups(&mut app.world);
        assert_eq!(app.world.get::<Score>(ball).unwrap().points, 3);
    }
}
