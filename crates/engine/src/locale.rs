//! Translations, for games and for the editor itself: both keep one `.lang` file per language.
//!
//! ```text
//! @name Français
//! @fallback en-US
//! # Comments start with a hash.
//! menu.play = Jouer
//! greeting = Bonjour {name} !
//! coins = {n} pièces
//! coins[one] = {n} pièce
//! ```
//!
//! A game's files are found in `assets/lang/`, named after the language (`fr.lang`). What a language does
//! not translate is looked up in its `@fallback`, then in what remains of its code without the last part
//! (`tok` for `tok_Sitelen`), then in the default language. A key without any translation shows as it is, so plain
//! English sentences work as keys too.

use crate::*;
use std::{collections::HashMap, fmt::Display};

/// One language.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Locale {
    /// Such as `fr` or `en-US`.
    pub code: String,
    /// What the language calls itself.
    pub name: String,
    pub aliases: Vec<String>,
    pub fallback: Option<String>,
    texts: HashMap<String, String>,
}

impl Locale {
    /// Also returns the numbers of lines that make no sense.
    pub fn parse(code: &str, text: &str) -> (Locale, Vec<usize>) {
        let mut l = Locale { code: code.into(), name: code.into(), ..Default::default() };
        let mut bad = vec![];
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.strip_prefix('@').and_then(|l| l.split_once(' ')) {
                match k {
                    "name" => l.name = v.trim().into(),
                    "fallback" => l.fallback = Some(v.trim().into()),
                    "alias" => l.aliases.push(v.trim().into()),
                    _ => bad.push(n + 1),
                }
            } else if let Some((k, v)) = line.split_once(" =") {
                l.texts.insert(k.trim().into(), v.trim().replace("\\n", "\n"));
            } else {
                bad.push(n + 1);
            }
        }
        (l, bad)
    }
    pub fn get(&self, key: &str) -> Option<&str> {
        self.texts.get(key).map(String::as_str)
    }
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.texts.keys().map(String::as_str)
    }
}

/// The form of a word that goes with a number: `one` or nothing special.
fn plural_form(code: &str, n: i64) -> Option<&'static str> {
    let one = match code.split(['-', '_']).next().unwrap_or("") {
        "ja" | "zh" | "ko" | "tok" | "vi" | "th" | "id" => false,
        "fr" | "pt" => n.abs() < 2,
        _ => n.abs() == 1,
    };
    one.then_some("one")
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).all(|(a, b)| a.eq_ignore_ascii_case(&b) || matches!((a, b), (b'-' | b'_', b'-' | b'_')))
}

/// All languages, and the one in use.
#[derive(Clone, Debug, Default)]
pub struct Locales {
    list: Vec<Locale>,
    /// Languages to look in, best first.
    chain: Vec<usize>,
    /// Used when nothing else fits. Empty means the first language.
    pub default: String,
    /// Changes when texts may have.
    pub version: u32,
}

impl Locales {
    pub fn add(&mut self, l: Locale) {
        let now = self.current().to_string();
        match self.list.iter_mut().find(|o| same(&o.code, &l.code)) {
            Some(o) => *o = l,
            None => self.list.push(l),
        }
        self.set(&now);
    }
    pub fn list(&self) -> &[Locale] {
        &self.list
    }
    /// The code of the language in use, or nothing without languages.
    pub fn current(&self) -> &str {
        self.chain.first().map_or("", |i| &self.list[*i].code)
    }
    /// Finds a language by code or alias, or a relative: `fr` for `fr-CA`, `en-US` for `en-GB`.
    pub fn find(&self, code: &str) -> Option<usize> {
        // Systems say things like `fr_CA.UTF-8`.
        let code = code.split(['.', '@']).next().unwrap_or("");
        let exact = |c: &str| self.list.iter().position(|l| same(&l.code, c) || l.aliases.iter().any(|a| same(a, c)));
        let mut c = code;
        loop {
            if let Some(i) = exact(c) {
                return Some(i);
            }
            c = &c[..c.rfind(['-', '_'])?.min(c.len())];
            if !c.contains(['-', '_']) {
                break;
            }
        }
        exact(c).or_else(|| self.list.iter().position(|l| !c.is_empty() && same(l.code.split(['-', '_']).next().unwrap(), c)))
    }
    /// Switches to a language, or the closest one there is.
    pub fn set(&mut self, code: &str) {
        self.version += 1;
        self.chain.clear();
        let default = self.find(&self.default).unwrap_or(0);
        let mut next = self.find(code);
        while let Some(i) = next.filter(|i| !self.chain.contains(i)) {
            self.chain.push(i);
            let l = &self.list[i];
            let parent = l.code.rfind(['-', '_']).map(|n| &l.code[..n]);
            next = l.fallback.as_deref().or(parent).and_then(|c| self.find(c));
        }
        if default < self.list.len() && !self.chain.contains(&default) {
            self.chain.push(default);
        }
    }
    /// The translation of a key, or the key.
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.chain.iter().find_map(|i| self.list[*i].get(key)).unwrap_or(key)
    }
    /// With `{name}` replaced by values.
    pub fn format(&self, key: &str, args: &[(&str, &dyn Display)]) -> String {
        fill(self.get(key), args)
    }
    /// For texts with a number, which replaces `{n}`. Looks for `key[one]` where the language has a
    /// form for a single thing.
    pub fn count(&self, key: &str, n: i64) -> String {
        let text = self.chain.iter().find_map(|i| {
            let l = &self.list[*i];
            let special = plural_form(&l.code, n).and_then(|f| l.get(&format!("{key}[{f}]")));
            special.or_else(|| l.get(key))
        });
        fill(text.unwrap_or(key), &[("n", &n)])
    }
}

