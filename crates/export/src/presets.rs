//! `export.toml`: export presets, and the feature presets they share.

use crate::project::read;
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};
use toml::{Table, Value};

pub struct Target {
    pub name: &'static str,
    pub triple: &'static str,
    /// Label in the editor.
    pub title: &'static str,
}
pub const TARGETS: &[Target] = &[
    Target { name: "linux-x64", triple: "x86_64-unknown-linux-gnu", title: "Linux (x86-64)" },
    Target { name: "linux-arm64", triple: "aarch64-unknown-linux-gnu", title: "Linux (ARM64)" },
    Target { name: "windows-x64", triple: "x86_64-pc-windows-msvc", title: "Windows (x86-64)" },
    Target { name: "windows-x64-gnu", triple: "x86_64-pc-windows-gnu", title: "Windows (x86-64, MinGW)" },
    Target { name: "macos-arm64", triple: "aarch64-apple-darwin", title: "macOS (Apple silicon)" },
    Target { name: "macos-x64", triple: "x86_64-apple-darwin", title: "macOS (Intel)" },
    Target { name: "ios-arm64", triple: "aarch64-apple-ios", title: "iOS" },
    Target { name: "android-arm64", triple: "aarch64-linux-android", title: "Android and Quest (ARM64)" },
    Target { name: "android-x64", triple: "x86_64-linux-android", title: "Android emulator (x86-64)" },
    Target { name: "web", triple: "wasm32-unknown-unknown", title: "Web" },
];

/// Everything a preset can set. All optional; the defaults are documented in docs/usr/exporting.md.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    /// "speed" or "size".
    pub opt: Option<String>,
    pub zstd_level: Option<i32>,
    /// Larger textures are scaled down to this many pixels.
    pub max_texture: Option<u32>,
    pub bake_meshes: Option<bool>,
    /// Make the meshes of behaviors with a `body` now, for the values they have in scenes.
    pub bake_models: Option<bool>,
    pub prune_unused: Option<bool>,
    /// Append the assets to the executable instead of writing a separate file.
    pub embed_assets: Option<bool>,
    /// Folder prefixes or `*.ext`; assets matching `exclude` are left out unless in `include`.
    pub include: Vec<String>,
    pub exclude: Vec<String>,

    // Engine parts. Unset means "if the project uses it".
    pub physics3d: Option<bool>,
    pub physics2d: Option<bool>,
    pub circuits: Option<bool>,
    pub text: Option<bool>,
    pub net: Option<bool>,
    pub xr: Option<bool>,
    /// OpenGL ES fallback for devices without Vulkan. On the web: a second build with WebGL 2.
    pub gles: Option<bool>,
    pub dx12: Option<bool>,
    /// Include the project's Swift code. Set to false to export without it on purpose.
    pub swift: Option<bool>,
    /// Cargo features of the game crate.
    pub game_features: Vec<String>,

    pub title: Option<String>,
    pub scene: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fullscreen: Option<bool>,
    pub vsync: Option<bool>,
    pub samples: Option<u32>,
    pub shadows: Option<bool>,
    pub tick_rate: Option<u32>,

    pub min_sdk: Option<u32>,
    pub target_sdk: Option<u32>,
    pub version_code: Option<u32>,
    pub permissions: Vec<String>,
    /// Path to libopenxr_loader.so for Android headsets, relative to the project.
    pub openxr_loader: Option<String>,
    pub keystore: Option<String>,
    pub keystore_alias: Option<String>,
    /// Code signing identity on Apple platforms.
    pub sign_identity: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Presets {
    pub features: BTreeMap<String, Table>,
    pub presets: BTreeMap<String, Table>,
}

/// A preset with all of its feature presets applied.
#[derive(Clone, Debug)]
pub struct Resolved {
    pub name: String,
    pub target: String,
    pub settings: Settings,
    /// Setting, value and where it came from: a feature preset's name, or the preset itself.
    pub origin: BTreeMap<String, (Value, String)>,
}

