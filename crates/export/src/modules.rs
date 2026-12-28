//! Builds game code into dynamic libraries for hot loading.

use crate::*;
use std::{path::PathBuf, process::Command};

/// Module ids used with `dumb_runtime::load_module`.
pub const RUST_MODULE: u32 = 1;
pub const SWIFT_MODULE: u32 = 2;

pub fn build_rust(p: &Project) -> Result<PathBuf, String> {
    build_rust_with(p, &[])
}

/// Also with features of the game's crate.
pub(crate) fn build_rust_with(p: &Project, features: &[String]) -> Result<PathBuf, String> {
    let name = p.crate_name()?.replace('-', "_");
    // Run in the crate's folder so that .cargo/config.toml applies.
    let mut c = crate::home::cargo(&p.root.join("code"), "modules");
    c.args(["rustc", "--quiet", "--lib", "--crate-type", "cdylib", "--features"]).arg(["hot"].into_iter().chain(features.iter().map(String::as_str)).collect::<Vec<_>>().join(","));
    crate::home::run_cargo(&mut c, "Rust build")?;
    Ok(module_target_dir().join("debug").join(library_name(&name)))
}

pub(crate) fn library_name(name: &str) -> String {
    format!("{}{name}{}", std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX)
}

pub fn build_swift(p: &Project) -> Result<PathBuf, String> {
    let out = p.work_dir().join(library_name("game_swift"));
    compile_swift(p, &out, false)?;
    Ok(out)
}

/// Compiles the SDK and the game's sources as one module.
pub fn compile_swift(p: &Project, out: &std::path::Path, release: bool) -> Result<(), String> {
    let sdk = engine_root().join("sdk/swift");
    std::fs::create_dir_all(out.parent().unwrap()).map_err(|e| e.to_string())?;
    let mut c = Command::new("swiftc");
    c.args(["-emit-library", "-module-name", "Game", "-parse-as-library", "-swift-version", "6"]);
    c.arg("-I").arg(sdk.join("CDumb")).arg("-o").arg(out);
    if release {
        // Self-contained: players do not have a Swift runtime installed.
        c.args(["-Osize", "-wmo", "-gnone"]);
        if cfg!(target_os = "linux") {
            c.args(["-static-stdlib", "-Xlinker", "--gc-sections", "-Xlinker", "-s"]);
        }
    } else {
        c.args(["-Onone", "-gline-tables-only"]);
    }
    c.arg(sdk.join("DumbEngine.swift")).args(p.swift_sources());
    run(&mut c, "Swift build").map(drop)
}
