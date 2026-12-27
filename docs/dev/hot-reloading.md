# Hot Reloading

What happens between saving a file and seeing the change.

## Code

1. The file watcher reports a change in `code/` or `swift/`.
2. A thread builds a dynamic library, with cargo or swiftc. If more changes come in the meantime, it builds once more after that.
3. `load_module` copies the library, because the compiler has to be able to overwrite the original, and loads it.
4. Systems of the old version are removed, and `setup` of the new one runs.
5. Components whose fields changed are converted.

Old libraries stay loaded. Tables of fields and functions in them may still be in use, and a few hundred kilobytes per reload do not matter while developing. Exported games are linked in one piece, and have none of this.

## Same compiler, same sources

Rust has no stable binary interface. The library and the editor both contain a fingerprint of the compiler and the engine's sources, made by [build.rs](../../crates/engine/build.rs). If they differ, the library is refused instead of crashing later.

## Panics

Systems added with `App::add_system` are caught when they panic, and stay off until the next reload. In exported games a panic ends the program, which makes them smaller.

## Other files

| Changed | Then |
| --- | --- |
| Texture, model, font | The renderer drops it and loads it again |
| Circuit | It is compiled again; variables keep their values |
| Translations | All are read again |
| Scene that is placed somewhere | Its instances are [refreshed](scenes.md) |
| The open scene | It is loaded again, unless you have unsaved changes |
| `export.toml` | Presets are read again |
