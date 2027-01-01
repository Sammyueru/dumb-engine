//! OpenXR on top of wgpu's Vulkan backend, and WebXR in browsers.
//!
//! [`Xr::start`] creates the Vulkan device through the runtime (as OpenXR requires) and hands it to
//! wgpu, so the normal renderer draws straight into the headset's images. Controllers, bare hands
//! and gloves all end up in [`dumb_engine::XrHandState`].

use dumb_engine::*;

/// One eye for one frame.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    /// In tracking space.
    pub pose: Pose,
    /// Tangents of the left, right, bottom and top view angles.
    pub tangents: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Headset off or session not ready. Do not render; poll again in a moment.
    Idle,
    Running,
    Exit,
}

/// Chooses how many pixels to draw. Runtimes recommend a size that every game can keep up with, which on
/// the Steam Frame is below what its displays show. A frame that comes too late is worse, though: things
/// get blurry or double when the head moves. So this goes up while there is time left, and down before
/// or when frames are missed.
pub struct Sharpness {
    /// Times the recommended width and height.
    pub scale: f32,
    /// Part of each frame that the graphics card works, smoothed.
    load: f32,
    /// Missed frames, slowly forgotten.
    misses: f32,
    /// Seconds since the last change, and how many to wait before going up. Grows with every failure.
    calm: f32,
    wait: f32,
    raised: bool,
}
impl Default for Sharpness {
    fn default() -> Self {
        Sharpness { scale: 1.0, load: 0.5, misses: 0.0, calm: 0.0, wait: 1.0, raised: false }
    }
}
impl Sharpness {
    /// The Steam Frame recommends 1728 pixels for a display of 2160.
    pub const MAX: f32 = 1.25;
    pub const MIN: f32 = 0.8;

    /// Call once per frame, with the seconds a frame may take, whether one was missed, and the seconds the
    /// graphics card needed if that is known.
    pub fn step(&mut self, period: f32, missed: bool, gpu: Option<f32>) {
        if let Some(g) = gpu {
            self.load += (g / period - self.load) * 0.1;
        }
        self.misses = self.misses * 0.98 + missed as u32 as f32;
        self.calm += period;
        // Fewer pixels do not help when it is the processor that is late.
        let late = self.misses > 2.5 && self.load >= 0.5;
        let min = if gpu.is_some() { Self::MIN } else { 1.0 };
        if (late || self.load > 0.9) && self.calm > 0.25 {
            if std::mem::take(&mut self.raised) {
                self.wait = (self.wait * 2.0).min(60.0);
            }
            self.set((self.scale * 0.9).max(min), gpu.is_some());
            self.misses = 0.0;
        } else if self.calm > self.wait && self.misses < 0.5 && self.load < 0.7 && self.scale < Self::MAX {
            self.raised = true;
            self.set((self.scale * 1.05).min(Self::MAX), gpu.is_some());
        }
    }
    fn set(&mut self, scale: f32, measured: bool) {
        if measured {
            self.load *= (scale / self.scale).powi(2);
        }
        (self.scale, self.calm) = (scale, 0.0);
    }
}

/// What the graphics card's `gpu` seconds count as, given that it has only the part of the frame that the
/// processor leaves: the two take turns, see [`Xr::end`]. At least half, since fewer pixels do not help
/// against a slow processor.
#[cfg_attr(not(any(target_os = "linux", target_os = "windows", target_os = "android")), allow(dead_code))]
fn share(gpu: f32, cpu: f32, period: f32) -> f32 {
    gpu * period / (period - cpu).max(period * 0.5)
}

/// Joints may be reported together with controllers, and some runtimes make them up from how the
/// controller is held. The controller wins, because its buttons are deliberate.
pub fn merge(controller: Option<XrHandState>, joints: Option<[Pose; joint::COUNT]>) -> XrHandState {
    match (controller, joints) {
        (Some(c), j) => XrHandState { joints: j, ..c },
        (None, Some(j)) => XrHandState::from_joints(j),
        (None, None) => XrHandState::default(),
    }
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "android"))]
mod openxr_vulkan;
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "android"))]
pub use openxr_vulkan::*;

