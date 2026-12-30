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
    /// For headsets with Android, unless the project has its own.
    pub loader: Option<Loader>,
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

    pub fn android(&self, target: &str) -> Result<(PathBuf, u64), String> {
        let (s, m) = (self.settings, &self.project.manifest);
        let mut permissions = s.permissions.clone();
        if self.net {
            permissions.push("android.permission.INTERNET".into());
        }
        let own = s.openxr_loader.as_ref().map(|l| self.project.root.join(l));
        let lib = self.built.join("libgame_launcher.so");
        let apk = Apk {
            id: &m.id,
            label: s.title.as_ref().unwrap_or(&m.name),
            version: &m.version,
            version_code: s.version_code.unwrap_or(1),
            min_sdk: s.min_sdk.unwrap_or(29),
            target_sdk: s.target_sdk.or(self.xr.then_some(32)),
            abi: abi(target),
            lib: &lib,
            loader: own.as_deref().or(self.loader.as_ref().map(|l| l.lib.as_path())).filter(|_| self.xr),
            headset_only: self.xr,
            permissions,
            icon: None,
            assets: &[("data.dpak", self.pak), ("THIRD_PARTY.txt", self.notices.as_bytes())],
            keystore: match &s.keystore {
                Some(k) => Some((self.project.root.join(k), s.keystore_alias.clone().ok_or("keystore_alias is not set")?)),
                None => None,
            },
        };
        let out = self.out.join(format!("{}.apk", file_name(&m.name)));
        apk.build(&self.project.work_dir().join("export/apk-stage"), &out)?;
        Ok((out, size(&lib)))
    }
}

pub fn abi(target: &str) -> &'static str {
    if target.ends_with("x64") { "x86_64" } else { "arm64-v8a" }
}

/// An app for Android, built with the SDK's own tools. No Gradle, no Java code.
pub struct Apk<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub version: &'a str,
    pub version_code: u32,
    pub min_sdk: u32,
    /// Otherwise that of the newest platform installed.
    pub target_sdk: Option<u32>,
    pub abi: &'a str,
    /// The program.
    pub lib: &'a Path,
    /// For headsets: `libopenxr_loader.so`.
    pub loader: Option<&'a Path>,
    pub headset_only: bool,
    pub permissions: Vec<String>,
    pub icon: Option<&'a Path>,
    /// Names ending in `.dpak` are not compressed.
    pub assets: &'a [(&'a str, &'a [u8])],
    /// And the name of the key in it. Otherwise a debug key.
    pub keystore: Option<(PathBuf, String)>,
}

impl Apk<'_> {
    /// Uses the folder `stage`, which is emptied. Returns the size of the result.
    pub fn build(&self, stage: &Path, apk: &Path) -> Result<u64, String> {
        let sdk = android_sdk()?;
        let tools = newest(&sdk.join("build-tools")).ok_or("Android build-tools are not installed")?;
        let platform = newest(&sdk.join("platforms")).ok_or("no Android platform is installed")?;
        let api: u32 = platform.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("android-")?.split('.').next()?.parse().ok()).unwrap_or(35);
        let (min, tgt, abi) = (self.min_sdk, self.target_sdk.unwrap_or(api), self.abi);
        let _ = fs::remove_dir_all(stage); // ours, in .dumb or the cache
        let libs = stage.join("lib").join(abi);
        fs::create_dir_all(&libs).map_err(|e| e.to_string())?;
        let program = self.lib.file_name().and_then(|n| n.to_str()).ok_or("bad library name")?;
        copy(self.lib, &libs.join(program))?;
        for (name, b) in self.assets {
            write(&stage.join("assets").join(name), b)?;
        }

        let mut perms = self.permissions.clone();
        let mut features = String::from("<uses-feature android:name=\"android.hardware.vulkan.version\" android:version=\"0x401000\" android:required=\"true\"/>\n");
        let (mut category, mut meta, mut queries, mut orientation) = ("", "", "", "fullSensor");
        if let Some(l) = self.loader {
            copy(l, &libs.join("libopenxr_loader.so"))?;
            perms.extend(["org.khronos.openxr.permission.OPENXR", "org.khronos.openxr.permission.OPENXR_SYSTEM", "com.oculus.permission.HAND_TRACKING"].map(String::from));
            features += &format!("<uses-feature android:name=\"android.hardware.vr.headtracking\" android:version=\"1\" android:required=\"{}\"/>\n", self.headset_only);
            features += "<uses-feature android:name=\"oculus.software.handtracking\" android:required=\"false\"/>\n";
            category = "<category android:name=\"com.oculus.intent.category.VR\"/><category android:name=\"org.khronos.openxr.intent.category.IMMERSIVE_HMD\"/>";
            meta = "<meta-data android:name=\"com.oculus.supportedDevices\" android:value=\"quest2|questpro|quest3|quest3s\"/>\n\
                    <meta-data android:name=\"com.oculus.handtracking.version\" android:value=\"V2.0\"/>\n";
            queries = "<queries><provider android:authorities=\"org.khronos.openxr.runtime_broker;org.khronos.openxr.system_runtime_broker\"/>\
                       <intent><action android:name=\"org.khronos.openxr.OpenXRRuntimeService\"/></intent></queries>\n";
        }
        if self.headset_only {
            orientation = "landscape";
        }
        let perms: String = perms.iter().map(|p| format!("<uses-permission android:name=\"{}\"/>\n", xml(p))).collect();
        let icon = if self.icon.is_some() { " android:icon=\"@mipmap/icon\"" } else { "" };
        let manifest = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="{id}" android:versionCode="{code}" android:versionName="{ver}">
