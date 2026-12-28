use dumb_engine::*;

behavior! {
    /// Rolls a body around with WASD, the arrow keys or the left stick.
    pub struct Player { pub force: f32 = 6000.0, pub jump: f32 = 2600.0 }

    impl Player {
        fn update() {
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

dumb_engine::game!(Player, Spin);
