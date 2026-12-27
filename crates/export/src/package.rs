//! Turns a built binary and a pak into something people can install.

use crate::project::write;
use crate::*;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub struct Ctx<'a> {
    pub project: &'a Project,
    pub settings: &'a Settings,
    pub xr: bool,
    pub net: bool,
    pub out: &'a Path,
    pub pak: &'a [u8],
    pub notices: &'a str,
    pub built: &'a Path,
}

fn file_name(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '_' }).collect();
    if n.trim().is_empty() { "game".into() } else { n.trim().into() }
}
fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
fn size(p: &Path) -> u64 {
    fs::metadata(p).map_or(0, |m| m.len())
}
fn copy(a: &Path, b: &Path) -> Result<(), String> {
    fs::copy(a, b).map(drop).map_err(|e| format!("copy {} to {}: {e}", a.display(), b.display()))
}

impl Ctx<'_> {
    pub fn desktop(&self, target: &str, swift: bool) -> Result<(PathBuf, u64), String> {
        let ext = if target.starts_with("windows") { ".exe" } else { "" };
        let name = file_name(&self.project.manifest.name);
        let exe = self.out.join(format!("{name}{ext}"));
        copy(&self.built.join(format!("game_launcher{ext}")), &exe)?;
        let bin = size(&exe);
        if self.settings.embed_assets.unwrap_or(true) {
            use std::io::Write;
            let f = fs::OpenOptions::new().append(true).open(&exe);
            f.and_then(|mut f| f.write_all(self.pak)).map_err(|e| format!("{}: {e}", exe.display()))?;
        } else {
            write(&self.out.join("data.dpak"), self.pak)?;
        }
        if swift {
            compile_swift(self.project, &self.out.join(crate::modules::library_name("game_swift")), true)?;
        }
        write(&self.out.join("THIRD_PARTY.txt"), self.notices)?;
        Ok((self.out.into(), bin))
    }

    /// An `.app` bundle. macOS bundles run as they are; iOS ones must be signed with a real identity.
    pub fn apple(&self, target: &str) -> Result<(PathBuf, u64), String> {
        let ios = target.starts_with("ios");
        let m = &self.project.manifest;
        let name = file_name(&m.name);
        let app = self.out.join(format!("{name}.app"));
        let (bin_dir, res) = if ios { (app.clone(), app.clone()) } else { (app.join("Contents/MacOS"), app.join("Contents/Resources")) };
        fs::create_dir_all(&bin_dir).map_err(|e| e.to_string())?;
        let exe = bin_dir.join("game");
        copy(&self.built.join("game_launcher"), &exe)?;
        write(&res.join("data.dpak"), self.pak)?;
        write(&res.join("THIRD_PARTY.txt"), self.notices)?;
        let extra = if ios {
            "<key>LSRequiresIPhoneOS</key><true/><key>UILaunchScreen</key><dict/><key>MinimumOSVersion</key><string>15.0</string>\
             <key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>\
             <key>UIRequiredDeviceCapabilities</key><array><string>metal</string><string>arm64</string></array>"
        } else {
            "<key>NSHighResolutionCapable</key><true/><key>LSMinimumSystemVersion</key><string>11.0</string>"
        };
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>game</string><key>CFBundleIdentifier</key><string>{}</string>\
             <key>CFBundleName</key><string>{}</string><key>CFBundlePackageType</key><string>APPL</string>\
             <key>CFBundleShortVersionString</key><string>{v}</string><key>CFBundleVersion</key><string>{v}</string>{extra}</dict></plist>\n",
            xml(&m.id),
            xml(&m.name),
            v = xml(&m.version),
        );
        write(&if ios { app.join("Info.plist") } else { app.join("Contents/Info.plist") }, plist)?;
        let id = self.settings.sign_identity.as_deref().unwrap_or("-");
        run(Command::new("codesign").args(["--force", "--deep", "--sign", id]).arg(&app), "codesign")?;
        Ok((app, size(&exe)))
    }

    /// An APK built with the SDK's own tools. No Gradle, no Java code.
    pub fn android(&self, target: &str) -> Result<(PathBuf, u64), String> {
        let sdk = android_sdk()?;
        let tools = newest(&sdk.join("build-tools")).ok_or("Android build-tools are not installed")?;
        let platform = newest(&sdk.join("platforms")).ok_or("no Android platform is installed")?;
        let api: u32 = platform.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("android-")?.split('.').next()?.parse().ok()).unwrap_or(35);
        let (s, m) = (self.settings, &self.project.manifest);
        let (min, tgt) = (s.min_sdk.unwrap_or(29), s.target_sdk.unwrap_or(if self.xr { 32 } else { api }));
        let abi = if target.ends_with("x64") { "x86_64" } else { "arm64-v8a" };
        let stage = self.project.work_dir().join("export/apk-stage");
        let _ = fs::remove_dir_all(&stage); // ours, inside .dumb
        let libs = stage.join("lib").join(abi);
        fs::create_dir_all(&libs).map_err(|e| e.to_string())?;
        copy(&self.built.join("libgame_launcher.so"), &libs.join("libgame_launcher.so"))?;
        if self.xr {
            let l = s.openxr_loader.as_deref().ok_or(
                "Android headsets need the Khronos OpenXR loader inside the APK. Download org.khronos.openxr:openxr_loader_for_android \
                 from Maven Central, take libopenxr_loader.so for arm64-v8a out of the .aar, put it in your project and set \
                 openxr_loader = \"path/to/libopenxr_loader.so\" in export.toml",
            )?;
            copy(&self.project.root.join(l), &libs.join("libopenxr_loader.so"))?;
        }
        write(&stage.join("assets/data.dpak"), self.pak)?;
        write(&stage.join("assets/THIRD_PARTY.txt"), self.notices)?;

        let mut perms = s.permissions.clone();
        let mut features = String::from("<uses-feature android:name=\"android.hardware.vulkan.version\" android:version=\"0x401000\" android:required=\"true\"/>\n");
        let (mut category, mut meta) = (String::new(), String::new());
        if self.net {
            perms.push("android.permission.INTERNET".into());
        }
        if self.xr {
            perms.extend(["org.khronos.openxr.permission.OPENXR", "org.khronos.openxr.permission.OPENXR_SYSTEM", "com.oculus.permission.HAND_TRACKING"].map(String::from));
            features += "<uses-feature android:name=\"android.hardware.vr.headtracking\" android:version=\"1\" android:required=\"true\"/>\n\
                         <uses-feature android:name=\"oculus.software.handtracking\" android:required=\"false\"/>\n";
            category += "<category android:name=\"com.oculus.intent.category.VR\"/><category android:name=\"org.khronos.openxr.intent.category.IMMERSIVE_HMD\"/>";
            meta += "<meta-data android:name=\"com.oculus.supportedDevices\" android:value=\"quest2|questpro|quest3|quest3s\"/>\n\
                     <meta-data android:name=\"com.oculus.handtracking.version\" android:value=\"V2.0\"/>\n";
        }
        let perms: String = perms.iter().map(|p| format!("<uses-permission android:name=\"{}\"/>\n", xml(p))).collect();
        let queries = if self.xr {
            "<queries><provider android:authorities=\"org.khronos.openxr.runtime_broker;org.khronos.openxr.system_runtime_broker\"/>\
             <intent><action android:name=\"org.khronos.openxr.OpenXRRuntimeService\"/></intent></queries>\n"
        } else {
            ""
        };
        let orientation = if self.xr { "landscape" } else { "fullSensor" };
        let manifest = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="{id}" android:versionCode="{code}" android:versionName="{ver}">
