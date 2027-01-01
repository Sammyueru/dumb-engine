use crate::project::{read, write};
use crate::*;
use dumb_engine::{Models, World};
use dumb_render::{MeshData, VectorImage};
use dumb_runtime::{CONFIG_PATH, GameConfig, PakWriter, folder_assets, load_module, load_scene_file, new_app};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct ExportResult {
    /// What to ship: a folder, an APK or an app bundle.
    pub output: PathBuf,
    pub binary_bytes: u64,
    pub asset_bytes: u64,
}

/// Which engine parts a project needs, judged from its scenes, circuits and code.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Uses {
    pub physics3d: bool,
    pub physics2d: bool,
    pub circuits: bool,
    pub text: bool,
    pub net: bool,
}
pub fn detect_features(p: &Project) -> Uses {
    let mut text = String::new();
    let assets = p.assets();
    for f in walk(&assets).iter().filter(|f| f.ends_with(".scene") || f.ends_with(".circuit")) {
        text += &read(&assets.join(f)).unwrap_or_default();
    }
    for dir in ["code/src", "swift"] {
        let dir = p.root.join(dir);
        for f in walk(&dir) {
            text += &read(&dir.join(f)).unwrap_or_default();
        }
    }
    // Whole words, so Collider2D does not count as Collider.
    let mut words: std::collections::HashSet<&str> = std::collections::HashSet::new();
    words.extend(text.split(|c: char| !c.is_alphanumeric() && c != '_'));
    let has = |l: &[&str]| l.iter().any(|w| words.contains(w));
    Uses {
        physics3d: has(&["Collider", "RigidBody", "raycast"]),
        physics2d: has(&["Collider2D", "RigidBody2D", "raycast2d"]),
        circuits: has(&["Circuit"]),
        text: has(&["Text"]),
        net: has(&["Networked", "HostConfig", "net"]),
    }
}

