//! `.dpak`: one file holding all of a game's assets.
//!
//! ```text
//! magic | blobs... | zstd(index) | index offset u64 | index size u32 | index raw size u32 | magic
//! ```
//! Identical files share one blob, and each blob is zstd-compressed unless that would not help. The
//! trailer is at the end so a pak can be appended to an executable.

use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    sync::Mutex,
};

const MAGIC: &[u8; 8] = b"DUMBPAK1";
const TRAILER: u64 = 24;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry {
    offset: u64,
    /// Stored size; equal to `raw` when not compressed.
    stored: u32,
    raw: u32,
}

/// Builds a pak in memory.
#[derive(Default)]
pub struct PakWriter {
    data: Vec<u8>,
    entries: Vec<(String, Entry)>,
    seen: HashMap<Vec<u8>, Entry>,
}

impl PakWriter {
    pub fn new() -> Self {
        PakWriter { data: MAGIC.to_vec(), ..Default::default() }
    }

    /// `level` is a zstd level; 19 is a good choice for releases.
    pub fn add(&mut self, path: &str, bytes: &[u8], level: i32) -> io::Result<()> {
        let entry = match self.seen.get(bytes) {
            Some(e) => *e,
            None => {
                let packed = zstd::bulk::compress(bytes, level)?;
                // Already compressed formats gain nothing and would only cost CPU.
                let small = packed.len() + packed.len() / 32 < bytes.len();
                let body = if small { &packed[..] } else { bytes };
                let raw = u32::try_from(bytes.len()).map_err(|_| io::Error::other(format!("{path} is over 4 GiB")))?;
                let e = Entry { offset: self.data.len() as u64, stored: body.len() as u32, raw };
                self.data.extend_from_slice(body);
                self.seen.insert(bytes.to_vec(), e);
                e
            }
        };
        self.entries.push((path.into(), entry));
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<Vec<u8>> {
        self.entries.sort_by(|a, b| a.0.cmp(&b.0));
        let mut idx = vec![];
        for (p, e) in &self.entries {
            idx.extend((p.len() as u16).to_le_bytes());
            idx.extend(p.as_bytes());
            idx.extend(e.offset.to_le_bytes());
            idx.extend(e.stored.to_le_bytes());
            idx.extend(e.raw.to_le_bytes());
        }
        let packed = zstd::bulk::compress(&idx, 19)?;
        let at = self.data.len() as u64;
        self.data.extend(&packed);
        self.data.extend(at.to_le_bytes());
        self.data.extend((packed.len() as u32).to_le_bytes());
        self.data.extend((idx.len() as u32).to_le_bytes());
        self.data.extend(MAGIC);
        Ok(self.data)
    }
}

enum Store {
    /// Read on demand: nothing but the index stays in memory.
    File(Mutex<File>),
    Bytes(&'static [u8]),
}

pub struct Pak {
    store: Store,
    /// Where the pak starts, when appended to something.
    base: u64,
    index: HashMap<String, Entry>,
}

impl Pak {
    pub fn open(path: &Path) -> io::Result<Pak> {
        let f = File::open(path)?;
        let len = f.metadata()?.len();
        Self::load(Store::File(Mutex::new(f)), len)
    }
    pub fn from_static(b: &'static [u8]) -> io::Result<Pak> {
        Self::load(Store::Bytes(b), b.len() as u64)
    }

    fn load(store: Store, len: u64) -> io::Result<Pak> {
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "not a dumb engine pak");
        let mut pak = Pak { store, base: 0, index: HashMap::new() };
        let t = pak.read_at(len.checked_sub(TRAILER).ok_or_else(bad)?, TRAILER as usize)?;
        if &t[16..] != MAGIC {
            return Err(bad());
        }
        let at = u64::from_le_bytes(t[..8].try_into().unwrap());
        let size = u32::from_le_bytes(t[8..12].try_into().unwrap());
        let raw = u32::from_le_bytes(t[12..16].try_into().unwrap());
        pak.base = len.checked_sub(TRAILER + size as u64 + at).ok_or_else(bad)?;
        let idx = zstd::bulk::decompress(&pak.read_at(at, size as usize)?, raw as usize)?;
        let mut b = &idx[..];
        while !b.is_empty() {
            let mut take = |n: usize| b.split_off(..n).ok_or_else(bad);
            let n = u16::from_le_bytes(take(2)?.try_into().unwrap()) as usize;
            let path = String::from_utf8(take(n)?.to_vec()).map_err(|_| bad())?;
            let offset = u64::from_le_bytes(take(8)?.try_into().unwrap());
            let stored = u32::from_le_bytes(take(4)?.try_into().unwrap());
            let raw = u32::from_le_bytes(take(4)?.try_into().unwrap());
            pak.index.insert(path, Entry { offset, stored, raw });
        }
        Ok(pak)
    }

    fn read_at(&self, at: u64, n: usize) -> io::Result<Vec<u8>> {
        match &self.store {
            Store::File(f) => {
                let mut f = f.lock().unwrap();
                f.seek(SeekFrom::Start(self.base + at))?;
                let mut v = vec![0; n];
                f.read_exact(&mut v)?;
                Ok(v)
            }
            Store::Bytes(b) => {
                let at = (self.base + at) as usize;
                Ok(b.get(at..at + n).ok_or(io::ErrorKind::UnexpectedEof)?.to_vec())
            }
        }
    }

    /// The bytes of a file, or the names of all files below a path that ends with `/`.
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        if path.is_empty() || path.ends_with('/') {
            let mut all: Vec<&str> = self.paths().filter_map(|p| p.strip_prefix(path)).collect();
            all.sort_unstable();
            return Some((all.join("\n") + "\n").into_bytes());
        }
        let e = self.index.get(path)?;
        let b = self.read_at(e.offset, e.stored as usize).ok()?;
        if e.stored == e.raw { Some(b) } else { zstd::bulk::decompress(&b, e.raw as usize).ok() }
    }
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.index.keys().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_dedup_and_appending() {
        let noise: Vec<u8> = (0..5000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
        let text = "hello world ".repeat(1000).into_bytes();
        let build = |twice: bool| {
            let mut w = PakWriter::new();
            w.add("a/noise.bin", &noise, 3).unwrap();
            w.add("b.txt", &text, 3).unwrap();
            w.add("empty", b"", 3).unwrap();
            if twice {
                w.add("copy.txt", &text, 3).unwrap();
            }
            w.finish().unwrap()
        };
        let b = build(true);
        assert!(b.len() < 6000 && b.len() < build(false).len() + 40, "deduplicated");
        let mut exe = vec![7u8; 1234];
        exe.extend(&b);
        let p = Pak::from_static(exe.leak()).unwrap();
        assert_eq!(p.read("a/noise.bin").unwrap(), noise);
        assert_eq!(p.read("copy.txt").unwrap(), text);
        assert_eq!(p.read("empty").unwrap(), b"");
        assert!(p.read("nope").is_none());
        assert_eq!((p.read("a/").unwrap(), p.read("").unwrap()), (b"noise.bin\n".to_vec(), b"a/noise.bin\nb.txt\ncopy.txt\nempty\n".to_vec()));
        assert_eq!(p.paths().count(), 4);
    }

    #[test]
    fn garbage_is_rejected() {
        assert!(Pak::from_static(b"").is_err());
        assert!(Pak::from_static(&[0; 100]).is_err());
        let mut b = PakWriter::new().finish().unwrap();
        let n = b.len();
        b[n - 20] = 255;
        assert!(Pak::from_static(b.leak()).is_err());
    }
}
