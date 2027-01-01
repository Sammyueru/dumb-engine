//! Projects, presets, building game code, and packaging for every platform.

mod build;
mod editor_apk;
mod home;
mod modules;
mod package;
mod presets;
mod project;
mod web;

pub use build::{ExportResult, detect_features, export, pack_assets};
pub use home::{cache_dir, clean, data_dir, engine_root, setup};
pub use editor_apk::{PREBUILT, editor_apk, starter_dir, unpack_projects};
pub use modules::{RUST_MODULE, SWIFT_MODULE, build_rust, build_swift, compile_swift, prebuilt, rust_server, swift_command, swift_server};
pub use presets::{Presets, Resolved, Settings, TARGETS, Target, set_in_section};
pub use project::*;

/// Whether there are compilers here. Phones and headsets with Android have none, and do not let apps bring
/// their own. The editor there uses what a computer compiled; see [`prebuilt`].
pub const CAN_BUILD: bool = !cfg!(target_os = "android");

/// Receives progress lines.
pub type Progress<'a> = &'a (dyn Fn(&str) + Sync);

/// Runs a command, failing with its output.
pub(crate) fn run(c: &mut std::process::Command, what: &str) -> Result<String, String> {
    let o = c.output().map_err(|e| {
        let program = c.get_program().to_string_lossy().into_owned();
        let hint = match program.as_str() {
            "cargo" => "\nBuilding game code and exporting need Rust; install it from https://rustup.rs",
            "swiftc" => "\nBuilding Swift code needs a Swift toolchain; install it from https://swift.org/install",
            _ => "",
        };
        format!("{what}: cannot run {program}: {e}{hint}")
    })?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    if o.status.success() {
        Ok(text(&o.stdout))
    } else {
        Err(format!("{what} failed:\n{}\n{}", text(&o.stderr), text(&o.stdout)).trim().to_string())
    }
}
