# Exporting and the Standalone Editor

How games are put together, and how one file can contain everything needed to do so.

## Building a game

[build.rs](../../crates/export/src/build.rs) does this for a preset:

1. Work out the settings from the preset and its features ([presets.rs](../../crates/export/src/presets.rs)).
2. Look through scenes, circuits and code for words that show which parts of the engine are used.
3. Pack the assets into a `.dpak`. Models and vector images are converted, pictures scaled, everything compressed, and identical files stored once. The game's code is loaded, Rust and Swift, and its circuits are run, to make the meshes of [models](rendering.md#models-in-code).
4. Write a tiny crate that depends on the game's code and on `dumb_runtime` with just those features, and build it with link time optimisation.
5. Put it all together for the platform ([package.rs](../../crates/export/src/package.rs)), with the licenses of all crates that were linked.

On desktops the pack is appended to the program. On Android it is stored in the APK without compression, so that it can be mapped into memory. APKs are made with the tools of the SDK directly; there is no Gradle and no Java. `openxr_loader` downloads Khronos' OpenXR loader for headsets when it is first needed, from Maven Central. It is trusted as far as HTTPS goes. To update it, change the version there.

## The web

[web.rs](../../crates/export/src/web.rs) makes a folder with a page. The launcher is a `cdylib` for `wasm32-unknown-unknown`, and `main!` gives it a function `play`, which the page calls with the contents of `data.dpak`. Fetching the pak while the code compiles is faster than putting it into the code, and keeps the WebAssembly small, which browsers compile before anything runs.

There are two builds. `game` is for WebGPU, with SIMD, which every browser with WebGPU has. `game-gl` has the feature `gles`, which on the web means WebGL 2 and nothing else, and no SIMD. The page asks for a WebGPU adapter and loads the one that fits, so only old browsers pay for the larger one. The second build has its own target folder (`export-webgl`), since other flags would otherwise rebuild everything each time.

`wasm-bindgen` makes the JavaScript that connects the two. It must have the version of the crate in `Cargo.lock`, so it is installed with `cargo install` into the cache once, unless the one on the PATH fits. `wasm-opt` runs if it is there, with the WebAssembly features that Rust's target uses, so that it adds none.

The C parts need a clang that can make WebAssembly. There is no C library on this target: zstd brings its own headers, and Box3D and Box2D use the ones in [crates/physics/wasm](../../crates/physics/wasm), with memory from Rust ([wasm.rs](../../crates/physics/src/wasm.rs)). Files and printing do nothing there. Pointers have 32 bits, so a body's userData only holds the entity's index, and the generation is looked up in the world.

On the web the player lives in a shared cell: winit's events and the headset's frames, which the page calls, both reach it, one after the other. The graphics card is asked for asynchronously, and the window gets its renderer when it is there. std has no clock there, so the player uses `web-time`, and `Schedule` does not time systems.

## One program

[build.rs](../../crates/export/build.rs) of `dumb_export` puts the engine's sources, the SDK and the project templates into the editor, compressed. The first time they are needed they are unpacked to `engine-<hash>` in the user's data folder. All projects use that copy, and share compiled code in the cache folder.

A game's `Cargo.toml` says `dumb_engine = "0.1"`. When the editor builds it, a patch points that to the right place. The project itself therefore has no paths of any particular machine, and stays a few kilobytes.

If you add a crate that games need, add it to `PARTS`. Tests, examples and documentation are left out of that part. The documentation is packed separately, by the editor's own build script, as finished HTML.

[home.rs](../../crates/export/src/home.rs) knows where everything is.

## The editor for Android

[editor_apk.rs](../../crates/export/src/editor_apk.rs) makes an APK with the editor and some projects (`dumb android`). It needs the repository, since the editor's own sources are not in `PARTS`.

Android does not let apps run programs that they have written or downloaded, so there is no compiler, and `CAN_BUILD` is false. Projects come with their code as `.dumb/android/game-<hash>.so`, where the hash is that of the sources. `prebuilt` finds that library, and whether it still fits the sources. The one of the template is there too, for new projects.

`projects.dpak` has the files one after another, each compressed on its own. `unpack_projects` reads it when the app starts for the first time or was updated. It never overwrites files of a project, apart from the compiled code.

`APP_DIR` in `dumb_runtime` is the app's folder, from which `home.rs` and `temp_dir` make all other paths. The program is the library `dumb_editor` with `android_main` in [android.rs](../../crates/editor/src/android.rs); on computers, `main.rs` calls the same library.

One APK is for headsets and phones: `headset_only` is false, and the editor opens a window if no OpenXR session starts.

## Adding a setting

1. Add a field to `Settings`, and use it.
2. If it belongs in the game itself, add it to `GameConfig` in `dumb_runtime`.
3. Describe it in `docs/usr/exporting.md`.

The export page shows it without further work.
