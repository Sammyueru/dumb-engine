//! Where the engine's sources and build caches live on a game developer's machine.
//!
//! The editor is a single executable with the engine's sources inside. They are unpacked once, to
//! `<data>/engine-<hash>/`, and shared by all projects, as are the C libraries (downloaded once) and
//! the build cache. Debug builds of the editor use the repository they were built from instead, so
//! that engine changes show up directly.

use crate::project::write;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

static BUNDLE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/engine.zst"));

fn user_dir(linux_var: &str, linux: &str, mac: &str) -> PathBuf {
    if let Some(d) = dumb_runtime::APP_DIR.get() {
        return d.join(linux_var.to_lowercase());
    }
    let home = env::home_dir().unwrap_or_else(env::temp_dir);
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map_or_else(|| home.join("AppData/Local"), PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home.join(mac)
    } else {
        env::var_os(linux_var).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(linux))
    };
    base.join("dumb-engine")
}

/// Unpacked engine sources and downloaded C libraries.
pub fn data_dir() -> PathBuf {
    user_dir("XDG_DATA_HOME", ".local/share", "Library/Application Support")
}

fn repository() -> Option<PathBuf> {
    if let Some(p) = env::var_os("DUMB_ENGINE_ROOT") {
        return Some(p.into());
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    (cfg!(debug_assertions) && repo.join("Cargo.toml").exists()).then(|| repo.to_path_buf())
}

/// Compiled engine code, shared by all projects. Safe to delete.
pub fn cache_dir() -> PathBuf {
    match repository() {
        Some(r) => r.join("target"),
        None => user_dir("XDG_CACHE_HOME", ".cache", "Library/Caches"),
    }
}

/// The engine's sources, unpacked if this is the first time they are needed.
pub fn engine_root() -> PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| repository().unwrap_or_else(|| unpack(&data_dir()).expect("cannot unpack the engine"))).clone()
}

fn unpack(data: &Path) -> Result<PathBuf, String> {
    let dir = data.join(concat!("engine-", env!("DUMB_BUNDLE")));
    if dir.exists() {
        return Ok(dir); // it only gets this name once complete
    }
    let tmp = data.join(format!(".tmp-engine-{}", std::process::id()));
    let raw = zstd::bulk::decompress(BUNDLE, env!("DUMB_BUNDLE_SIZE").parse().unwrap()).map_err(|e| e.to_string())?;
    let mut b = raw.as_slice();
    while !b.is_empty() {
        let n = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize;
        let (name, len) = (n(0), n(4));
        let path = std::str::from_utf8(&b[8..8 + name]).map_err(|e| e.to_string())?;
        write(&tmp.join(path), &b[8 + name..8 + name + len])?;
        b = &b[8 + name + len..];
    }
    fs::rename(&tmp, &dir).or_else(|e| if dir.exists() { fs::remove_dir_all(&tmp) } else { Err(e) }).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

pub(crate) fn third_party_dir() -> PathBuf {
    match (env::var_os("DUMB_THIRD_PARTY"), repository()) {
        (Some(p), _) => p.into(),
        (_, Some(r)) => r.join("third_party"),
        _ => data_dir().join("third_party"),
    }
}

/// Cargo, set up to share downloads and compiled code between projects.
pub(crate) fn cargo(dir: &Path, target_dir: &str) -> Command {
    let mut c = Command::new("cargo");
    c.current_dir(dir).env("CARGO_TARGET_DIR", cache_dir().join(target_dir)).env("DUMB_THIRD_PARTY", third_party_dir()).env("CARGO_TERM_COLOR", "never");
    c
}

/// Runs cargo without network access, and only goes online if something is missing. Otherwise cargo
/// would ask the registry about the engine crate, which is not there, before every single build.
pub(crate) fn run_cargo(c: &mut Command, what: &str) -> Result<String, String> {
    match crate::run(c.env("CARGO_NET_OFFLINE", "true"), what) {
        Err(e) if e.contains("offline") => crate::run(c.env("CARGO_NET_OFFLINE", "false"), what),
        r => r,
    }
}

/// Downloads everything game builds need, so that later ones work offline.
pub fn setup(say: crate::Progress) -> Result<(), String> {
    let root = engine_root();
    say(&format!("Engine sources: {}", root.display()));
    for d in dumb_deps::parse_lock(dumb_deps::LOCK).into_iter().filter(|d| d.in_games()) {
        say(&format!("Getting {}", d.name));
        dumb_deps::ensure_in(&d, &third_party_dir(), env::var("DUMB_DEPS_MIRROR").ok().filter(|m| !m.is_empty()))?;
    }
    say("Getting Rust crates");
    crate::run(cargo(&root, "fetch").args(["fetch", "--quiet", "--target", env!("DUMB_HOST")]), "cargo fetch")?;
    say("Ready");
    Ok(())
}

/// Removes compiled code and engine versions other than this one. Returns the bytes freed.
pub fn clean() -> Result<u64, String> {
    fn size(p: &Path) -> u64 {
        fs::read_dir(p).into_iter().flatten().flatten().map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => size(&e.path()),
            Ok(m) => m.len(),
            _ => 0,
        }).sum()
    }
    let mut dirs = vec![cache_dir().join("modules"), cache_dir().join("export")];
    let current = concat!("engine-", env!("DUMB_BUNDLE"));
    for e in fs::read_dir(data_dir()).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with("engine-") && n != current {
            dirs.push(e.path());
        }
    }
    let mut freed = 0;
    for d in dirs.iter().filter(|d| d.exists()) {
        freed += size(d);
        fs::remove_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    Ok(freed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn bundle_unpacks_to_the_same_sources() {
        let t = std::env::temp_dir().join(format!("dumb-home-{}", std::process::id()));
        let dir = super::unpack(&t).unwrap();
        for f in ["Cargo.lock", "crates/ecs/src/world.rs", "crates/deps/deps.lock", "sdk/swift/CDumb/dumb_engine.h", "templates/game/gitignore"] {
            let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(f);
            assert_eq!(std::fs::read(dir.join(f)).unwrap(), std::fs::read(repo).unwrap(), "{f}");
        }
        assert!(!dir.join("crates/editor").exists());
        assert_eq!(super::unpack(&t).unwrap(), dir);
        assert_eq!(std::fs::read_dir(&t).unwrap().count(), 1);
        std::fs::remove_dir_all(t).unwrap();
    }
}
