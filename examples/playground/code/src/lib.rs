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

    /// Fills the bar it is on, as the best player gets closer to a number of points.
    pub struct Progress requires UiBar { pub goal: i32 = 10 }

    impl Progress {
        fn update() {
            let best = self.world.query::<&Score>().iter().map(|s| s.points).max().unwrap_or(0);
            let value = (best as f32 / self.goal.max(1) as f32).min(1.0);
            if let Some(bar) = self.get_mut::<UiBar>() {
                bar.value = value;
            }
        }
    }

    /// A switch that turns the sun off and on.
    pub struct SunSwitch requires UiToggle {}

    impl SunSwitch {
        fn ui_change() {
            let on = self.get::<UiToggle>().is_some_and(|t| t.on);
            if let Some(light) = self.world.find("Sun").and_then(|sun| self.world.get_mut::<Light>(sun)) {
                light.intensity = if on { Light::default().intensity } else { 0.1 };
            }
        }
    }

    /// A model made in code. Its fields change the mesh, in the inspector as well as while playing.
    pub struct Tower { pub floors: i32 = 3, pub width: f32 = 1.6, pub roof: Color = Color::rgb(0.45, 0.06, 0.03), pub seed: i32 = 1 }

    impl Tower {
        fn body() {
            let mut random = Random::new(self.seed);
            let radius = self.width / 2.0;
            let wall = 0.12;
            VStack {
                Cone(radius * 1.35, 0.0, radius * 1.8).color(self.roof)
                for floor in 0..self.floors {
                    Group {
                        Cylinder(radius, 1.0).subtracting {
                            Cylinder(radius - wall, 1.0)
                            if floor < self.floors - 1 {
                                // Windows all around, a little different on every floor.
                                Window { width: 0.25, height: random.range(0.4, 0.6) }.rotate_y(random.range(0.0, 1.0))
                            } else {
                                Window { width: 0.4, height: 0.8 }.offset(0.0, -0.1, radius)
                            }
                        }
                        Torus(radius, 0.06).offset(0.0, 0.5, 0.0).color(self.roof)
                    }
                }
            }
            .anchor(0.0, -1.0, 0.0)
            .color(Color::rgb(0.5, 0.42, 0.3))
        }
    }

    /// Holes for windows on two sides, with round tops. Only used inside of [`Tower`].
    pub struct Window { pub width: f32 = 0.3, pub height: f32 = 0.5 }

    impl Window {
        fn body() {
            Cuboid(self.width, self.height, 4.0)
            Cylinder(self.width / 2.0, 4.0).segments(16).rotate_x(1.5708).offset(0.0, self.height / 2.0, 0.0)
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
    app.add_behavior::<Player>().add_behavior::<Spin>().add_behavior::<Tower>().add_behavior::<Progress>().add_behavior::<SunSwitch>().add_behavior::<Window>();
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
    fn towers_differ_by_their_fields() {
        let tower = |floors, seed| Tower { floors, seed, ..Default::default() }.solid();
        assert_eq!(tower(3, 1), tower(3, 1));
        assert_ne!(tower(3, 1), tower(3, 2));
    }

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
