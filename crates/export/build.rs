//! Bakes the engine's sources, the Swift SDK and the project template into the editor, so that people
//! making games need nothing but the `dumb` executable. See src/home.rs for the other side.
use std::{fs, path::Path};

/// Everything a game build needs; the editor itself and the docs are not among it.
const PARTS: &[&str] = &[
    "Cargo.toml", "Cargo.lock", "LICENSE", "LICENSE-MIT", "crates/deps", "crates/ecs", "crates/engine", "crates/macros", "crates/physics", "crates/circuits", "crates/render", "crates/net",
    "crates/xr", "crates/runtime", "sdk", "templates",
];

fn add(root: &Path, rel: &str, out: &mut Vec<u8>) {
    let p = root.join(rel);
    if p.is_dir() {
        let mut names: Vec<_> = fs::read_dir(&p).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        for n in names.iter().filter(|n| !["tests", "examples", ".build", ".DS_Store"].contains(&n.as_str())) {
            add(root, &format!("{rel}/{n}"), out);
        }
    } else {
        let b = fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        out.extend((rel.len() as u32).to_le_bytes());
        out.extend((b.len() as u32).to_le_bytes());
        out.extend(rel.as_bytes());
        out.extend(b);
    }
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let mut b = vec![];
    for p in PARTS {
        println!("cargo::rerun-if-changed={}", root.join(p).display());
        add(root, p, &mut b);
    }
    // FNV-1a; names the folder this is unpacked to.
    let hash = b.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3));
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("engine.zst");
    fs::write(out, zstd::bulk::compress(&b, 19).unwrap()).unwrap();
    println!("cargo::rustc-env=DUMB_BUNDLE={hash:016x}");
    println!("cargo::rustc-env=DUMB_BUNDLE_SIZE={}", b.len());
    println!("cargo::rustc-env=DUMB_HOST={}", std::env::var("TARGET").unwrap());
}
