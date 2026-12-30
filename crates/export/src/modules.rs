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
    crate::home::run_cargo(&mut module_command(p, features), "Rust build")?;
    Ok(module_target_dir().join("debug").join(library_name(&name)))
}

fn module_command(p: &Project, features: &[String]) -> Command {
    // Run in the crate's folder so that .cargo/config.toml applies.
    let mut c = crate::home::cargo(&p.root.join("code"), "modules");
    c.args(["rustc", "--quiet", "--lib", "--crate-type", "cdylib", "--features"]).arg(["hot"].into_iter().chain(features.iter().map(String::as_str)).collect::<Vec<_>>().join(","));
    c
}

/// For another platform with names of libraries like those of Linux, and optimised, since nothing there can do
/// it again.
pub(crate) fn build_rust_for(p: &Project, triple: &str, prepare: impl Fn(&mut Command) -> Result<(), String>) -> Result<PathBuf, String> {
    let name = p.crate_name()?.replace('-', "_");
    let mut c = module_command(p, &[]);
    c.args(["--release", "--target", triple]);
    prepare(&mut c)?;
    crate::home::run_cargo(&mut c, "Rust build").map_err(|e| crate::build::explain_target(e, triple))?;
    Ok(module_target_dir().join(triple).join("release").join(format!("lib{name}.so")))
}

/// The library that a computer made from this project's code, and whether the code is still the same.
pub fn prebuilt(p: &Project) -> Option<(PathBuf, bool)> {
    let (name, dir) = (crate::editor_apk::library_for(p), p.root.join(PREBUILT));
    if let Some(f) = [dir.join(&name), starter_dir().join(&name)].into_iter().find(|f| f.exists()) {
        return Some((f, true));
    }
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "so"));
    all.max_by_key(|f| f.metadata().and_then(|m| m.modified()).ok()).map(|f| (f, false))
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
    std::fs::create_dir_all(out.parent().unwrap()).map_err(|e| e.to_string())?;
    let mut c = swift_command(p);
    c.arg("-emit-library").arg("-o").arg(out);
    if release {
        // Self-contained: players do not have a Swift runtime installed.
        c.args(["-Osize", "-wmo", "-gnone"]);
        if cfg!(target_os = "linux") {
            c.args(["-static-stdlib", "-Xlinker", "--gc-sections", "-Xlinker", "-s"]);
        }
    } else {
        c.args(["-Onone", "-gline-tables-only"]);
    }
    run(&mut c, "Swift build").map(drop)
}

/// The compiler with all sources of a game, and what it needs to understand them.
pub fn swift_command(p: &Project) -> Command {
    let sdk = engine_root().join("sdk/swift");
    let mut c = Command::new("swiftc");
    c.args(["-module-name", "Game", "-parse-as-library", "-swift-version", "6"]).arg("-I").arg(sdk.join("CDumb"));
    c.arg(sdk.join("DumbEngine.swift")).args(p.swift_sources());
    c
}

/// The language server for a game's Rust code, to run in the folder of the crate. Everything has been
/// downloaded by the first build, and without this it would ask the registry about the engine crate.
pub fn rust_server(p: &Project) -> (Command, PathBuf) {
    let mut c = Command::new("rust-analyzer");
    let dir = p.root.join("code");
    c.current_dir(&dir).env("DUMB_THIRD_PARTY", crate::home::third_party_dir()).env("CARGO_NET_OFFLINE", "true");
    (c, dir)
}
/// The same for Swift. It runs in the folder that has `compile_commands.json`.
pub fn swift_server(p: &Project) -> (Command, PathBuf) {
    let mut c = Command::new("sourcekit-lsp");
    let dir = p.work_dir().join("sourcekit");
    c.current_dir(&dir);
    (c, dir)
}
