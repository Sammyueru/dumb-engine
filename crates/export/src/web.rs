//! Games for browsers: WebAssembly, a page that starts them, and WebXR.

use crate::project::write;
use crate::*;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// Compilers for the C parts (zstd, Box3D, Box2D). Apple's clang has no WebAssembly, and Emscripten is not
/// needed: `dumb_physics` brings the little of a C library that they use.
pub fn env(c: &mut Command, simd: bool) -> Result<(), String> {
    let (clang, ar) = clang()?;
    c.env("CC_wasm32_unknown_unknown", clang).env("AR_wasm32_unknown_unknown", ar);
    // Every browser with WebGPU runs SIMD; the build for WebGL leaves it out.
    c.env("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS", if simd { "-Ctarget-feature=+simd128" } else { "" });
    Ok(())
}

fn clang() -> Result<(PathBuf, PathBuf), String> {
    if let (Some(cc), Some(ar)) = (std::env::var_os("CC_wasm32_unknown_unknown"), std::env::var_os("AR_wasm32_unknown_unknown")) {
        return Ok((cc.into(), ar.into()));
    }
    let wasm = |c: &Path| Command::new(c).arg("-print-targets").output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("wasm32"));
    let mut places: Vec<PathBuf> = ["/opt/homebrew/opt/llvm/bin", "/usr/local/opt/llvm/bin"].iter().map(|d| Path::new(d).join("clang")).collect();
    places.push("clang".into());
    places.extend((14..=30).rev().map(|v| PathBuf::from(format!("clang-{v}"))));
    let clang = places.into_iter().find(|c| wasm(c)).ok_or(
        "the web needs a clang that can make WebAssembly, for the parts in C. Install LLVM (on a Mac: brew install llvm; on Linux: the clang and llvm packages), or set CC_wasm32_unknown_unknown and AR_wasm32_unknown_unknown",
    )?;
    // llvm-ar next to it, or one with the same version suffix.
    let name = clang.file_name().unwrap().to_string_lossy().replace("clang", "llvm-ar");
    let ar = clang.parent().filter(|d| !d.as_os_str().is_empty()).map_or_else(|| PathBuf::from(&name), |d| d.join(&name));
    let ok = |a: &Path| Command::new(a).arg("--version").output().is_ok_and(|o| o.status.success());
    let ar = [ar, "llvm-ar".into()].into_iter().find(|a| ok(a)).ok_or("llvm-ar is missing; it comes with LLVM")?;
    Ok((clang, ar))
}

/// wasm-bindgen must have exactly the version of the crate in the lock file. It is installed once into the
/// cache, unless the one on the PATH fits.
fn wasm_bindgen(lock: &Path, say: Progress) -> Result<PathBuf, String> {
    let lock = fs::read_to_string(lock).map_err(|e| format!("{}: {e}", lock.display()))?;
    let version = lock
        .split("[[package]]")
        .find_map(|p| p.contains("name = \"wasm-bindgen\"\n").then(|| p.split("version = \"").nth(1)?.split('"').next()).flatten())
        .ok_or("wasm-bindgen is not in Cargo.lock")?
        .to_string();
    let fits = |p: &Path| Command::new(p).arg("--version").output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim().ends_with(&version));
    if fits(Path::new("wasm-bindgen")) {
        return Ok("wasm-bindgen".into());
    }
    let root = cache_dir().join("tools").join(format!("wasm-bindgen-{version}"));
    let exe = root.join("bin").join(format!("wasm-bindgen{}", std::env::consts::EXE_SUFFIX));
    if !fits(&exe) {
        say(&format!("Installing wasm-bindgen {version}; this happens once"));
        let mut c = Command::new("cargo");
        c.args(["install", "wasm-bindgen-cli", "--locked", "--quiet", "--version", &format!("={version}"), "--root"]).arg(&root);
        run(&mut c, "Installing wasm-bindgen")?;
    }
    Ok(exe)
}