pub fn export(p: &Project, r: &Resolved, say: Progress) -> Result<ExportResult, String> {
    let target = TARGETS.iter().find(|t| t.name == r.target).unwrap();
    let s = &r.settings;
    let android = r.target.starts_with("android");
    let apple = target.triple.contains("apple");
    let web = r.target == "web";
    if !CAN_BUILD {
        return Err("exporting needs compilers, and there are none here: copy the project to a computer and export it there".into());
    }
    if apple && !cfg!(target_os = "macos") {
        return Err(format!("{} games can only be built on a Mac: Apple's linker and SDKs are not available elsewhere", target.title));
    }
    let xr = s.xr.unwrap_or(false);
    if xr && apple {
        return Err("Apple platforms have no OpenXR runtime; turn xr off for this preset".into());
    }
    let has_swift = s.swift.unwrap_or(true) && !p.swift_sources().is_empty();
    let uses = detect_features(p);
    if web && has_swift {
        return Err("Swift code cannot run on the web yet. Set swift = false in this preset to export without it.".into());
    }
    if web && s.net.unwrap_or(uses.net) {
        return Err("multiplayer does not work on the web yet: browsers cannot send UDP. Set net = false in this preset to export without it.".into());
    }
    let host = env_target();
    if has_swift && target.triple != host {
        return Err(format!(
            "Swift code can only be exported for the platform you are on ({host}) so far, not {}. Set swift = false in this preset to export without it.",
            target.triple
        ));
    }

    say("Packing assets");
    let pak = pack_assets(p, s, xr, say)?;

    // The launcher: a tiny crate with only the engine parts this game needs.
    let mut features = vec!["render"];
    for (on, f) in [
        (s.physics3d.unwrap_or(uses.physics3d), "physics3d"),
        (s.physics2d.unwrap_or(uses.physics2d), "physics2d"),
        (s.circuits.unwrap_or(uses.circuits), "circuits"),
        (s.text.unwrap_or(uses.text), "text"),
        (s.net.unwrap_or(uses.net), "net"),
        (xr, "xr"),
        (has_swift, "hot"),
        // On the web, that is a second build; see below.
        (s.gles.unwrap_or(false) && !web, "gles"),
        (s.dx12.unwrap_or(false), "dx12"),
        (!s.bake_meshes.unwrap_or(true), "gltf"),
        // Vector images are always baked: that only makes them smaller.
    ] {
        if on {
            features.push(f)
        }
    }
    say(&format!("Building for {} with {}", target.title, features.join(", ")));
    let dir = p.work_dir().join("export").join(&r.name);
    let (game_dep, setup) = if p.has_rust() {
        let name = p.crate_name()?;
        let dep = format!("{name:?} = {{ path = {:?}, features = {:?} }}\n", p.root.join("code"), s.game_features);
        (dep, format!("{}::setup", name.replace('-', "_")))
    } else {
        (String::new(), String::new())
    };
    let (opt, inline) = if s.opt.as_deref() == Some("size") { ("\"s\"", "") } else { ("3", "") };
    let root = engine_root();
    let manifest = format!(
        "[package]\nname = \"game_launcher\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[lib]\npath = \"lib.rs\"\ncrate-type = [\"{}\"]\n\n\
         [[bin]]\nname = \"game_launcher\"\npath = \"main.rs\"\n\n[dependencies]\ndumb_runtime = {{ path = {:?}, default-features = false, features = {features:?} }}\n{game_dep}\n\
         [patch.crates-io]\ndumb_engine = {{ path = {:?} }}\n\n[workspace]\n\n\
         [profile.release]\nopt-level = {opt}\nlto = \"fat\"\ncodegen-units = 1\npanic = \"abort\"\nstrip = true\n{inline}",
        if android || web { "cdylib" } else { "rlib" },
        root.join("crates/runtime"),
        root.join("crates/engine"),
    );
    write(&dir.join("Cargo.toml"), manifest)?;
    write(&dir.join("lib.rs"), format!("#![allow(unused)]\ndumb_runtime::main!({setup});\n"))?;
    write(&dir.join("main.rs"), if android { "fn main() {}\n" } else { "#![cfg_attr(windows, windows_subsystem = \"windows\")]\nfn main() {\n    game_launcher::main()\n}\n" })?;
    // Same dependency versions as the engine was tested with.
    if !dir.join("Cargo.lock").exists() {
        fs::copy(root.join("Cargo.lock"), dir.join("Cargo.lock")).map_err(|e| format!("Cargo.lock: {e}"))?;
    }

    // `extra`: features on top of those in the manifest.
    let build = |extra: &[&str], target_dir: &str, simd: bool| -> Result<PathBuf, String> {
        let mut c = home::cargo(&dir, target_dir);
        c.args(["build", "--release", "--quiet", if android || web { "--lib" } else { "--bins" }, "--target", target.triple]);
        for f in extra {
            c.arg("--features").arg(format!("dumb_runtime/{f}"));
        }
        if android {
            package::android_env(&mut c, target.triple, s.min_sdk.unwrap_or(29))?;
        }
        if web {
            web::env(&mut c, simd)?;
        }
        home::run_cargo(&mut c, "Export build").map_err(|e| explain_target(e, target.triple))?;
        Ok(cache_dir().join(target_dir).join(target.triple).join("release"))
    };
    let built = build(&[], "export", web)?;
    // Browsers without WebGPU, or whose WebXR cannot use it, get this one. Only they download it. SIMD is
    // left out too: every browser with WebGPU has it, but not every one without.
    let webgl = if web && s.gles.unwrap_or(true) {
        say("Building for browsers with WebGL 2");
        Some(build(&["gles"], "export-webgl", false)?)
    } else {
        None
    };

    say("Packaging");
    let out = p.root.join("dist").join(&r.name);
    if out.exists() {
        // Only ever clear what an earlier export made.
        if !out.join(".dumb-export").exists() {
            return Err(format!("{} exists but was not made by an export; move it away first", out.display()));
        }
        fs::remove_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    write(&out.join(".dumb-export"), "")?;
    // It ends up in the game too, unless the project brings its own.
    let loader = if android && xr && s.openxr_loader.is_none() { Some(package::openxr_loader(package::abi(&r.target))?) } else { None };
    let notices = notices(&dir, loader.as_ref(), target.triple, webgl.is_some())?;
    let ctx = package::Ctx { project: p, settings: s, xr, net: s.net.unwrap_or(uses.net), out: &out, pak: &pak, notices: &notices, built: &built, loader };
    let (output, binary_bytes) = if web {
        ctx.web(webgl.as_deref(), &dir, say)?
    } else if android {
        ctx.android(&r.target)?
    } else if apple {
        ctx.apple(&r.target)?
    } else {
        ctx.desktop(&r.target, has_swift)?
    };
    say(&format!("Done: {}", output.display()));
    Ok(ExportResult { output, binary_bytes, asset_bytes: pak.len() as u64 })
}

pub(crate) fn explain_target(e: String, triple: &str) -> String {
    if e.contains("can't find crate for `core`") || e.contains("can't find crate for `std`") {
        format!("the Rust target is missing; install it with: rustup target add {triple}")
    } else {
        e
    }
}

pub(crate) fn env_target() -> &'static str {
    env!("DUMB_HOST")
}

fn matches(path: &str, pat: &str) -> bool {
    match pat.strip_prefix("*.") {
        Some(ext) => path.rsplit_once('.').is_some_and(|e| e.1.eq_ignore_ascii_case(ext)),
        None => path == pat || path.strip_prefix(pat.trim_end_matches('/')).is_some_and(|r| r.starts_with('/')),
    }
}