<uses-sdk android:minSdkVersion="{min}" android:targetSdkVersion="{tgt}"/>
{perms}{features}{queries}<application android:label="{label}"{icon} android:hasCode="false" android:extractNativeLibs="false" android:allowBackup="false">
{meta}<activity android:name="android.app.NativeActivity" android:exported="true" android:launchMode="singleTask" android:screenOrientation="{orientation}"
 android:theme="@android:style/Theme.NoTitleBar.Fullscreen" android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|keyboard|keyboardHidden|navigation|uiMode|density">
<meta-data android:name="android.app.lib_name" android:value="{program}"/>
<intent-filter><action android:name="android.intent.action.MAIN"/><category android:name="android.intent.category.LAUNCHER"/>{category}</intent-filter>
</activity></application></manifest>
"#,
            id = xml(self.id),
            code = self.version_code,
            ver = xml(self.version),
            label = xml(self.label),
            program = program.trim_start_matches("lib").trim_end_matches(".so"),
        );
        let mf = stage.join("AndroidManifest.xml");
        write(&mf, manifest)?;

        let raw = stage.join("unaligned.apk");
        // Native libraries and the pak are stored uncompressed so Android can map them directly from the
        // APK; the pak is already compressed inside.
        let mut link = Command::new(tools.join("aapt2"));
        link.arg("link").arg("--manifest").arg(&mf).arg("-I").arg(platform.join("android.jar")).arg("-o").arg(&raw).args(["-A"]).arg(stage.join("assets")).args(["-0", "dpak"]);
        if let Some(i) = self.icon {
            let (png, res) = (stage.join("res/mipmap/icon.png"), stage.join("res.zip"));
            fs::create_dir_all(png.parent().unwrap()).map_err(|e| e.to_string())?;
            copy(i, &png)?;
            run(Command::new(tools.join("aapt2")).arg("compile").arg("-o").arg(&res).arg(&png), "aapt2")?;
            link.arg(res);
        }
        run(&mut link, "aapt2")?;
        let files: Vec<String> = fs::read_dir(&libs).map_err(|e| e.to_string())?.flatten().map(|f| format!("lib/{abi}/{}", f.file_name().to_string_lossy())).collect();
        run(Command::new(tools.join("aapt")).current_dir(stage).args(["add", "-0", ""]).arg(&raw).args(&files), "aapt")?;
        let aligned = stage.join("aligned.apk");
        run(Command::new(tools.join("zipalign")).args(["-f", "-P", "16", "4"]).arg(&raw).arg(&aligned), "zipalign")?;

        // Real passwords come from the environment, never from a file that might be committed.
        let (ks, alias, pass) = match &self.keystore {
            Some((k, alias)) => (k.clone(), alias.as_str(), "env:DUMB_KEYSTORE_PASSWORD"),
            None => (debug_keystore()?, "androiddebugkey", "pass:android"),
        };
        if let Some(d) = apk.parent() {
            fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        run(Command::new(tools.join("apksigner")).args(["sign", "--ks-key-alias", alias, "--ks-pass", pass, "--ks"]).arg(ks).arg("--out").arg(apk).arg(&aligned), "apksigner")?;
        let _ = fs::remove_file(apk.with_extension("apk.idsig"));
        // Android refuses to install compressed libraries when they are not to be extracted.
        if size(apk) < size(self.lib) {
            return Err(format!("{}: aapt compressed the program; please report this", apk.display()));
        }
        Ok(size(apk))
    }
}

/// Khronos' OpenXR loader, which apps have to bring along, and its license.
pub struct Loader {
    pub lib: PathBuf,
    pub license: PathBuf,
}

/// Downloads it once, from where Khronos publishes it.
pub fn openxr_loader(abi: &str) -> Result<Loader, String> {
    const VERSION: &str = "1.1.67";
    let third = home::third_party_dir();
    let dir = third.join(format!("openxr-loader-{VERSION}"));
    if !dir.exists() {
        let name = format!("openxr_loader_for_android-{VERSION}.aar");
        let url = format!("https://repo1.maven.org/maven2/org/khronos/openxr/openxr_loader_for_android/{VERSION}/{name}");
        let tmp = third.join(format!(".tmp-openxr-{}", std::process::id()));
        fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let get = || -> Result<(), String> {
            run(Command::new("curl").current_dir(&tmp).args(["--fail", "--silent", "--show-error", "--location", "--connect-timeout", "15", "--max-time", "300", "--output", &name, &url]), "Downloading the OpenXR loader")?;
            // It is a zip file. Not every system has the same program for those; the JDK, which signing needs, has one.
            let mut tries = [("unzip", ["-q", &name]), ("jar", ["xf", &name]), ("tar", ["-xf", &name])].into_iter().map(|(p, a)| run(Command::new(p).current_dir(&tmp).args(a), p));
            if !tries.any(|r| r.is_ok()) {
                return Err(format!("cannot unpack {name}: neither unzip nor jar works"));
            }
            fs::remove_file(tmp.join(&name)).map_err(|e| e.to_string())?;
            // It only gets this name once complete.
            fs::rename(&tmp, &dir).or_else(|e| if dir.exists() { Ok(()) } else { Err(format!("{}: {e}", dir.display())) })
        };
        let r = get();
        let _ = fs::remove_dir_all(&tmp);
        r.map_err(|e| format!("{e}\nTo use one that you have, set openxr_loader in export.toml"))?;
    }
    Ok(Loader { lib: dir.join("jni").join(abi).join("libopenxr_loader.so"), license: dir.join("META-INF/LICENSE") })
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