impl package::Ctx<'_> {
    /// A folder to put on a web server: the page, the game's code for WebGPU and maybe WebGL, and its data.
    pub fn web(&self, webgl: Option<&Path>, launcher: &Path, say: Progress) -> Result<(PathBuf, u64), String> {
        let bindgen = wasm_bindgen(&launcher.join("Cargo.lock"), say)?;
        let opt = Command::new("wasm-opt").arg("--version").output().is_ok_and(|o| o.status.success());
        if !opt {
            say("wasm-opt is not installed; with it (from Binaryen), the game would be smaller");
        }
        for (dir, name, simd) in [(Some(self.built), "game", true), (webgl, "game-gl", false)] {
            let Some(dir) = dir else { continue };
            let mut c = Command::new(&bindgen);
            c.args(["--target", "web", "--no-typescript", "--out-name", name, "--out-dir"]).arg(self.out).arg(dir.join("game_launcher.wasm"));
            run(&mut c, "wasm-bindgen")?;
            if opt {
                let wasm = self.out.join(format!("{name}_bg.wasm"));
                let level = if self.settings.opt.as_deref() == Some("size") { "-Oz" } else { "-O3" };
                // What Rust's wasm32 target uses, so that nothing newer sneaks in.
                let mut c = Command::new("wasm-opt");
                c.args([level, "--enable-bulk-memory", "--enable-nontrapping-float-to-int", "--enable-sign-ext", "--enable-mutable-globals", "--enable-reference-types", "--enable-multivalue"]);
                if simd {
                    c.arg("--enable-simd");
                }
                run(c.arg(&wasm).arg("-o").arg(&wasm), "wasm-opt")?;
            }
        }
        write(&self.out.join("data.dpak"), self.pak)?;
        write(&self.out.join("THIRD_PARTY.txt"), self.notices)?;
        let title = self.settings.title.as_ref().unwrap_or(&self.project.manifest.name);
        write(&self.out.join("index.html"), page(title, self.xr, webgl.is_some()))?;
        Ok((self.out.into(), fs::metadata(self.out.join("game_bg.wasm")).map_or(0, |m| m.len())))
    }
}

fn html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The page. It picks the build, fetches the data while the code compiles, and runs WebXR sessions; see
/// `webxr.rs` in dumb_xr for the other side.
pub fn page(title: &str, xr: bool, webgl: bool) -> String {
    PAGE.replace("{title}", &html(title)).replace("{xr}", if xr { "true" } else { "false" }).replace("{webgl}", if webgl { "true" } else { "false" })
}

