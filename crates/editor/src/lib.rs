//! The editor and the command line. This is a library so that Android can load it; [`main`] is the program `dumb`.
//! Android starts at `android_main` and has no command line.
#![cfg_attr(target_os = "android", allow(dead_code))]

#[cfg(target_os = "android")]
mod android;
mod circuit_ui;
mod code_ui;
mod core;
#[cfg(not(target_os = "android"))]
mod desktop;
mod export_ui;
mod git;
#[cfg(feature = "docs")]
mod help;
mod host;
mod inspector;
mod keys;
#[cfg(not(target_os = "android"))]
mod launcher;
mod lsp;
mod theme;
mod tr;
mod ui;
mod viewport;
mod xr_gizmo;
mod xr_keyboard;
mod xr_mode;

use crate::core::Editor;
use dumb_export::{Presets, Project};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

const USAGE: &str = "Dumb Engine

    dumb                               open the project launcher
    dumb <project>                     open the editor (same as `dumb edit`)
    dumb edit <project> [--xr]         open the editor, optionally in the headset
    dumb new <folder> [--swift]        create a project
    dumb run <project> [--xr]          build the game code and play the main scene
    dumb build <project>               build and load the game code, and check the main scene
    dumb export <project> <preset>     export with a preset from export.toml
    dumb presets <project>             list export presets and their settings
    dumb android <out.apk> [projects]  make an app for Android and headsets out of the editor, with projects in it
    dumb install-app                   put Dumb Engine with its icon among your apps (Linux, macOS)
    dumb setup                         download everything builds need, to work offline later
    dumb clean                         delete compiled code; it is rebuilt when needed
    dumb docs                          open the documentation
    dumb licenses                      print the licenses of the editor and all that is in it
    dumb shot <project> <out.png> [--size WxH] [--light] [--open FILE] [--select NAME] [--play SECONDS] [--export-page]
                                       [--language CODE] [--click X,Y] [--right-click X,Y] [--type TEXT] [--wait SECONDS]
                                       [--headset] [--menu] [--launcher]
                                       picture of the editor, without a window";

/// Those of the engine and of everything that is built into the editor. Unpacked when asked for, as it is long.
fn licenses() -> String {
    static TEXT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/licenses.zst"));
    String::from_utf8(zstd::bulk::decompress(TEXT, env!("DUMB_LICENSES_SIZE").parse().unwrap()).unwrap()).unwrap()
}

