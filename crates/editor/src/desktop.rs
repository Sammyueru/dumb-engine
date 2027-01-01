//! Puts the editor among the system's apps, with its icon: a `.desktop` entry on Linux and an app
//! bundle on macOS. Both start `dumb` without arguments, which opens the project launcher.

use std::path::PathBuf;
#[cfg(any(not(target_os = "macos"), test))]
use std::path::Path;

/// The name of the `.desktop` file and of the icon, and the window's app id, which must all match
/// for docks and task bars to show the icon.
#[cfg(any(not(target_os = "macos"), test))]
pub const APP_ID: &str = "dumb-engine";

/// Whether [`install`] knows this system.
pub const SUPPORTED: bool = cfg!(unix);

/// Programs started from a launcher do not get the paths that a shell adds, and then cannot find
/// `cargo`, `swiftc` or `rust-analyzer`. This adds the usual places that exist and are missing.
pub fn complete_path() {
    let Some(home) = std::env::home_dir() else { return };
    let cargo = std::env::var_os("CARGO_HOME").map_or_else(|| home.join(".cargo"), PathBuf::from).join("bin");
    let mut want = vec![cargo];
    if cfg!(target_os = "macos") {
        want.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    let old = std::env::var_os("PATH").unwrap_or_default();
    let mut all: Vec<PathBuf> = std::env::split_paths(&old).collect();
    let before = all.len();
    all.extend(want.into_iter().filter(|p| p.is_dir() && !std::env::split_paths(&old).any(|o| o == *p)));
    if all.len() == before {
        return;
    }
    if let Ok(path) = std::env::join_paths(all) {
        // SAFETY: this runs first thing in `main`, before any other thread exists that could read the environment.
        unsafe { std::env::set_var("PATH", path) };
    }
}

fn exe() -> Result<PathBuf, String> {
    let e = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(e.canonicalize().unwrap_or(e))
}

// ---- Linux and other XDG systems ------------------------------------------------------------------

#[cfg(not(target_os = "macos"))]
fn data_home() -> Result<PathBuf, String> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::home_dir().map(|h| h.join(".local/share")))
        .ok_or_else(|| "no home folder".to_string())
}

/// Where the app is, once it is there.
#[cfg(not(target_os = "macos"))]
fn place() -> Result<PathBuf, String> {
    Ok(data_home()?.join(format!("applications/{APP_ID}.desktop")))
}

/// Quoted as the Desktop Entry Specification wants for `Exec`.
#[cfg(any(not(target_os = "macos"), test))]
fn exec_quote(p: &Path) -> String {
    let mut s = String::from("\"");
    for c in p.to_string_lossy().chars() {
        match c {
            '"' | '`' | '$' | '\\' => s.extend(['\\', '\\', c]),
            '%' => s.push_str("%%"),
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

#[cfg(any(not(target_os = "macos"), test))]
fn desktop_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Dumb Engine\nGenericName=Game Engine\nComment=Make 3D, 2D and XR games\n\
         Exec={}\nIcon={APP_ID}\nTerminal=false\nCategories=Development;IDE;\nKeywords=game;engine;editor;3D;2D;XR;\n\
         StartupNotify=true\nStartupWMClass={APP_ID}\n",
        exec_quote(exe)
    )
}

#[cfg(not(target_os = "macos"))]
fn install_here() -> Result<PathBuf, String> {
    use crate::core::write_file;
    let data = data_home()?;
    let icons = data.join("icons/hicolor");
    let svg = icons.join(format!("scalable/apps/{APP_ID}.svg"));
    let png = icons.join(format!("128x128/apps/{APP_ID}.png"));
    write_file(&svg, include_str!("../../../assets/icon.svg"))?;
    std::fs::create_dir_all(png.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&png, include_bytes!("../../../assets/icon.png")).map_err(|e| format!("{}: {e}", png.display()))?;
    let entry = place()?;
    write_file(&entry, &desktop_entry(&exe()?))?;
    // Only speeds things up where they exist; menus also notice new files on their own.
    let quiet = |c: &mut std::process::Command| _ = c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    quiet(std::process::Command::new("update-desktop-database").arg(data.join("applications")));
    quiet(std::process::Command::new("gtk-update-icon-cache").args(["--quiet", "--ignore-theme-index"]).arg(&icons));
    Ok(entry)
}

// ---- macOS ---------------------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn place() -> Result<PathBuf, String> {
    Ok(std::env::home_dir().ok_or("no home folder")?.join("Applications/Dumb Engine.app"))
}