const PAGE: &str = r#"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
html, body { margin: 0; height: 100%; background: #000; overflow: hidden; }
canvas { display: block; width: 100%; height: 100%; touch-action: none; outline: none; }
#note { position: fixed; inset: 0; display: flex; align-items: center; justify-content: center; padding: 2em; color: #bbb; font: 16px system-ui, sans-serif; text-align: center; }
#xr { position: fixed; right: 16px; bottom: 16px; display: none; padding: 10px 18px; border: 0; border-radius: 14px; background: #fff; color: #000; font: 600 16px system-ui, sans-serif; }
</style>
</head>
<body>
<div id="note">Loading...</div>
<button id="xr">VR</button>
<script type="module">
const XR = {xr}, WEBGL = {webgl};
const note = document.getElementById("note");
const fail = (e) => { note.textContent = String(e); throw e; };

let gpu = false;
try { gpu = !!navigator.gpu && !!(await navigator.gpu.requestAdapter()); } catch {}
const vr = XR && !!navigator.xr && await navigator.xr.isSessionSupported("immersive-vr").catch(() => false);
// WebXR draws with WebGPU only where the browser has XRGPUBinding.
const gl = WEBGL && (!gpu || (vr && !("XRGPUBinding" in window)));
if (!gpu && !gl) fail("This game needs a browser with WebGPU.");
if (vr && !gl) {
  // WebXR can only use a device of an adapter that asked for it.
  const ask = GPU.prototype.requestAdapter;
  GPU.prototype.requestAdapter = function (o) { return ask.call(this, { ...o, xrCompatible: true }); };
}

const name = gl ? "game-gl" : "game";
const data = fetch("data.dpak").then((r) => r.ok ? r.arrayBuffer() : Promise.reject(new Error("data.dpak: " + r.status)));
const game = await import("./" + name + ".js").catch(fail);
await game.default({ module_or_path: name + "_bg.wasm" }).catch(fail);
const pak = new Uint8Array(await data.catch(fail));
note.remove();
game.play(pak);

if (vr) {
  const button = document.getElementById("xr");
  const ar = await navigator.xr.isSessionSupported("immersive-ar").catch(() => false);
  button.style.display = "block";
  button.onclick = () => enter(ar).catch((e) => console.error(e));
  button.textContent = ar ? "VR / AR" : "VR";
}

// Must match webxr.rs.
const VIEW = 30, HAND = 23 + 25 * 16, FRAME = 2 + 2 * VIEW + 2 * HAND;
const put = (d, at, t) => {
  if (!t) return;
  const p = t.position, q = t.orientation;
  d.set([p.x, p.y, p.z, q.x, q.y, q.z, q.w], at);
};

async function enter(ar) {
  const features = ["local-floor", "hand-tracking"];
  const s = await navigator.xr.requestSession(ar ? "immersive-ar" : "immersive-vr",
    gl ? { optionalFeatures: features } : { requiredFeatures: ["webgpu"], optionalFeatures: features });
  let layer, binding;
  try {
    if (gl) {
      const context = document.querySelector("canvas").getContext("webgl2");
      await context.makeXRCompatible();
      layer = new XRWebGLLayer(s, context, { antialias: false, alpha: true });
      s.updateRenderState({ baseLayer: layer });
    } else {
      const [device, format] = game.dumb_xr_device();
      binding = new XRGPUBinding(s, device);
      layer = binding.createProjectionLayer({ colorFormat: format, textureType: "texture-array" });
      s.updateRenderState({ layers: [layer] });
    }
  } catch (e) {
    s.end();
    throw e;
  }
  const space = await s.requestReferenceSpace("local-floor").catch(() => s.requestReferenceSpace("local"));
  let visible = true;
  s.addEventListener("visibilitychange", () => visible = s.visibilityState === "visible");
  s.addEventListener("end", () => game.dumb_xr_ended());
  window.dumbXr = {
    end: () => s.end(),
    haptic: (hand, strength, seconds) => {
      for (const i of s.inputSources)
        if ((i.handedness === "left" ? 0 : 1) === hand) i.gamepad?.hapticActuators?.[0]?.pulse?.(strength, seconds * 1000);
    },
  };
  game.dumb_xr_started(s.environmentBlendMode === "alpha-blend", !!s.enabledFeatures?.includes("hand-tracking"));

  const d = new Float32Array(FRAME), joints = new Float32Array(25 * 16), spaces = new Map();
  const frame = (time, f) => {
    s.requestAnimationFrame(frame);
    const pose = f.getViewerPose(space);
    if (!pose || pose.views.length < 2) return;
    d.fill(0);
    d[0] = time;
    d[1] = visible ? 1 : 0;
    const textures = [];
    for (let i = 0; i < 2; i++) {
      const v = pose.views[i], at = 2 + i * VIEW;
      put(d, at, v.transform);
      d.set(v.projectionMatrix, at + 7);
      if (gl) {
        const p = layer.getViewport(v);
        d.set([p.x, p.y, p.width, p.height], at + 23);
      } else {
        const sub = binding.getViewSubImage(layer, v), p = sub.viewport;
        d.set([p.x, p.y, p.width, p.height, sub.getViewDescriptor?.().baseArrayLayer ?? i, sub.colorTexture.width, sub.colorTexture.height], at + 23);
        textures.push(sub.colorTexture);
      }
    }
    for (const i of s.inputSources) {
      if (i.handedness !== "left" && i.handedness !== "right") continue;
      const at = 2 + 2 * VIEW + (i.handedness === "left" ? 0 : 1) * HAND;
      if (i.hand) {
        if (!spaces.has(i.hand)) spaces.set(i.hand, Array.from(i.hand.values()));
        if (f.fillPoses(spaces.get(i.hand), space, joints)) {
          d[at + 22] = 1;
          d.set(joints, at + 23);
        }
      } else if (i.gamepad && i.gripSpace) {
        const b = i.gamepad.buttons, a = i.gamepad.axes;
        d[at] = 1;
        put(d, at + 1, f.getPose(i.gripSpace, space)?.transform);
        put(d, at + 8, f.getPose(i.targetRaySpace, space)?.transform);
        d.set([b[0]?.value ?? 0, b[1]?.value ?? 0, a[2] ?? 0, -(a[3] ?? 0), b[3]?.pressed ? 1 : 0, b[4]?.pressed ? 1 : 0, b[5]?.pressed ? 1 : 0], at + 15);
      }
    }
    game.dumb_xr_frame(d, textures, gl ? layer.framebuffer : null);
  };
  s.requestAnimationFrame(frame);
}
</script>
</body>
</html>
"#;
