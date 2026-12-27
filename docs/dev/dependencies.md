# Dependencies

What the engine uses that is not ours, and how it gets here.

## C libraries and the font

[deps.lock](../../crates/deps/deps.lock) lists what is not a Rust crate:

```toml
[box3d]
commit = "804557eb957ae77454c33f09b34a23bd4ffb0708"
url = "https://github.com/erincatto/box3d"
fallback = "https://cdn.jsdelivr.net/gh/erincatto/box3d"
fallback = "https://archive.softwareheritage.org"
```

Build scripts call `dumb_deps::ensure`. If `third_party/<name>-<commit>` does not exist, the addresses are tried in order, until one works. An address can be a git repository, jsDelivr, Software Heritage, or a `.tar.gz`.

What comes from git or Software Heritage is checked against the commit, which is a hash of the content. jsDelivr and plain archives are trusted as far as HTTPS goes, and used only when the first way fails. Only the folders listed in [lib.rs](../../crates/deps/src/lib.rs) are kept.

To update a library, change its commit, build, and run the tests.

| Variable | What it does |
| --- | --- |
| `DUMB_THIRD_PARTY` | Another folder for the libraries |
| `DUMB_DEPS_MIRROR` | An address to try before all others, with `{name}` and `{commit}` |

## Rust crates

`Cargo.lock` pins them, and exported games use the same versions. Default features are off in `Cargo.toml` of the workspace, and only what is needed is on.

wgpu, egui and winit have to be updated together, since egui is built for certain versions of the other two.

Before adding a crate, look at how many others it brings (`cargo tree -p name`), and whether it has to be in games or just in the editor.

## Licenses

The engine is CC0, and what it links must be permissive: MIT, Apache 2.0, BSD, zlib, ISC and similar. Exports contain the license texts of what is in them. `dumb licenses` prints those of the engine, the C libraries and the font.
