//! The licenses of everything that gets linked into a program, for exports and for the editor.

use std::{
    collections::BTreeMap,
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

/// What to pass to `cargo tree` for the list that [`notices`] reads.
pub const TREE_ARGS: &[&str] = &["tree", "--edges", "normal", "--prefix", "none", "--format", "{p}\t{l}"];

/// Licenses that crates keep elsewhere than in their main folder, of code and fonts that end up in programs.
const NESTED: &[(&str, &[&str])] = &[
    ("epaint_default_fonts", &["fonts/OFL.txt", "fonts/UFL.txt", "fonts/Hack-Regular.txt", "fonts/emoji-icon-font-mit-license.txt"]),
    ("ring", &["third_party/fiat/LICENSE", "src/polyfill/once_cell/LICENSE-MIT"]),
    ("tracing-core", &["src/spin/LICENSE"]),
    ("wayland-protocols", &["protocols/COPYING"]),
    ("wayland-protocols-plasma", &["plasma-wayland-protocols/COPYING.LIB"]),
    ("zstd-sys", &["zstd/LICENSE"]),
];

fn text(p: &Path) -> Option<String> {
    let t = String::from_utf8_lossy(&fs::read(p).ok()?).replace("\r\n", "\n");
    let t = t.trim_matches('\n').trim_end();
    (!t.is_empty()).then(|| t.into())
}

/// The license files of a crate: name in capitals, and path.
fn files(dir: &Path) -> Vec<(String, PathBuf)> {
    let all = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| (e.file_name().to_string_lossy().to_uppercase(), e.path()));
    let mut out: Vec<_> = all.filter(|(n, p)| ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"].iter().any(|s| n.starts_with(s)) && p.is_file()).collect();
    out.sort();
    out
}

/// A list of the crates in the output of `cargo tree`, then the text of each license with the names of
/// those it is for. `libs` are other libraries, and where their license is.
pub fn notices(tree: &str, libs: &[(String, PathBuf)]) -> Result<String, String> {
    let home = env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| Some(env::home_dir()?.join(".cargo")));
    let sources: Vec<PathBuf> = home.into_iter().flat_map(|h| fs::read_dir(h.join("registry/src")).into_iter().flatten().flatten()).map(|e| e.path()).collect();
    collect(tree, libs, &sources)
}

fn collect(tree: &str, libs: &[(String, PathBuf)], sources: &[PathBuf]) -> Result<String, String> {
    // Our own crates are the ones with a path.
    let mut lines: Vec<&str> = tree.lines().filter(|l| !l.contains("(/") && !l.contains(":\\") && !l.contains("(*)")).collect();
    lines.sort_unstable();
    lines.dedup();
    let mut head = String::new();
    // Many crates share the exact same text, so group by it.
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let (mut apache, mut without) = (None, vec![]);
    for l in lines {
        let (pkg, license) = l.split_once('\t').unwrap_or((l, ""));
        let mut it = pkg.split_whitespace();
        let (Some(name), Some(ver)) = (it.next(), it.next()) else { continue };
        let ver = ver.trim_start_matches('v');
        let _ = writeln!(head, "{name} {ver}: {license}");
        // The same version from two registries is the same crate.
        let dir = sources.iter().map(|s| s.join(format!("{name}-{ver}"))).find(|d| d.is_dir());
        let mut found = dir.as_deref().map(files).unwrap_or_default();
        if apache.is_none() {
            // One in which nobody filled in their name.
            apache = found.iter().filter(|(n, _)| n.contains("APACHE")).filter_map(|(_, p)| text(p)).find(|t| t.contains("[yyyy]"));
        }
        // For "MIT OR Apache-2.0" the MIT text is enough, and much shorter.
        if license.contains("MIT") && !license.contains("AND") && found.iter().any(|(n, _)| !n.contains("APACHE")) {
            found.retain(|(n, _)| !n.contains("APACHE"));
        }
        let nested = NESTED.iter().filter(|(n, _)| *n == name).flat_map(|(_, f)| *f).filter_map(|f| Some(dir.as_ref()?.join(f)));
        let own = !found.is_empty();
        for t in found.into_iter().map(|(_, p)| p).chain(nested).filter_map(|p| text(&p)) {
            texts.entry(t).or_default().push(name.into());
        }
        if !own {
            without.push((name, license));
        }
    }
    // Some come without a text. That of the Apache license is the same for everyone, unlike MIT with its names.
    for (name, license) in without {
        match &apache {
            Some(t) if license.contains("Apache-2.0") => texts.entry(t.clone()).or_default().push(name.into()),
            _ => _ = writeln!(head, "\n{name} comes without the text of its license, {license}."),
        }
    }
    for (name, file) in libs {
        texts.entry(text(file).ok_or_else(|| format!("cannot read {}", file.display()))?).or_default().push(name.clone());
    }
    for (t, mut names) in texts {
        names.dedup(); // several versions of one crate
        let _ = write!(head, "\n---- {} ----\n\n{t}\n", names.join(", "));
    }
    Ok(head)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_texts() {
        let t = env::temp_dir().join(format!("dumb-notices-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        for (f, s) in [
            ("a-1.0.0/LICENSE-MIT", "MIT text\r\n"),
            ("a-1.0.0/LICENSE-APACHE", "Apache [yyyy]"),
            ("b-1.0.0/LICENSE", "MIT text"),
            ("both-1.0.0/LICENSE-MIT", "MIT text"),
            ("both-1.0.0/LICENSE-APACHE", "Apache, both"),
            ("none-1.0.0/README.md", "hello"),
            ("zstd-sys-1.0.0/zstd/LICENSE", "zstd text"),
            ("lib", "lib text"),
        ] {
            fs::create_dir_all(t.join(f).parent().unwrap()).unwrap();
            fs::write(t.join(f), s).unwrap();
        }
        let tree = "ours v0.1.0 (/x/ours)\tCC0-1.0\nours2 v0.1.0 (C:\\x)\tCC0-1.0\na v1.0.0\tMIT OR Apache-2.0\na v1.0.0\tMIT OR Apache-2.0 (*)\nb v1.0.0 (proc-macro)\tMIT\n\
            both v1.0.0\tMIT AND Apache-2.0\nnone v1.0.0\tMIT OR Apache-2.0\nzstd-sys v1.0.0\tBSD-3-Clause\nodd v1.0.0\tISC\n";
        let n = collect(tree, &[("lib".into(), t.join("lib"))], std::slice::from_ref(&t)).unwrap();
        for s in ["a 1.0.0: MIT OR Apache-2.0\n", "---- a, b, both ----\n\nMIT text\n", "---- none ----\n\nApache [yyyy]\n", "---- both ----\n\nApache, both\n", "---- zstd-sys ----\n\nzstd text\n", "---- lib ----\n\nlib text\n", "odd comes without"] {
            assert!(n.contains(s), "{s:?} is not in {n}");
        }
        assert!(!n.contains("ours"));
        assert!(collect("", &[("gone".into(), t.join("gone"))], &[]).is_err());
        fs::remove_dir_all(t).unwrap();
    }
}
