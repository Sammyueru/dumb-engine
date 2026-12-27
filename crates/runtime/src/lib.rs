//! Everything between the engine API and the operating system: assets, module loading, and the loops
//! that drive a window or a headset.
//!
//! An exported game is a tiny crate calling [`main!`]; the editor uses the pieces separately.

mod game;
#[cfg(feature = "hot")]
mod modules;
mod pak;
#[cfg(feature = "render")]
mod player;

pub use game::*;
#[cfg(feature = "hot")]
pub use modules::load_module;
pub use pak::*;
#[cfg(feature = "render")]
pub use player::*;

pub use dumb_engine;

/// Generates a game's entry point for every platform, linking `setup` functions statically.
#[macro_export]
macro_rules! main {
    ($($setup:path),* $(,)?) => {
        #[cfg(not(target_os = "android"))]
        pub fn main() {
            $crate::play(&[$($setup),*])
        }
        #[cfg(target_os = "android")]
        #[unsafe(no_mangle)]
        fn android_main(app: $crate::AndroidApp) {
            $crate::play_android(app, &[$($setup),*])
        }
    };
}
