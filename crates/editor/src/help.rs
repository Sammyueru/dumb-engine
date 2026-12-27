//! The documentation that is baked into the editor. It is an ordinary website, so the browser shows it.

use std::path::{Path, PathBuf};

/// Unpacks it, unless this version already is, and returns the first page.
pub fn unpack(data: &Path) -> Result<PathBuf, String> {
    static DOCS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/docs.zst"));
    let hash = DOCS.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3));
    let dir = data.join(format!("docs-{hash:016x}"));
    if !dir.exists() {
        let raw = zstd::bulk::decompress(DOCS, env!("DUMB_DOCS_SIZE").parse().unwrap()).map_err(|e| e.to_string())?;
        let mut b = raw.as_slice();
        let mut next = || {
            let (n, rest) = b.split_at(4);
            let (s, rest) = rest.split_at(u32::from_le_bytes(n.try_into().unwrap()) as usize);
            b = rest;
            (std::str::from_utf8(s).unwrap(), rest.is_empty())
        };
        // Under another name until it is complete.
        let tmp = data.join(format!(".tmp-docs-{}", std::process::id()));
        loop {
            let (name, _) = next();
            let (text, last) = next();
            crate::core::write_file(&tmp.join(name), text)?;
            if last {
                break;
            }
        }
        std::fs::rename(&tmp, &dir).or_else(|e| if dir.exists() { std::fs::remove_dir_all(&tmp) } else { Err(e) }).map_err(|e| format!("{}: {e}", dir.display()))?;
        // Those of older versions.
        for f in std::fs::read_dir(data).into_iter().flatten().flatten() {
            if f.path() != dir && f.file_name().to_string_lossy().starts_with("docs-") {
                let _ = std::fs::remove_dir_all(f.path());
            }
        }
    }
    Ok(dir.join("index.html"))
}

/// Shows it in the browser.
pub fn open() -> Result<PathBuf, String> {
    let page = unpack(&dumb_export::data_dir())?;
    let mut c = if cfg!(windows) {
        std::process::Command::new("explorer")
    } else {
        std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" })
    };
    let mut child = c.arg(&page).spawn().map_err(|e| format!("cannot open the browser: {e}. The documentation is at {}", page.display()))?;
    std::thread::spawn(move || child.wait());
    Ok(page)
}

#[cfg(test)]
mod tests {
    #[test]
    fn unpacks_once() {
        let t = std::env::temp_dir().join(format!("dumb-help-{}", std::process::id()));
        let page = super::unpack(&t).unwrap();
        assert!(std::fs::read_to_string(&page).unwrap().contains("Dumb Engine"));
        assert!(page.parent().unwrap().join("usr/index.html").exists());
        assert_eq!(super::unpack(&t).unwrap(), page);
        assert_eq!(std::fs::read_dir(&t).unwrap().count(), 1);
        std::fs::remove_dir_all(t).unwrap();
    }
}