fn fill(text: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let arg = rest.find('}').and_then(|e| args.iter().find(|a| a.0 == &rest[1..e]).map(|a| (a, e)));
        match arg {
            Some((a, e)) => {
                out += &a.1.to_string();
                rest = &rest[e + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// Texts in the player's language.
pub trait LocaleExt {
    fn tr<'a>(&'a self, key: &'a str) -> &'a str;
    /// `w.tr_with("greeting", &[("name", &player)])`
    fn tr_with(&self, key: &str, args: &[(&str, &dyn Display)]) -> String;
    fn tr_count(&self, key: &str, n: i64) -> String;
    /// The code of the language in use.
    fn language(&self) -> &str;
    fn set_language(&mut self, code: &str);
}
impl LocaleExt for World {
    fn tr<'a>(&'a self, key: &'a str) -> &'a str {
        self.resource::<Locales>().map_or(key, |l| l.get(key))
    }
    fn tr_with(&self, key: &str, args: &[(&str, &dyn Display)]) -> String {
        self.resource::<Locales>().map_or_else(|| fill(key, args), |l| l.format(key, args))
    }
    fn tr_count(&self, key: &str, n: i64) -> String {
        self.resource::<Locales>().map_or_else(|| fill(key, &[("n", &n)]), |l| l.count(key, n))
    }
    fn language(&self) -> &str {
        self.resource::<Locales>().map_or("", |l| l.current())
    }
    fn set_language(&mut self, code: &str) {
        self.resource_or_default::<Locales>().set(code)
    }
}

/// Reads the game's languages from `lang/` and chooses the one closest to `code`.
pub fn load_locales(w: &mut World, code: &str, default: &str) {
    let version = w.resource::<Locales>().map_or(0, |l| l.version);
    let mut all = Locales { default: default.into(), version, ..Default::default() };
    for f in w.list_assets("lang/") {
        let Some(code) = f.strip_prefix("lang/").and_then(|f| f.strip_suffix(".lang")) else { continue };
        let Some(text) = w.read_asset(&f).and_then(|b| String::from_utf8(b).ok()) else {
            w.log(Level::Error, format!("{f}: cannot read file"));
            continue;
        };
        let (l, bad) = Locale::parse(code, &text);
        for n in bad {
            w.log(Level::Warn, format!("{f}: line {n}: expected key = text"));
        }
        all.add(l);
    }
    all.set(code);
    w.insert_resource(all);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Locales {
        let mut l = Locales { default: "en-US".into(), ..Default::default() };
        for (c, t) in [
            ("en-US", "@alias en\nhi = Hello {name}\ncoins = {n} coins\ncoins[one] = {n} coin\nonly = English"),
            ("fr", "@name Français\nhi = Bonjour {name}\ncoins = {n} pièces\ncoins[one] = {n} pièce"),
            ("tok", "hi = toki {name} a\ncoins = mani {n}"),
            ("tok_Sitelen", "hi = 󱥬 {name}"),
        ] {
            l.add(Locale::parse(c, t).0);
        }
        l
    }

    #[test]
    fn finds_languages() {
        let mut l = all();
        for (ask, get) in [("fr_CA.UTF-8", "fr"), ("en", "en-US"), ("en-GB", "en-US"), ("TOK-sitelen", "tok_Sitelen"), ("tok", "tok"), ("de", "en-US"), ("", "en-US"), ("C.UTF-8", "en-US")] {
            l.set(ask);
            assert_eq!(l.current(), get, "{ask}");
        }
    }

    #[test]
    fn falls_back_and_fills_in() {
        let mut l = all();
        l.set("tok_Sitelen");
        assert_eq!(l.format("hi", &[("name", &"jan Sonja")]), "󱥬 jan Sonja");
        assert_eq!(l.count("coins", 1), "mani 1");
        assert_eq!(l.get("only"), "English");
        assert_eq!(l.get("No such key"), "No such key");
        l.set("fr");
        assert_eq!([0, 1, 2].map(|n| l.count("coins", n)), ["0 pièce", "1 pièce", "2 pièces"]);
        l.set("en");
        assert_eq!([0, 1].map(|n| l.count("coins", n)), ["0 coins", "1 coin"]);
        assert_eq!(fill("{a} {b} {", &[("a", &1)]), "1 {b} {");
    }

    #[test]
    fn reports_bad_lines() {
        let (l, bad) = Locale::parse("x", "a = b\nnonsense\n@what ever\n# fine\nempty =\nmulti = a\\nb");
        assert_eq!(bad, [2, 3]);
        assert_eq!((l.get("empty"), l.get("multi")), (Some(""), Some("a\nb")));
    }
}
