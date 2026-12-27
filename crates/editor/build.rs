//! Bakes in the font for Sitelen Pona, which no system comes with, and its license. With the feature
//! `docs`, also the documentation.
use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DUMB_THIRD_PARTY");
    let out = env::var("OUT_DIR").unwrap();
    for name in ["nasin-nanpa", "box2d", "box3d"] {
        let dir = dumb_deps::ensure(name).unwrap_or_else(|e| panic!("{e}"));
        println!("cargo:rerun-if-changed={}", dir.display());
        fs::copy(dir.join("LICENSE"), Path::new(&out).join(format!("{name}.txt"))).unwrap();
        if name == "nasin-nanpa" {
            fs::copy(dir.join("versions/nasin-nanpa-4.0.2-UCSUR.otf"), Path::new(&out).join("nanpa.otf")).unwrap();
        }
    }
    #[cfg(feature = "docs")]
    docs(Path::new(&out));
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
