//! The editor as an app for Android and headsets such as the Quest.
//!
//! There are no compilers on those, so projects come along with their code compiled: as
//! `.dumb/android/game-<hash>.so`, where the hash is that of the sources. What is on the device can then
//! tell whether a library still is what the code says.

use crate::{
    home, modules,
    package::{Apk, Loader, android_env, openxr_loader},
    project::{read, write},
    *,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Where compiled code is in a project.
pub const PREBUILT: &str = ".dumb/android";
/// Of Quest headsets and of nearly all phones.
const TRIPLE: &str = "aarch64-linux-android";
const MIN_SDK: u32 = 29;
/// In the pack, next to the projects: the compiled code of the template, for new projects.
const STARTER: &str = "@starter";

pub fn starter_dir() -> PathBuf {
    data_dir().join("starter")
}

/// The name of the library for the sources as they are now.
pub(crate) fn library_for(p: &Project) -> String {
    let dir = p.root.join("code/src");
    let mut h = 0xcbf29ce484222325u64;
    let mut add = |b: &[u8]| b.iter().chain(&[0]).for_each(|b| h = (h ^ *b as u64).wrapping_mul(0x100000001b3));
    for f in walk(&dir) {
        add(f.as_bytes());
        add(&fs::read(dir.join(&f)).unwrap_or_default());
    }
    format!("game-{h:016x}.so")
}

/// Files one after another: the lengths of the name, of the content and of the compressed content, then the
/// name and the compressed content. Each on its own, so that unpacking needs no more memory than one file.
fn add_file(out: &mut Vec<u8>, name: &str, b: &[u8]) -> Result<(), String> {
    let z = zstd::bulk::compress(b, 9).map_err(|e| format!("{name}: {e}"))?;
    for n in [name.len(), b.len(), z.len()] {
        out.extend(u32::try_from(n).map_err(|_| format!("{name} is too large"))?.to_le_bytes());
    }
    out.extend(name.as_bytes());
    out.extend(z);
    Ok(())
}

fn files(mut b: &[u8]) -> impl Iterator<Item = Result<(&str, usize, &[u8]), String>> {
    fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
        let (a, rest) = b.split_at_checked(n)?;
        *b = rest;
        Some(a)
    }
    fn next<'a>(b: &mut &'a [u8]) -> Option<(&'a str, usize, &'a [u8])> {
        let mut n = || Some(u32::from_le_bytes(take(b, 4)?.try_into().ok()?) as usize);
        let (name, raw, packed) = (n()?, n()?, n()?);
        Some((std::str::from_utf8(take(b, name)?).ok()?, raw, take(b, packed)?))
    }
    std::iter::from_fn(move || {
        if b.is_empty() {
            return None;
        }
        let f = next(&mut b);
        if f.is_none() {
            b = &[]; // what follows makes no sense either
        }
        Some(f.ok_or_else(|| "the projects in the app are damaged".to_string()))
    })
}

/// Everything of the projects but what is made from them, with their code compiled by `build`.
fn pack(projects: &[Project], build: &dyn Fn(&Project) -> Result<PathBuf, String>) -> Result<Vec<u8>, String> {
    let mut out = vec![];
    let mut names: Vec<String> = vec![];
    for p in projects {
        let name = p.root.file_name().map_or("game".into(), |n| n.to_string_lossy().into_owned());
        if names.contains(&name) {
            return Err(format!("two projects are in folders called {name}"));
        }
        for f in walk(&p.root).iter().filter(|f| !f.starts_with("dist/") && !f.starts_with("code/target/")) {
            let path = p.root.join(f);
            add_file(&mut out, &format!("{name}/{f}"), &fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?)?;
        }
        if p.has_rust() {
            add_library(&mut out, &format!("{name}/{PREBUILT}"), p, build)?;
        }
        names.push(name);
    }
    Ok(out)
}
fn add_library(out: &mut Vec<u8>, dir: &str, p: &Project, build: &dyn Fn(&Project) -> Result<PathBuf, String>) -> Result<(), String> {
    let lib = build(p)?;
    add_file(out, &format!("{dir}/{}", library_for(p)), &fs::read(&lib).map_err(|e| format!("{}: {e}", lib.display()))?)
}

/// Puts what came with the app into `projects`. Projects that are there already stay as they are, since
/// they were worked on, but get the code that fits this version of the editor.
pub fn unpack_projects(pack: &[u8], projects: &Path) -> Result<(), String> {
    let id = pack.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3)).to_string();
    let seen = data_dir().join("projects.id");
    if fs::read_to_string(&seen).is_ok_and(|s| s == id) {
        return Ok(());
    }
    let mut now: Option<(String, bool)> = None;
    for f in files(pack) {
        let (path, size, data) = f?;
        let (name, rest) = path.split_once('/').ok_or("bad path")?;
        let dir = if name == STARTER { starter_dir() } else { projects.join(name) };
        if now.as_ref().is_none_or(|n| n.0 != name) {
            now = Some((name.into(), dir.join("project.toml").exists()));
            // Libraries for another version of the editor are of no use any more. These are all ours.
            let old = if name == STARTER { dir.clone() } else { dir.join(PREBUILT) };
            for f in fs::read_dir(&old).into_iter().flatten().flatten().filter(|f| f.file_name().to_string_lossy().ends_with(".so")) {
                let _ = fs::remove_file(f.path());
            }
        }
        let known = now.as_ref().is_some_and(|n| n.1);
        if !known || rest.starts_with(PREBUILT) {
            write(&dir.join(rest), zstd::bulk::decompress(data, size).map_err(|e| format!("{path}: {e}"))?)?;
        }
    }
    // Last, so that it is tried again if something went wrong.
    write(&seen, id)
}

