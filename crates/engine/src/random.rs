//! Randomness that is the same every time, for things made by code.

use crate::*;

fn mix(x: u64) -> u64 {
    let x = (x ^ x >> 30).wrapping_mul(0xbf58476d1ce4e5b9);
    let x = (x ^ x >> 27).wrapping_mul(0x94d049bb133111eb);
    x ^ x >> 31
}

/// Numbers that look random, and are the same ones for the same seed on every machine.
#[derive(Clone, Copy, Debug)]
pub struct Random(u64);
impl Random {
    pub fn new(seed: i32) -> Self {
        Random(mix(seed as u64))
    }
    /// From `min` up to `max`.
    pub fn range(&mut self, min: f32, max: f32) -> f32 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        min + (max - min) * ((mix(self.0) >> 40) as f32 / (1 << 24) as f32)
    }
}

/// Soft random hills and valleys, from -1 to 1, about one unit apart. Add several with different scales for
/// more detail.
pub fn noise(p: Vec3) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let f = f * f * (3.0 - 2.0 * f);
    let corner = |x: f32, y: f32, z: f32| {
        let c = cell + vec3(x, y, z);
        let h = [c.x, c.y, c.z].iter().fold(0, |h, v| mix(h ^ (*v as i32 as u32 as u64)).wrapping_add(0x9e3779b97f4a7c15));
        (mix(h) >> 40) as f32 / (1 << 23) as f32 - 1.0
    };
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x = |y, z| mix(corner(0.0, y, z), corner(1.0, y, z), f.x);
    let y = |z| mix(x(0.0, z), x(1.0, z), f.y);
    mix(y(0.0), y(1.0), f.z)
}
