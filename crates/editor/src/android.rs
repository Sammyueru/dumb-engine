//! The editor as an app, for phones and tablets and for headsets such as the Quest. See
//! `crates/export/src/editor_apk.rs` for how it is made, and why it cannot compile.

use crate::{core::write_file, host, tr};
use dumb_runtime::AndroidApp;
use std::path::PathBuf;
use winit::platform::android::EventLoopBuilderExtAndroid;

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    if let Err(e) = start(app) {
        eprintln!("{e}");
    }
    // Android keeps the process and starts in it again, but there can be only one event loop in each.
    std::process::exit(0);
}

fn start(app: AndroidApp) -> Result<(), String> {
    let own = app.internal_data_path().ok_or("Android gives this app no folder")?;
    dumb_runtime::APP_DIR.set(own.clone()).map_err(|_| "started twice")?;
    std::fs::create_dir_all(dumb_runtime::temp_dir()).map_err(|e| e.to_string())?;
    tr::start();
    // This one can be reached with a cable, to get projects back to a computer.
    let usable = |d: &PathBuf| write_file(&d.join(".nomedia"), "").is_ok();
    let projects = app.external_data_path().map(|d| d.join("projects")).filter(usable).unwrap_or(own.join("projects"));
    let mut pack = app.asset_manager().open(c"projects.dpak").ok_or("projects.dpak is missing from the APK")?;
    let unpacked = pack.buffer().map_err(|e| e.to_string()).and_then(|b| dumb_export::unpack_projects(b, &projects));
    if let Err(e) = unpacked {
        eprintln!("{e}");
    }
    drop(pack);
    let last = tr::setting("project").map(|n| projects.join(n));
    let first = match last.filter(|p| p.join("project.toml").exists()).or_else(|| host::projects(&projects).into_iter().next()) {
        Some(p) => p,
        None => host::new_project(&projects)?,
    };
    let ev = winit::event_loop::EventLoop::<()>::with_user_event().with_android_app(app).build().map_err(|e| e.to_string())?;
    host::run_in(ev, &first, false, Some(projects))
}
