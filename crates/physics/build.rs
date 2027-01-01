//! Fetches (see dumb_deps) and compiles Box3D/Box2D plus our small C shim. No bindgen: the shim exposes a
//! handful of functions with plain arguments, so upstream struct changes are caught by the C compiler.

fn main() {
    let on = |f: &str| std::env::var(format!("CARGO_FEATURE_{f}")).is_ok();
    for (feature, lib, shim) in [("BOX3D", "box3d", "shim3d.c"), ("BOX2D", "box2d", "shim2d.c")] {
        println!("cargo::rerun-if-changed=src/{shim}");
        if !on(feature) {
            continue;
        }
        let dir = dumb_deps::ensure(lib).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1)
        });
        println!("cargo::rerun-if-changed={}", dir.display());
        let mut b = cc::Build::new();
        b.std("c17").warnings(false).include(dir.join("include")).include(dir.join("src")).file(format!("src/{shim}"));
        b.flag_if_supported("-ffunction-sections").flag_if_supported("-fdata-sections").flag_if_supported("-fvisibility=hidden");
        // Keeps results identical across compilers and CPUs.
        b.flag_if_supported("-ffp-contract=off");
        // Physics is always optimised: an unoptimised solver makes debug builds unusable.
        if std::env::var("OPT_LEVEL").is_ok_and(|o| o == "0" || o == "1") {
            b.opt_level(2);
        }
        b.define("NDEBUG", None);
        // The web has no C library: a few headers stand in for it, with memory from src/wasm.rs.
        let wasm = std::env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|f| f.split(',').any(|f| f == "wasm"));
        if wasm {
            println!("cargo::rerun-if-changed=wasm");
            b.include("wasm");
            if std::env::var("CARGO_CFG_TARGET_FEATURE").is_ok_and(|f| f.split(',').any(|f| f == "simd128")) {
                b.flag("-msimd128");
            }
        }
        if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|o| o == "linux" || o == "android") {
            b.define("_GNU_SOURCE", None);
        }
        let msvc = std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc");
        let w8 = dir.join("src/contact_solver_w8.c");
        for f in std::fs::read_dir(dir.join("src")).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_some_and(|e| e == "c") && !(msvc && f == w8) {
                b.file(f);
            }
        }
        if msvc {
            // MSVC cannot enable AVX2 per function. Box3D can leave it out; Box2D needs its wide
            // solver (chosen at runtime) compiled with the flag on its own.
            b.define("BOX3D_DISABLE_AVX2", None);
            if w8.exists() {
                let mut c = cc::Build::new();
                c.std("c17").warnings(false).include(dir.join("include")).include(dir.join("src")).define("NDEBUG", None);
                c.flag("/arch:AVX2").file(&w8).compile("dumb_box2d_w8");
            }
        }
        b.compile(&format!("dumb_{lib}"));
    }
}
