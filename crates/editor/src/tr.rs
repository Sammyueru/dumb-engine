//! The editor's own translations. They use the engine's [`Locales`], so what works here works in games.
//! The English texts are the keys: `t("Save All")`.

use dumb_engine::{Locale, Locales};
use std::{fmt::Display, sync::RwLock};

macro_rules! languages { ($($code:literal),*) => { &[$(($code, include_str!(concat!("../lang/", $code, ".lang")))),*] } }
pub const LANGUAGES: &[(&str, &str)] = languages!("en-US", "eo", "tok", "tok_Sitelen", "nl", "es", "fr", "ja");

static CURRENT: RwLock<Option<&'static Locales>> = RwLock::new(None);

fn all() -> Locales {
    let mut l = Locales::default();
    l.default = "en-US".into();
    LANGUAGES.iter().for_each(|(code, text)| l.add(Locale::parse(code, text).0));
    l
}

pub fn current() -> &'static Locales {
    let now = *CURRENT.read().unwrap();
    now.unwrap_or_else(|| {
        set("en-US");
        CURRENT.read().unwrap().unwrap()
    })
}

/// Switches the language of the editor.
pub fn set(code: &str) {
    let mut l = all();
    l.set(code);
    // Leaked, so that texts can be used like constants. This is a few kilobytes per change of language.
    *CURRENT.write().unwrap() = Some(Box::leak(Box::new(l)));
}

pub fn t(key: &'static str) -> &'static str {
    current().get(key)
}
/// Marks a text that is translated where it is shown, so that the test below finds it.
pub const fn k(key: &'static str) -> &'static str {
    key
}
/// With values: `tf("Undo {what}", &[("what", &name)])`.
pub fn tf(key: &str, args: &[(&str, &dyn Display)]) -> String {
    current().format(key, args)
}
/// With a number.
pub fn tn(key: &str, n: usize) -> String {
    current().count(key, n as i64)
}

/// The language to start with: as chosen before, or that of the system.
pub fn start() {
    set(&setting("language").unwrap_or_else(dumb_runtime::system_language));
}

// ---- settings ----------------------------------------------------------------------------------

fn file() -> std::path::PathBuf {
    dumb_export::data_dir().join("editor.settings")
}
pub fn setting(key: &str) -> Option<String> {
    let s = std::fs::read_to_string(file()).ok()?;
    s.lines().find_map(|l| l.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v.to_string()))
}
pub fn save_setting(key: &str, value: &str) {
    let old = std::fs::read_to_string(file()).unwrap_or_default();
    let mut s: String = old.lines().filter(|l| l.split_once('=').is_none_or(|(k, _)| k != key)).map(|l| format!("{l}\n")).collect();
    s += &format!("{key}={value}\n");
    let _ = crate::core::write_file(&file(), &s);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The texts in calls of the functions above, in all source files.
    fn keys() -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().flatten() {
            let s = std::fs::read_to_string(f.path()).unwrap();
            let s = s.split("#[cfg(test)]").next().unwrap();
            for call in ["t(\"", "tf(\"", "tn(\"", "k(\""] {
                for (at, _) in s.match_indices(call) {
                    let line = &s[s[..at].rfind('\n').map_or(0, |i| i + 1)..at];
                    if !line.ends_with(|c: char| c.is_alphanumeric() || c == '_') && !line.contains("//") {
                        all.insert(s[at + call.len()..].split('"').next().unwrap().to_string());
                    }
                }
            }
        }
        all
    }

    #[test]
    fn every_language_has_every_text() {
        let keys = keys();
        assert!(keys.len() > 150, "{}", keys.len());
        let holes = |s: &str| -> BTreeSet<String> { s.split('{').skip(1).map(|p| p.split('}').next().unwrap().to_string()).collect() };
        for (code, text) in LANGUAGES {
            let (l, bad) = Locale::parse(code, text);
            assert!(bad.is_empty(), "{code}: lines {bad:?}");
            for key in l.keys() {
                assert!(keys.contains(key.split_once("[one]").map_or(key, |k| k.0)), "{code}: nothing uses {key:?}");
                assert_eq!(holes(key), holes(l.get(key).unwrap()), "{code}: {key:?}");
            }
            if !["en-US", "tok_Sitelen"].contains(code) {
                let missing: Vec<_> = keys.iter().filter(|k| l.get(k).is_none()).collect();
                assert!(missing.is_empty(), "{code} lacks {missing:?}");
            }
        }
    }

    #[test]
    fn sitelen_pona_overrides_toki_pona() {
        let mut l = all();
        l.set("tok");
        assert_eq!(l.get("Scene"), "ma");
        l.set("tok_Sitelen");
        assert_eq!(l.get("Scene"), "\u{F1930}");
        assert_eq!(l.get("Edit export.toml"), "\u{F1944}\u{F1906}\u{F1909} export.toml");
        l.set("en");
        assert_eq!((l.current(), l.count("Build failed - {n} errors", 1)), ("en-US", "Build failed - 1 error".into()));
        l.set("de_AT.UTF-8");
        assert_eq!(l.get("Scene"), "Scene", "unknown languages become English");
    }
}