/// An icon file with one 512 by 512 PNG in it, which macOS scales down for the smaller sizes.
#[cfg(any(target_os = "macos", test))]
fn icns(png: &[u8]) -> Vec<u8> {
    let len = |n: usize| (n as u32).to_be_bytes();
    let mut b = Vec::with_capacity(png.len() + 16);
    b.extend(b"icns");
    b.extend(len(png.len() + 16));
    b.extend(b"ic09");
    b.extend(len(png.len() + 8));
    b.extend(png);
    b
}

#[cfg(target_os = "macos")]
fn install_here() -> Result<PathBuf, String> {
    use crate::core::write_file;
    use std::process::{Command, Stdio};
    let app = place()?;
    let c = app.join("Contents");
    let v = env!("CARGO_PKG_VERSION");
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>dumb</string><key>CFBundleIdentifier</key><string>net.dumbengine.editor</string>\
         <key>CFBundleName</key><string>Dumb Engine</string><key>CFBundleDisplayName</key><string>Dumb Engine</string><key>CFBundleIconFile</key><string>dumb</string>\
         <key>CFBundlePackageType</key><string>APPL</string><key>CFBundleShortVersionString</key><string>{v}</string><key>CFBundleVersion</key><string>{v}</string>\
         <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string><key>NSHighResolutionCapable</key><true/></dict></plist>\n"
    );
    write_file(&c.join("Info.plist"), &plist)?;
    let write = |p: PathBuf, bytes: &[u8]| -> Result<(), String> {
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&p, bytes).map_err(|e| format!("{}: {e}", p.display()))
    };
    write(c.join("Resources/dumb.icns"), &icns(include_bytes!("../../../assets/icon-macos.png")))?;
    // A copy and not a link: macOS only counts a program as part of the app when it is inside it.
    let bin = c.join("MacOS/dumb");
    let me = exe()?;
    if me != bin {
        std::fs::create_dir_all(bin.parent().unwrap()).map_err(|e| e.to_string())?;
        // Replaced and not overwritten, in case that copy is running.
        let tmp = bin.with_extension("new");
        std::fs::copy(&me, &tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &bin).map_err(|e| e.to_string())?;
    }
    let quiet = |c: &mut Command| c.stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    // Seals the whole bundle, as the copy's own signature does not cover Info.plist and the icon.
    quiet(Command::new("codesign").args(["--force", "--sign", "-"]).arg(&app));
    // Finder, Launchpad and Spotlight would find it later on their own.
    quiet(Command::new("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister").arg("-f").arg(&app));
    Ok(app)
}

// ---- both ----------------------------------------------------------------------------------------

/// Adds the app, or updates it to this copy of `dumb`. Returns where it is.
pub fn install() -> Result<PathBuf, String> {
    if !SUPPORTED {
        return Err("adding the app is only done on Linux and macOS so far".into());
    }
    install_here()
}

/// Whether the app exists. On Linux it must also start this very program; on macOS it has a copy,
/// which `codesign` changes, so it cannot be compared.
pub fn installed() -> bool {
    let Ok(p) = place() else { return false };
    #[cfg(target_os = "macos")]
    return p.join("Contents/Info.plist").exists();
    #[cfg(not(target_os = "macos"))]
    std::fs::read_to_string(p).is_ok_and(|s| exe().is_ok_and(|e| s.contains(&exec_quote(&e))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_quotes_the_program() {
        let e = desktop_entry(Path::new("/home/a b/100%/$x\"y/dumb"));
        assert!(e.contains("Exec=\"/home/a b/100%%/\\\\$x\\\\\"y/dumb\"\n"), "{e}");
        assert!(e.contains(&format!("StartupWMClass={APP_ID}\n")) && e.contains(&format!("Icon={APP_ID}\n")));
    }

    #[test]
    fn icns_has_one_png() {
        let i = icns(b"PNG!");
        assert_eq!(&i[..4], b"icns");
        assert_eq!(u32::from_be_bytes(i[4..8].try_into().unwrap()) as usize, i.len());
        assert_eq!(&i[8..12], b"ic09");
        assert_eq!(&i[16..], b"PNG!");
    }
}