impl Presets {
    pub fn load(root: &Path) -> Result<Self, String> {
        let f = root.join("export.toml");
        Self::parse(&read(&f)?).map_err(|e| format!("{}: {e}", f.display()))
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        let mut t: Table = s.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let mut section = |k: &str| -> Result<BTreeMap<String, Table>, String> {
            let Some(v) = t.remove(k) else { return Ok(BTreeMap::new()) };
            let Value::Table(v) = v else { return Err(format!("`{k}` must be a table")) };
            v.into_iter().map(|(n, v)| if let Value::Table(v) = v { Ok((n, v)) } else { Err(format!("[{k}.{n}] must be a table")) }).collect()
        };
        let p = Presets { features: section("feature")?, presets: section("preset")? };
        if let Some(k) = t.keys().next() {
            return Err(format!("unknown section {k:?}; expected [feature.name] or [preset.name]"));
        }
        // Report mistakes in any preset right away, not when it is exported.
        for n in p.features.keys() {
            p.collect(n, &mut vec![], &mut BTreeMap::new())?;
        }
        for n in p.presets.keys() {
            p.resolve(n)?;
        }
        Ok(p)
    }

    pub fn resolve(&self, name: &str) -> Result<Resolved, String> {
        let t = self.presets.get(name).ok_or_else(|| {
            format!("no preset {name:?}; available: {}", self.presets.keys().cloned().collect::<Vec<_>>().join(", "))
        })?;
        let mut origin = BTreeMap::new();
        self.apply(t, name, &mut vec![], &mut origin)?;
        let target = match origin.remove("target") {
            Some((Value::String(s), _)) if TARGETS.iter().any(|t| t.name == s) => s,
            Some((v, _)) => return Err(format!("[preset.{name}] unknown target {v}; expected one of {}", target_names())),
            None => return Err(format!("[preset.{name}] needs a target: {}", target_names())),
        };
        let merged: Table = origin.iter().map(|(k, v)| (k.clone(), v.0.clone())).collect();
        let settings: Settings = merged.try_into().map_err(|e: toml::de::Error| format!("[preset.{name}] {}", e.to_string().trim()))?;
        if settings.opt.as_ref().is_some_and(|o| o != "speed" && o != "size") {
            return Err(format!("[preset.{name}] opt must be \"speed\" or \"size\""));
        }
        Ok(Resolved { name: name.into(), target, settings, origin })
    }

    fn collect(&self, feature: &str, stack: &mut Vec<String>, out: &mut BTreeMap<String, (Value, String)>) -> Result<(), String> {
        if stack.iter().any(|s| s == feature) {
            return Err(format!("feature presets include each other: {} -> {feature}", stack.join(" -> ")));
        }
        let t = self.features.get(feature).ok_or_else(|| {
            let by = stack.last().map_or(String::new(), |s| format!(" (used by {s:?})"));
            format!("no feature preset {feature:?}{by}")
        })?;
        stack.push(feature.into());
        self.apply(t, feature, stack, out)?;
        stack.pop();
        Ok(())
    }

    /// Included features first, then the table's own values. Lists add up; everything else overrides.
    fn apply(&self, t: &Table, name: &str, stack: &mut Vec<String>, out: &mut BTreeMap<String, (Value, String)>) -> Result<(), String> {
        if let Some(f) = t.get("features") {
            let list = f.as_array().ok_or_else(|| format!("{name:?}: features must be a list"))?;
            for f in list {
                self.collect(f.as_str().ok_or_else(|| format!("{name:?}: features must be names"))?, stack, out)?;
            }
        }
        for (k, v) in t.iter().filter(|(k, _)| *k != "features") {
            match (out.get_mut(k), v) {
                (Some((Value::Array(old), from)), Value::Array(new)) => {
                    old.extend(new.iter().filter(|v| !old.contains(v)).cloned().collect::<Vec<_>>());
                    *from = format!("{from}, {name}");
                }
                _ => drop(out.insert(k.clone(), (v.clone(), name.to_string()))),
            }
        }
        Ok(())
    }
}

fn target_names() -> String {
    TARGETS.iter().map(|t| t.name).collect::<Vec<_>>().join(", ")
}

