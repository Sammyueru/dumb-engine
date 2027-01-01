//! Everything between the engine API and the operating system: assets, module loading, and the loops
//! that drive a window or a headset.
//!
//! An exported game is a tiny crate calling [`main!`]; the editor uses the pieces separately.

mod game;
#[cfg(feature = "render")]
mod keyboard;
#[cfg(feature = "hot")]
mod modules;
mod pak;
#[cfg(feature = "render")]
mod player;

pub use game::*;
#[cfg(feature = "render")]
pub use keyboard::*;
#[cfg(feature = "hot")]
pub use modules::load_module;
pub use pak::*;
#[cfg(feature = "render")]
pub use player::*;

pub use dumb_engine;
#[cfg(target_family = "wasm")]
pub use wasm_bindgen;

/// The app's own folder on phones and headsets with Android, which have no home folder and no place for
/// temporary files. Whoever starts the program sets it first.
pub static APP_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

pub fn temp_dir() -> std::path::PathBuf {
    APP_DIR.get().map_or_else(std::env::temp_dir, |d| d.join("tmp"))
}

/// Generates a game's entry point for every platform, linking `setup` functions statically.
#[macro_export]
macro_rules! main {
    ($($setup:path),* $(,)?) => {
        #[cfg(not(any(target_os = "android", target_family = "wasm")))]
        pub fn main() {
            $crate::play(&[$($setup),*])
        }
        /// Called by the page with the contents of data.dpak.
        #[cfg(target_family = "wasm")]
        #[$crate::wasm_bindgen::prelude::wasm_bindgen(wasm_bindgen = $crate::wasm_bindgen)]
        pub fn play(pak: Vec<u8>) {
            $crate::play_web(pak, &[$($setup),*])
        }
        #[cfg(target_os = "android")]
        #[unsafe(no_mangle)]
        fn android_main(app: $crate::AndroidApp) {
            $crate::play_android(app, &[$($setup),*])
        }
    };
}