<uses-sdk android:minSdkVersion="{min}" android:targetSdkVersion="{tgt}"/>
{perms}{features}{queries}<application android:label="{label}" android:hasCode="false" android:extractNativeLibs="false" android:allowBackup="false">
{meta}<activity android:name="android.app.NativeActivity" android:exported="true" android:launchMode="singleTask" android:screenOrientation="{orientation}"
 android:theme="@android:style/Theme.NoTitleBar.Fullscreen" android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|keyboard|keyboardHidden|navigation|uiMode|density">
<meta-data android:name="android.app.lib_name" android:value="game_launcher"/>
<intent-filter><action android:name="android.intent.action.MAIN"/><category android:name="android.intent.category.LAUNCHER"/>{category}</intent-filter>
</activity></application></manifest>
"#,
            id = xml(&m.id),
            code = s.version_code.unwrap_or(1),
            ver = xml(&m.version),
            label = xml(s.title.as_ref().unwrap_or(&m.name)),
        );
        let mf = stage.join("AndroidManifest.xml");
        write(&mf, manifest)?;

        let raw = stage.join("unaligned.apk");
        // Native libraries and the pak are stored uncompressed so Android can map them directly from the
        // APK; the pak is already compressed inside.
        run(
            Command::new(tools.join("aapt2")).arg("link").arg("--manifest").arg(&mf).arg("-I").arg(platform.join("android.jar")).arg("-o").arg(&raw).args(["-A"]).arg(stage.join("assets")).args(["-0", "dpak"]),
            "aapt2",
        )?;
        let files: Vec<String> = fs::read_dir(&libs).map_err(|e| e.to_string())?.flatten().map(|f| format!("lib/{abi}/{}", f.file_name().to_string_lossy())).collect();
        run(Command::new(tools.join("aapt")).current_dir(&stage).args(["add", "-0", ""]).arg(&raw).args(&files), "aapt")?;
        let aligned = stage.join("aligned.apk");
        run(Command::new(tools.join("zipalign")).args(["-f", "-P", "16", "4"]).arg(&raw).arg(&aligned), "zipalign")?;

        let apk = self.out.join(format!("{}.apk", file_name(&m.name)));
        let (ks, alias) = match &s.keystore {
            Some(k) => (self.project.root.join(k), s.keystore_alias.clone().ok_or("keystore_alias is not set")?),
            None => (debug_keystore()?, "androiddebugkey".into()),
        };
        // Real passwords come from the environment, never from a file that might be committed.
        let pass = match s.keystore {
            Some(_) => "env:DUMB_KEYSTORE_PASSWORD",
            None => "pass:android",
        };
        run(Command::new(tools.join("apksigner")).args(["sign", "--ks-key-alias", &alias, "--ks-pass", pass, "--ks"]).arg(ks).arg("--out").arg(&apk).arg(&aligned), "apksigner")?;
        let _ = fs::remove_file(apk.with_extension("apk.idsig"));
        // Android refuses to install compressed libraries when they are not to be extracted.
        if size(&apk) < size(&libs.join("libgame_launcher.so")) {
            return Err(format!("{}: aapt compressed the game's library; please report this", apk.display()));
        }
        Ok((apk, size(&libs.join("libgame_launcher.so"))))
    }
}