/// Builds the app, with these projects in it. Returns its size.
pub fn editor_apk(out: &Path, projects: &[Project], say: Progress) -> Result<u64, String> {
    let root = engine_root();
    if !root.join("crates/editor/Cargo.toml").exists() {
        return Err("the editor for Android is built from the engine's repository: set DUMB_ENGINE_ROOT to a copy of it".into());
    }
    let build = |p: &Project| {
        say(&format!("Compiling the code of {}", p.manifest.name));
        modules::build_rust_for(p, TRIPLE, |c| android_env(c, TRIPLE, MIN_SDK))
    };
    let mut pack = pack(projects, &build)?;
    let work = home::cache_dir().join("android-editor");
    let starter = work.join("starter");
    let starter = if starter.join("project.toml").exists() { Project::open(&starter)? } else { Project::create(&starter, "starter", false)? };
    // The template may have changed since.
    for f in walk(&root.join("templates/game/code/src")) {
        write(&starter.root.join("code/src").join(&f), read(&root.join("templates/game/code/src").join(&f))?)?;
    }
    add_library(&mut pack, STARTER, &starter, &build)?;

    say("Compiling the editor");
    let mut c = home::cargo(&root, "android");
    // The browser cannot open pages that an app has unpacked, so the documentation would only take up space.
    c.args(["rustc", "--release", "--quiet", "--package", "dumb_editor", "--lib", "--crate-type", "cdylib", "--no-default-features", "--target", TRIPLE]);
    android_env(&mut c, TRIPLE, MIN_SDK)?;
    home::run_cargo(&mut c, "Building the editor").map_err(|e| build::explain_target(e, TRIPLE))?;

    say("Packaging");
    let Loader { lib: loader, license } = openxr_loader("arm64-v8a")?;
    let apk = Apk {
        id: "net.dumbengine.editor",
        label: "Dumb Engine",
        version: env!("CARGO_PKG_VERSION"),
        version_code: 1,
        min_sdk: MIN_SDK,
        target_sdk: Some(32),
        abi: "arm64-v8a",
        lib: &home::cache_dir().join("android").join(TRIPLE).join("release/libdumb_editor.so"),
        loader: Some(&loader),
        // Without a headset it opens a window.
        headset_only: false,
        permissions: vec![],
        icon: Some(&root.join("assets/icon.png")),
        assets: &[("projects.dpak", &pack), ("OPENXR_LICENSE.txt", &fs::read(&license).map_err(|e| format!("{}: {e}", license.display()))?)],
        keystore: None,
    };
    let bytes = apk.build(&work.join("stage"), out)?;
    say(&format!("Done: {}", out.display()));
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_travel_and_are_not_overwritten() {
        let t = std::env::temp_dir().join(format!("dumb-pack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        let p = Project::create(&t.join("pc/My Game"), "My Game", false).unwrap();
        write(&p.root.join("dist/x"), "no").unwrap();
        write(&t.join("lib.so"), "code").unwrap();
        let first = pack(std::slice::from_ref(&p), &|_| Ok(t.join("lib.so"))).unwrap();
        let there = t.join("device");
        // `unpack_projects` remembers in the data folder what it has seen, so each pack here is a new one.
        let salt = |mut b: Vec<u8>| {
            add_file(&mut b, &format!("{STARTER}/salt"), t.to_string_lossy().as_bytes()).unwrap();
            b
        };
        dumb_runtime::APP_DIR.set(t.join("app")).unwrap();
        unpack_projects(&salt(first), &there).unwrap();
        let d = Project::open(&there.join("My Game")).unwrap();
        assert!(d.root.join("assets/scenes/main.scene").exists() && !d.root.join("dist").exists());
        assert_eq!(modules::prebuilt(&d), Some((d.root.join(PREBUILT).join(library_for(&p)), true)));

        // Worked on there, then the app is updated.
        write(&d.root.join("assets/scenes/main.scene"), "mine").unwrap();
        write(&t.join("lib.so"), "newer").unwrap();
        unpack_projects(&salt(pack(std::slice::from_ref(&p), &|_| Ok(t.join("lib.so"))).unwrap()), &there).unwrap();
        assert_eq!(read(&d.root.join("assets/scenes/main.scene")).unwrap(), "mine");
        assert_eq!(fs::read_dir(d.root.join(PREBUILT)).unwrap().count(), 1);
        assert_eq!(read(&modules::prebuilt(&d).unwrap().0).unwrap(), "newer");
        // Changed code still has the old library, and that is known.
        write(&d.root.join("code/src/lib.rs"), "// new").unwrap();
        assert!(!modules::prebuilt(&d).unwrap().1);

        assert!(files(&[1, 2, 3]).any(|f| f.is_err()), "damaged packs are noticed");
        assert!(files(&[255; 40]).any(|f| f.is_err()));
        fs::remove_dir_all(t).unwrap();
    }
}
