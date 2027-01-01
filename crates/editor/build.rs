//! Bakes in the font for Sitelen Pona, which no system comes with, and the licenses of
//! everything in the editor. With the feature `docs`, also the documentation.
use std::{env, fs, path::{Path, PathBuf}, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DUMB_THIRD_PARTY");
    let out = env::var("OUT_DIR").unwrap();
    let mut libs = vec![];
    for name in ["nasin-nanpa", "box2d", "box3d"] {
        let dir = dumb_deps::ensure(name).unwrap_or_else(|e| panic!("{e}"));
        println!("cargo:rerun-if-changed={}", dir.display());
        libs.push((name.to_string(), dir.join("LICENSE")));
        if name == "nasin-nanpa" {
            fs::copy(dir.join("versions/nasin-nanpa-4.0.2-UCSUR.otf"), Path::new(&out).join("nanpa.otf")).unwrap();
        }
    }
    licenses(Path::new(&out), &libs);
    #[cfg(feature = "docs")]
    docs(Path::new(&out));
}

/// Those of the crates for the platform that this is built for, of the C libraries and of the font.
fn licenses(out: &Path, libs: &[(String, PathBuf)]) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    println!("cargo:rerun-if-changed={}", root.join("Cargo.lock").display());
    println!("cargo:rerun-if-changed={}", root.join("Cargo.toml").display());
    for e in fs::read_dir(root.join("crates")).unwrap() {
        println!("cargo:rerun-if-changed={}", e.unwrap().path().join("Cargo.toml").display());
    }
    // Everything is downloaded by now, and nothing may change the lock file during a build.
    let o = Command::new(env::var("CARGO").unwrap())
        .current_dir(root)
        .args(dumb_deps::TREE_ARGS)
        .args(["--package", "dumb_editor", "--frozen", "--target", &env::var("TARGET").unwrap()])
        .output()
        .unwrap();
    assert!(o.status.success(), "cargo tree: {}", String::from_utf8_lossy(&o.stderr));
    let crates = dumb_deps::notices(&String::from_utf8(o.stdout).unwrap(), libs).unwrap_or_else(|e| panic!("{e}"));
    let engine = fs::read_to_string(root.join("LICENSE")).unwrap();
    let mit = fs::read_to_string(root.join("LICENSE-MIT")).unwrap();
    let text = format!("Dumb Engine is dedicated to the public domain, with the text below, and can be used under the MIT license instead. It includes the following software.\n\n{crates}\n---- Dumb Engine ----\n\n{engine}\n---- Dumb Engine, MIT license ----\n\n{mit}");
    fs::write(out.join("licenses.zst"), zstd::bulk::compress(text.as_bytes(), 19).unwrap()).unwrap();
    println!("cargo:rustc-env=DUMB_LICENSES_SIZE={}", text.len());
}

/// All files in one: name and contents, each after its length.
#[cfg(feature = "docs")]
fn docs(out: &Path) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    println!("cargo:rerun-if-changed={}", root.join("docs").display());
    println!("cargo:rerun-if-changed={}", root.join("assets").display());
    let mut b = vec![];
    for (name, text) in dumb_docs::site(root).unwrap_or_else(|e| panic!("{e}")) {
        for s in [name, text] {
            b.extend((s.len() as u32).to_le_bytes());
            b.extend(s.as_bytes());
        }
    }
    fs::write(out.join("docs.zst"), zstd::bulk::compress(&b, 19).unwrap()).unwrap();
    println!("cargo:rustc-env=DUMB_DOCS_SIZE={}", b.len());
}