fn android_sdk() -> Result<PathBuf, String> {
    ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .chain(std::env::home_dir().into_iter().flat_map(|h| [h.join("Android/Sdk"), h.join("Library/Android/sdk"), h.join("AppData/Local/Android/Sdk")]))
        .find(|p| p.join("build-tools").exists())
        .ok_or("Android SDK not found; install it and set ANDROID_HOME".into())
}

/// The highest-versioned folder in a directory.
fn newest(dir: &Path) -> Option<PathBuf> {
    let key = |p: &PathBuf| -> Vec<u32> {
        let n = p.file_name().unwrap().to_string_lossy().into_owned();
        n.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect()
    };
    fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).max_by_key(key)
}

/// Compiler and linker settings for cargo and the C physics libraries.
pub fn android_env(c: &mut Command, triple: &str, min_sdk: u32) -> Result<(), String> {
    let ndk = match std::env::var_os("ANDROID_NDK_HOME").filter(|v| !v.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => newest(&android_sdk()?.join("ndk")).ok_or("Android NDK not found; install one with sdkmanager or set ANDROID_NDK_HOME")?,
    };
    let host = if cfg!(target_os = "windows") { "windows-x86_64" } else if cfg!(target_os = "macos") { "darwin-x86_64" } else { "linux-x86_64" };
    let bin = ndk.join("toolchains/llvm/prebuilt").join(host).join("bin");
    let clang = bin.join(format!("{triple}{min_sdk}-clang{}", if cfg!(windows) { ".cmd" } else { "" }));
    if !clang.exists() {
        return Err(format!("{} does not exist; is min_sdk supported by the installed NDK?", clang.display()));
    }
    let under = triple.replace('-', "_");
    c.env(format!("CARGO_TARGET_{}_LINKER", under.to_uppercase()), &clang);
    c.env(format!("CC_{under}"), &clang).env(format!("AR_{under}"), bin.join("llvm-ar"));
    // Android 15 devices may use 16 KiB pages.
    c.env(format!("CARGO_TARGET_{}_RUSTFLAGS", under.to_uppercase()), "-Clink-arg=-Wl,-z,max-page-size=16384");
    Ok(())
}

fn debug_keystore() -> Result<PathBuf, String> {
    let ks = std::env::home_dir().ok_or("no home folder")?.join(".android/debug.keystore");
    if !ks.exists() {
        fs::create_dir_all(ks.parent().unwrap()).map_err(|e| e.to_string())?;
        let args = "-genkeypair -storepass android -keypass android -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 -dname CN=Debug -keystore";
        run(Command::new("keytool").args(args.split(' ')).arg(&ks), "keytool")?;
    }
    Ok(ks)
}