pub fn main() {
    #[cfg(not(target_os = "android"))]
    desktop::complete_path();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let (flags, plain): (Vec<&str>, Vec<&str>) = args.iter().map(String::as_str).partition(|a| *a == "--xr" || *a == "--swift");
    let say = |s: &str| println!("{s}");
    if matches!(plain[..], ["edit", ..] | [_] | []) {
        tr::start();
    }
    match plain[..] {
        ["edit", dir] => host::run(Path::new(dir), flags.contains(&"--xr")),
        ["new", dir] => {
            let dir = PathBuf::from(dir);
            let name = dir.file_name().map_or("Game".into(), |n| n.to_string_lossy().into_owned());
            let p = Project::create(&dir, &name, flags.contains(&"--swift"))?;
            println!("Created {}. Open it with: dumb {:?}", p.root.display(), dir);
            Ok(())
        }
        ["run", dir] => play(Path::new(dir), flags.contains(&"--xr")),
        ["build", dir] => {
            let mut ed = Editor::open(Path::new(dir), Arc::new(|| {}), false)?;
            ed.build_blocking()?;
            let unknown = ed.app.world.resource::<dumb_engine::UnknownComponents>().map_or(0, |u| u.0.len());
            println!("OK: {} entities, {} component types{}", ed.app.world.len(), ed.app.world.component_count(), if unknown > 0 { format!(", {unknown} entities with unknown components") } else { String::new() });
            Ok(())
        }
        ["export", dir, preset] => {
            let p = Project::open(Path::new(dir))?;
            let r = Presets::load(&p.root)?.resolve(preset)?;
            let out = dumb_export::export(&p, &r, &say)?;
            println!("Program {}, assets {}", core::bytes(out.binary_bytes), core::bytes(out.asset_bytes));
            Ok(())
        }
        ["presets", dir] => {
            let p = Presets::load(Path::new(dir))?;
            for n in p.presets.keys() {
                let r = p.resolve(n)?;
                println!("{n} ({})", r.target);
                r.origin.iter().for_each(|(k, (v, from))| println!("    {k} = {v}{}", if from == n { String::new() } else { format!("    from {from}") }));
            }
            Ok(())
        }
        ["android", out, ref projects @ ..] => {
            let projects = projects.iter().map(|p| Project::open(Path::new(p))).collect::<Result<Vec<_>, _>>()?;
            dumb_export::editor_apk(Path::new(out), &projects, &say).map(|n| println!("{}", core::bytes(n)))
        }
        ["setup"] => dumb_export::setup(&say),
        ["clean"] => dumb_export::clean().map(|n| println!("Freed {}", core::bytes(n))),
        ["shot", dir, out, ref opts @ ..] => shot(Path::new(dir), Path::new(out), opts),
        [dir] if !dir.starts_with('-') && Path::new(dir).join("project.toml").exists() => host::run(Path::new(dir), flags.contains(&"--xr")),
        #[cfg(not(target_os = "android"))]
        [] if flags.is_empty() => host::launch(),
        [] => Err(USAGE.into()),
        #[cfg(not(target_os = "android"))]
        ["install-app"] => desktop::install().map(|p| println!("{}", p.display())),
        #[cfg(feature = "docs")]
        ["docs"] => help::open().map(|p| println!("{}", p.display())),
        ["licenses"] => {
            // Not `println`, which panics when `head` or `less` stops reading.
            match std::io::Write::write_all(&mut std::io::stdout(), licenses().as_bytes()) {
                Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => Err(e.to_string()),
                _ => Ok(()),
            }
        }
        ["-h" | "--help" | "help"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(format!("cannot do that: {}\n\n{USAGE}", args.join(" "))),
    }
}

/// Plays a project in its own window without exporting it.
fn play(dir: &Path, xr: bool) -> Result<(), String> {
    let ed = Editor::open(dir, Arc::new(|| {}), false)?;
    let mut ed = ed;
    ed.build_blocking()?;
    ed.play(); // runs the Start stage
    let cfg = dumb_runtime::GameConfig { title: ed.project.manifest.name.clone(), scene: ed.scene.clone(), xr, ..Default::default() };
    let ev = winit::event_loop::EventLoop::new().map_err(|e| e.to_string())?;
    dumb_runtime::run(ed.app, cfg, ev);
    Ok(())
}

fn shot(dir: &Path, out: &Path, opts: &[&str]) -> Result<(), String> {
    let has = |n: &str| opts.contains(&n);
    let get = |n: &str| opts.iter().position(|o| *o == n).and_then(|i| opts.get(i + 1)).copied();
    let size = get("--size").and_then(|s| s.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).unwrap_or((2160, 1350));
    if let Some(l) = get("--language") {
        tr::set(l);
    }
    #[cfg(not(target_os = "android"))]
    if has("--launcher") {
        let mut off = host::Offscreen::new(size, 1.5, !has("--light"))?;
        let mut l = launcher::Launcher::new(Arc::new(|| {}), None);
        let mut events = vec![vec![]];
        for o in opts.windows(2).filter(|o| o[0] == "--click") {
            let (x, y) = o[1].split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))).ok_or(format!("--click needs X,Y and not {}", o[1]))?;
            let (pos, button) = (egui::pos2(x, y), egui::PointerButton::Primary);
            let press = |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
            events.extend([vec![egui::Event::PointerMoved(pos)], vec![press(true)], vec![press(false)]]);
        }
        events.extend([vec![], vec![], vec![]]);
        events.into_iter().for_each(|e| off.frame_with(e, |ui| l.ui(ui)));
        return off.save(out);
    }
    let mut ed = Editor::open(dir, Arc::new(|| {}), false)?;
    ed.build_blocking()?;
    if let Some(n) = get("--select") {
        ed.selection = ed.app.world.query::<(dumb_engine::Entity, &dumb_engine::Name)>().iter().filter(|(_, x)| ed.app.world.str(x.value) == n).map(|x| x.0).collect();
    }
    if has("--headset") {
        return xr_mode::picture(&mut ed, get("--open"), get("--find") == Some("chip"), has("--menu"), size, !has("--light"))?.save(out).map_err(|e| e.to_string());
    }
    let immersive = has("--immersive");
    let mut off = host::Offscreen::new(size, if immersive { xr_mode::UI_SCALE } else { 1.5 }, !has("--light"))?;
    let mut ui = ui::EditorUi::new(immersive);
    if immersive {
        xr_mode::comfort(&off.painter.canvas.ctx);
        ui.can_passthrough = true;
    }
    off.frame(&mut ui, &mut ed, vec![]);
    if let Some(f) = get("--open") {
        ui.open(&mut ed, f);
    }
    if has("--export-page") {
        ui.open_export();
    }
    if let Some(s) = get("--find") {
        ui.ask(match s {
            "component" => ui::Ask::AddComponent,
            "entity" => ui::Ask::AddEntity,
            _ => ui::Ask::Open,
        });
    }
    if let Some(s) = get("--play").and_then(|s| s.parse::<f32>().ok()) {
        ed.play();
        (0..(s * 60.0) as u32).for_each(|_| ed.update(1.0 / 60.0));
    }
    // Language servers only run if there is time to wait for them.
    ed.live = has("--wait");
    // One after another. Places are in points.
    for o in opts.windows(2).filter(|o| ["--click", "--right-click", "--type", "--wait"].contains(&o[0])) {
        match o[0] {
            "--type" => {
                // One by one, like a person would.
                for c in o[1].chars() {
                    off.frame(&mut ui, &mut ed, vec![egui::Event::Text(c.into())]);
                }
            }
            "--wait" => {
                let time = o[1].parse().ok().and_then(|s| std::time::Duration::try_from_secs_f32(s).ok()).ok_or(format!("--wait needs seconds and not {}", o[1]))?;
                let start = std::time::Instant::now();
                while start.elapsed() < time {
                    off.frame(&mut ui, &mut ed, vec![]);
                    std::thread::sleep(std::time::Duration::from_millis(16));
                }
            }
            _ => {
                let (x, y) = o[1].split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))).ok_or(format!("{} needs X,Y and not {}", o[0], o[1]))?;
                let pos = egui::pos2(x, y);
                let button = if o[0] == "--click" { egui::PointerButton::Primary } else { egui::PointerButton::Secondary };
                let press = |pressed| vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() }];
                for events in [vec![egui::Event::PointerMoved(pos)], press(true), press(false)] {
                    off.frame(&mut ui, &mut ed, events);
                }
            }
        }
        // Menus fade in.
        (0..12).for_each(|_| off.frame(&mut ui, &mut ed, vec![]));
    }
    for _ in 0..4 {
        off.frame(&mut ui, &mut ed, vec![]);
        ed.update(0.0); // canvases follow the size of the view
    }
    off.save(out)
}
