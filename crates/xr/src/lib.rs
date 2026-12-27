//! OpenXR on top of wgpu's Vulkan backend.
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

/// Fingers and hands may be reported together with controllers; the controller wins, because its
/// buttons are deliberate, but the joints stay available for poking.
pub fn merge(controller: Option<XrHandState>, joints: Option<[Pose; joint::COUNT]>) -> XrHandState {
    match (controller, joints) {
        (Some(c), j) => XrHandState { source: HandSource::Controller, joints: j, ..c },
        (None, Some(j)) => XrHandState::from_joints(j),
        (None, None) => XrHandState::default(),
    }
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "android"))]
mod openxr_vulkan;
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "android"))]
pub use openxr_vulkan::*;

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "android")))]
mod unsupported {
    /// OpenXR has no runtime on Apple platforms.
    pub enum Xr {}
    impl Xr {
        pub fn available() -> bool {
            false
        }
    }
}
#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "android")))]
pub use unsupported::*;