/// Converts and packs the project's assets.
pub fn pack_assets(p: &Project, s: &Settings, xr: bool, say: Progress) -> Result<Vec<u8>, String> {
    let assets = p.assets();
    let level = s.zstd_level.unwrap_or(19).clamp(1, 22);
    let d = GameConfig::default();
    let cfg = GameConfig {
        title: s.title.clone().unwrap_or(p.manifest.name.clone()),
        scene: s.scene.clone().unwrap_or(p.manifest.main_scene.clone()),
        width: s.width.unwrap_or(d.width),
        height: s.height.unwrap_or(d.height),
        fullscreen: s.fullscreen.unwrap_or(d.fullscreen),
        vsync: s.vsync.unwrap_or(d.vsync),
        samples: s.samples.unwrap_or(d.samples),
        shadows: s.shadows.unwrap_or(d.shadows),
        tick_rate: s.tick_rate.unwrap_or(d.tick_rate),
        xr,
        language: p.manifest.language.clone(),
    };
    if !assets.join(&cfg.scene).exists() {
        return Err(format!("the main scene assets/{} does not exist", cfg.scene));
    }
    let mut files = walk(&assets);
    files.retain(|f| s.include.iter().any(|i| matches(f, i)) || !s.exclude.iter().any(|e| matches(f, e)));

    // An asset counts as used if its path appears in any scene, circuit or source file.
    let mut corpus = cfg.scene.clone();
    for (dir, all) in [(assets.clone(), false), (p.root.join("code/src"), true), (p.root.join("swift"), true)] {
        for f in walk(&dir).iter().filter(|f| all || f.ends_with(".scene") || f.ends_with(".circuit")) {
            corpus += &read(&dir.join(f)).unwrap_or_default();
        }
    }
    let unused: Vec<&String> = files.iter().filter(|f| !corpus.contains(f.as_str()) && !found_by_folder(f)).collect();
    let size: u64 = unused.iter().filter_map(|f| fs::metadata(assets.join(f)).ok()).map(|m| m.len()).sum();
    if !unused.is_empty() {
        if s.prune_unused.unwrap_or(false) {
            say(&format!("Leaving out {} unused assets ({size} bytes)", unused.len()));
            let drop: std::collections::HashSet<String> = unused.into_iter().cloned().collect();
            files.retain(|f| !drop.contains(f));
        } else {
            say(&format!("{} assets ({size} bytes) are never referenced; prune_unused = true would leave them out", unused.len()));
        }
    }

    let mut pak = PakWriter::new();
    let mut add = |path: &str, b: &[u8]| pak.add(path, b, level).map_err(|e| e.to_string());
    add(CONFIG_PATH, cfg.to_text().as_bytes())?;
    let mut w = World::new();
    dumb_engine::register_components(&mut w);
    for f in &files {
        let path = assets.join(f);
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let ext = f.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase());
        let out = match ext.as_str() {
            "glb" | "gltf" if s.bake_meshes.unwrap_or(true) => {
                let dir = path.parent().unwrap();
                let mut m = MeshData::decode(&bytes, &|u| fs::read(dir.join(u)).ok()).map_err(|e| format!("{f}: {e}"))?;
                m.texture = m.texture.map(|t| shrink(&t, s.max_texture).unwrap_or(t));
                m.to_bytes()
            }
            // Part of a .gltf that was just baked.
            "bin" if s.bake_meshes.unwrap_or(true) && files.iter().any(|o| o.ends_with(".gltf")) => continue,
            "png" | "jpg" | "jpeg" => shrink(&bytes, s.max_texture).unwrap_or(bytes),
            "svg" => {
                let (v, missing) = VectorImage::decode(&bytes).map_err(|e| format!("{f}: {e}"))?;
                if !missing.is_empty() {
                    say(&format!("{f}: not supported and left out: {}", missing.join(", ")));
                }
                v.to_bytes()
            }
            "circuit" => {
                let g = dumb_circuits::Graph::parse(&String::from_utf8_lossy(&bytes)).map_err(|e| format!("{f}: {e}"))?;
                // Unknown chips may come from game code, which is not loaded here.
                drop(g);
                bytes
            }
            // The compiler stays here; the game only gets the result.
            "shader" => dumb_circuits::shader_text(&mut w, &String::from_utf8_lossy(&bytes)).map_err(|e| format!("{f}: {e}"))?.into_bytes(),
            _ => bytes,
        };
        add(f, &out)?;
    }
    let models = has_models(p, s, &files);
    if s.bake_models.unwrap_or(true) && models.contains(&true) {
        say("Making models");
        // The game can make them itself as well, so this is no reason to stop.
        match bake_models(p, s, &files, models) {
            Ok(models) => {
                for (path, mesh) in &models {
                    add(path, mesh)?;
                }
                say(&format!("Made {} models ({} bytes)", models.len(), models.values().map(Vec::len).sum::<usize>()));
            }
            Err(e) => say(&format!("Models could not be made in advance; the game will make them when it needs them. {e}")),
        }
    }
    pak.finish().map_err(|e| e.to_string())
}

