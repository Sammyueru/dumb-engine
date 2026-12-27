//! Computes an ABI fingerprint. The editor and hot-loaded Rust game code exchange `&mut World`, which
//! is only sound if both were built by the same compiler from the same engine sources.
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    process::Command,
};

fn main() {
    let mut h = DefaultHasher::new();
    let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    for dir in ["src", "../ecs/src"] {
        let dir = Path::new(&root).join(dir);
        println!("cargo::rerun-if-changed={}", dir.display());
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
        files.sort();
        for f in files {
            std::fs::read(f).unwrap().hash(&mut h);
        }
    }
    let rustc = std::env::var("RUSTC").unwrap();
    Command::new(rustc).arg("-vV").output().unwrap().stdout.hash(&mut h);
    std::env::var("TARGET").unwrap().hash(&mut h);
    println!("cargo::rustc-env=DUMB_FINGERPRINT={:016x}", h.finish());
}