#[cfg(target_family = "wasm")]
mod webxr;
#[cfg(target_family = "wasm")]
pub use webxr::*;

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "android", target_family = "wasm")))]
mod unsupported {
    //! OpenXR has no runtime on Apple platforms. The same API as the real session, so that XR games and
    //! the XR editor still build there, but [`Xr::start`] always fails and nothing here can exist.
    use super::*;

    enum Never {}

    pub struct XrGpu {
        pub instance: wgpu::Instance,
        pub adapter: wgpu::Adapter,
        pub device: wgpu::Device,
        pub queue: wgpu::Queue,
        _never: Never,
    }

    pub struct Xr {
        pub can_passthrough: bool,
        pub focused: bool,
        pub size: (u32, u32),
        pub format: wgpu::TextureFormat,
        pub runtime: String,
        never: Never,
    }

    pub struct Frame {
        pub size: (u32, u32),
        pub dt: f32,
        pub eyes: [Eye; 2],
        pub state: XrState,
        never: Never,
    }

    impl Xr {
        pub fn available() -> bool {
            false
        }
        pub fn start(_app: &str) -> Result<(Xr, XrGpu), String> {
            Err("no OpenXR on this platform".into())
        }
        pub fn has_hand_tracking(&self) -> bool {
            match self.never {}
        }
        pub fn poll(&mut self) -> Status {
            match self.never {}
        }
        pub fn request_exit(&self) {
            match self.never {}
        }
        pub fn begin(&mut self, _gpu: Option<f32>) -> Result<Frame, String> {
            match self.never {}
        }
        pub fn targets(&mut self, _f: &mut Frame) -> Result<Option<[wgpu::TextureView; 2]>, String> {
            match self.never {}
        }
        pub fn end(&mut self, f: Frame, _passthrough: bool) -> Result<(), String> {
            match f.never {}
        }
        pub fn haptic(&self, _hand: usize, _strength: f32, _seconds: f32) {
            match self.never {}
        }
    }
}
#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "android", target_family = "wasm")))]
pub use unsupported::*;

#[cfg(test)]
mod tests {
    use super::{Sharpness, share};

    /// Runs for some seconds on a graphics card that needs `cost` of a frame at the recommended size.
    fn run(s: &mut Sharpness, seconds: f32, cost: f32, measured: bool) -> usize {
        let period = 1.0 / 72.0;
        let mut missed = 0;
        for _ in 0..(seconds / period) as usize {
            let gpu = cost * s.scale * s.scale * period;
            let late = gpu > period;
            missed += late as usize;
            s.step(period, late, measured.then_some(gpu));
        }
        missed
    }

    #[test]
    fn sharpness_uses_the_time_there_is() {
        let mut s = Sharpness::default();
        assert_eq!(run(&mut s, 20.0, 0.3, true), 0);
        assert_eq!(s.scale, Sharpness::MAX);
        // Something heavy comes into view, and goes away again.
        run(&mut s, 3.0, 1.1, true);
        assert_eq!(run(&mut s, 10.0, 1.1, true), 0);
        assert!(s.scale < 1.0 && s.scale >= Sharpness::MIN, "{}", s.scale);
        run(&mut s, 60.0, 0.3, true);
        assert_eq!(s.scale, Sharpness::MAX);
    }

    #[test]
    fn sharpness_without_measurements_learns_from_misses() {
        let mut s = Sharpness::default();
        run(&mut s, 60.0, 0.8, false);
        // It tries again ever more seldom.
        let missed = run(&mut s, 60.0, 0.8, false);
        assert!(missed < 30 && s.scale >= 1.0, "{missed} at {}", s.scale);
    }

    #[test]
    fn processor_leaves_less_time_to_draw() {
        assert_eq!(share(4.0, 0.0, 10.0), 4.0);
        assert_eq!(share(4.0, 2.0, 10.0), 5.0);
        assert_eq!(share(4.0, 30.0, 10.0), 8.0);
    }

    #[test]
    fn sharpness_stays_when_the_processor_is_late() {
        let mut s = Sharpness::default();
        (0..1000).for_each(|_| s.step(1.0 / 72.0, true, Some(0.2 / 72.0)));
        assert_eq!(s.scale, 1.0);
    }
}