/// Whether something in here describes models: Rust code, Swift code and circuits.
fn has_models(p: &Project, s: &Settings, files: &[String]) -> [bool; 3] {
    let says = |f: &Path, what: &str| fs::read_to_string(f).is_ok_and(|t| t.contains(what));
    let code = p.root.join("code/src");
    [
        p.has_rust() && walk(&code).iter().any(|f| says(&code.join(f), "fn body")),
        s.swift.unwrap_or(true) && p.swift_sources().iter().any(|f| says(f, "var body")),
        files.iter().any(|f| f.ends_with(".circuit") && says(&p.assets().join(f), "event.body")),
    ]
}

/// Loads the game's code, opens each scene and makes the meshes of the models in it, by the path where the game
/// looks for them.
fn bake_models(p: &Project, s: &Settings, files: &[String], [rust, swift, circuits]: [bool; 3]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut app = new_app();
    app.world.insert_resource(folder_assets(p.assets()));
    // Circuits can use components and chips of either.
    if rust || circuits && p.has_rust() {
        load_module(&mut app, RUST_MODULE, &modules::build_rust_with(p, &s.game_features)?)?;
    }
    if swift || circuits && s.swift.unwrap_or(true) && !p.swift_sources().is_empty() {
        load_module(&mut app, modules::SWIFT_MODULE, &modules::build_swift(p)?)?;
    }
    let mut out = BTreeMap::new();
    for f in files.iter().filter(|f| f.ends_with(".scene")) {
        app.world.clear();
        load_scene_file(&mut app.world, f);
        // Fills placed scenes and finds the models. Nothing of the game runs.
        app.update(0.0, false);
        let w = &app.world;
        let models = w.resource::<Models>().ok_or("no models")?;
        for m in models.meshes().map(|m| w.str(m.0)) {
            if let Some(path) = models.baked_path(w, m)
                && !out.contains_key(&path)
            {
                out.insert(path, MeshData::from_solid(&models.solid(w, m)?).map_err(|e| format!("{f}: {e}"))?.to_bytes());
            }
        }
    }
    Ok(out)
}

/// Languages and fonts are looked for in the assets rather than named anywhere.
fn found_by_folder(f: &str) -> bool {
    f.starts_with("lang/") || [".ttf", ".otf", ".ttc"].iter().any(|e| f.to_lowercase().ends_with(e))
}

/// Scales an image down to `max` pixels, keeping its format. `None` if there is nothing to gain.
fn shrink(b: &[u8], max: Option<u32>) -> Option<Vec<u8>> {
    let max = max?;
    let fmt = image::guess_format(b).ok()?;
    let img = image::load_from_memory(b).ok()?;
    if img.width() <= max && img.height() <= max {
        return None;
    }
    let mut out = std::io::Cursor::new(vec![]);
    img.resize(max, max, image::imageops::FilterType::Lanczos3).write_to(&mut out, fmt).ok()?;
    Some(out.into_inner())
}

/// License texts of everything linked into the game. The engine can be used under CC0 but its dependencies are not,
/// and most of their licenses ask for this file.
/// For the crates of the target, and of the build with WebGL too if there is one.
fn notices(launcher: &Path, loader: Option<&package::Loader>, triple: &str, webgl: bool) -> Result<String, String> {
    let mut c = home::cargo(launcher, "export");
    c.args(dumb_deps::TREE_ARGS).args(["--target", triple]);
    if webgl {
        c.args(["--features", "dumb_runtime/gles"]);
    }
    let tree = home::run_cargo(&mut c, "cargo tree")?;
    let mut libs: Vec<_> = loader.map(|l| ("openxr_loader".to_string(), l.license.clone())).into_iter().collect();
    for lib in dumb_deps::parse_lock(dumb_deps::LOCK).into_iter().filter(|d| d.in_games()) {
        let dir = dumb_deps::ensure_in(&lib, &home::third_party_dir(), None)?;
        libs.push((lib.name, dir.join("LICENSE")));
    }
    Ok(format!("This game was made with Dumb Engine (CC0 or MIT). It includes the following software.\n\n{}", dumb_deps::notices(&tree, &libs)?))
}
