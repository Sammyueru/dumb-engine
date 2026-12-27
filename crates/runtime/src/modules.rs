use dumb_engine::*;
use std::{
    path::Path,
    sync::atomic::{AtomicU32, Ordering},
};

/// Loads (or reloads) a game library into the app under a module id.
///
/// Libraries are never unloaded: component metadata and chip closures may still point into them. The
/// cost is a few hundred kilobytes per reload during development. Exported games link statically.
pub fn load_module(app: &mut App, id: u32, path: &Path) -> Result<(), String> {
    // Load a copy: the compiler must be able to overwrite the original, and dlopen caches by path.
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("dumb-engine-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("bad library name")?;
    let copy = dir.join(format!("{}-{name}", N.fetch_add(1, Ordering::Relaxed)));
    std::fs::copy(path, &copy).map_err(|e| format!("{}: {e}", path.display()))?;

    // SAFETY: this runs the user's own game code. The Rust entry point is only called when compiler and
    // engine sources match exactly; the C one is versioned.
    let result = unsafe {
        let lib = libloading::Library::new(&copy).map_err(|e| format!("cannot load {name}: {e}"));
        // Mapped files stay usable after unlinking (on Windows this fails and the copy stays).
        let _ = std::fs::remove_file(&copy);
        let lib = std::mem::ManuallyDrop::new(lib?);
        if let Ok(fp) = lib.get::<extern "C" fn(*mut usize) -> *const u8>(b"dumb_fingerprint\0") {
            let mut n = 0;
            let p = fp(&mut n);
            if std::slice::from_raw_parts(p, n) != FINGERPRINT.as_bytes() {
                return Err(format!("{name} was built against a different engine or compiler version; rebuild the editor and the game"));
            }
            let setup = lib.get::<fn(&mut App) -> bool>(b"dumb_module\0").map_err(|e| e.to_string())?;
            app.schedule.remove_module(id);
            app.schedule.set_module(id);
            if setup(app) { Ok(()) } else { Err(format!("{name}: setup panicked")) }
        } else if let Ok(setup) = lib.get::<extern "C" fn(*const capi::DumbApi, *mut App)>(b"dumb_module_c\0") {
            app.schedule.remove_module(id);
            app.schedule.set_module(id);
            setup(&capi::API, app);
            Ok(())
        } else {
            Err(format!("{name} is not a game module (did you forget export_module!?)"))
        }
    };
    app.schedule.set_module(0);
    resolve_unknown(&mut app.world);
    result
}