/// Sets `key = value` in one section of a TOML file, leaving everything else (comments included) as it
/// is. The value is TOML; `None` removes the key.
pub fn set_in_section(text: &str, section: &str, key: &str, value: Option<&str>) -> String {
    let header = format!("[{section}]");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let is_header = |l: &str| l.trim_start().starts_with('[') && l.trim_end().ends_with(']') && !l.contains('=');
    let start = match lines.iter().position(|l| l.trim() == header) {
        Some(i) => i + 1,
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(header);
            lines.len()
        }
    };
    let end = lines[start..].iter().position(|l| is_header(l)).map_or(lines.len(), |n| start + n);
    let found = lines[start..end].iter().position(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() == key)).map(|n| start + n);
    if let Some(i) = found {
        // Lists may span lines.
        let mut last = i;
        let depth = |l: &str| l.matches('[').count() as i32 - l.matches(']').count() as i32;
        let mut open = depth(lines[i].split_once('=').unwrap().1);
        while open > 0 && last + 1 < end {
            last += 1;
            open += depth(&lines[last]);
        }
        lines.drain(i..=last);
    }
    if let Some(v) = value {
        let at = found.unwrap_or_else(|| (start..end).rev().find(|i| !lines[*i].trim().is_empty()).map_or(start, |i| i + 1));
        lines.insert(at, format!("{key} = {v}"));
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "[feature.a]\nmax_texture = 1\nexclude = [\"x\"]\n[feature.b]\nfeatures = [\"a\"]\nmax_texture = 2\nxr = true\n";

    #[test]
    fn features_layer_and_track_origin() {
        let p = Presets::parse(&format!("{BASE}[preset.p]\ntarget = \"linux-x64\"\nfeatures = [\"b\"]\nexclude = [\"y\"]\nxr = false\n")).unwrap();
        let r = p.resolve("p").unwrap();
        assert_eq!((r.settings.max_texture, r.settings.xr), (Some(2), Some(false)));
        assert_eq!(r.settings.exclude, ["x", "y"]);
        assert_eq!(r.origin["max_texture"].1, "b");
        assert_eq!(r.origin["xr"].1, "p");
        // Order matters: later features win.
        let r = Presets::parse(&format!("{BASE}[preset.q]\ntarget = \"linux-x64\"\nfeatures = [\"b\", \"a\"]\n")).unwrap().resolve("q").unwrap();
        assert_eq!(r.settings.max_texture, Some(1));
    }

    #[test]
    fn mistakes_have_clear_errors() {
        for (s, want) in [
            ("[feature.a]\nfeatures=[\"b\"]\n[feature.b]\nfeatures=[\"a\"]", "include each other"),
            ("[preset.p]\ntarget=\"linux-x64\"\nfeatures=[\"zz\"]", "no feature preset"),
            ("[preset.p]\ntarget=\"amiga\"", "unknown target"),
            ("[preset.p]\nxr=true", "needs a target"),
            ("[preset.p]\ntarget=\"linux-x64\"\nmax_texure=5", "max_texure"),
            ("[presets.p]", "unknown section"),
            ("[preset.p]\ntarget=\"linux-x64\"\nopt=\"fast\"", "opt must be"),
        ] {
            let e = Presets::parse(s).unwrap_err();
            assert!(e.contains(want), "{s}: {e}");
        }
    }

    #[test]
    fn editing_keeps_the_rest_of_the_file() {
        let s = "# top\n[feature.a]\nxr = true # keep\n\n[preset.p]\ntarget = \"linux-x64\"\nfeatures = [\n  \"a\",\n]\n# note\n";
        let t = set_in_section(s, "preset.p", "features", Some("[]"));
        assert_eq!(t, "# top\n[feature.a]\nxr = true # keep\n\n[preset.p]\ntarget = \"linux-x64\"\nfeatures = []\n# note\n");
        let t = set_in_section(&t, "feature.a", "max_texture", Some("5"));
        assert!(t.contains("xr = true # keep\nmax_texture = 5\n\n[preset.p]"), "{t}");
        let t = set_in_section(&t, "feature.a", "xr", None);
        let t = set_in_section(&t, "feature.new", "shadows", Some("false"));
        let p = Presets::parse(&t).unwrap();
        assert!(p.features["new"].contains_key("shadows") && !p.features["a"].contains_key("xr"));
    }

    #[test]
    fn template_is_valid() {
        let p = Presets::load(&crate::engine_root().join("templates/game")).unwrap();
        assert!(p.resolve("quest").unwrap().settings.xr == Some(true));
    }
}
