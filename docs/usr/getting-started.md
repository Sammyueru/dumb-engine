# Getting Started

Create a project, play it, and make your first change.

## What you need

- The `dumb` program. Everything the engine consists of is inside it.
- [Rust](https://rustup.rs), to build game code and to export. Use a recent version; `rustup update` gets you one.
- A C compiler, which Rust needs for linking anyway: gcc or clang on Linux, Xcode's command line tools on macOS, Visual Studio's build tools on Windows.
- A graphics card with a Vulkan, Metal or Direct3D 12 driver.
- [Swift 6](https://www.swift.org/install), only if you want to write Swift.

You can play and edit scenes and circuits without any of the compilers. They come in with code and exports.

> Note: The engine is developed and tested on Linux. The Windows, macOS and iOS parts are written but have not been tried on real machines yet, so expect to find problems there.

## Create a project

```sh
dumb new my-game
dumb my-game
```

The second command opens the editor. Add `--swift` to the first one if you want Swift code in the project as well.

You can also run `dumb` alone, which opens a launcher with your recent projects and a button for new ones. `dumb install-app` puts it in your menu of apps, with its icon; see [Command Line](command-line.md#the-launcher-and-your-apps).

The first build downloads Box2D, Box3D and some Rust crates, and compiles the engine. That happens once: all projects on your machine share the result, and later builds only compile your own code. If you are about to go offline, run `dumb setup` first.

## Play

Press the play button, or Ctrl+R (Cmd+R on a Mac). The game runs inside the editor, and you can select and change things while it does. Press the button again to stop: everything goes back to how it was before.

## Change something

Select the sphere in the scene and change its colour in the inspector on the right. Then open `code/src/lib.rs` from the list on the left, change something, and save. The editor builds the code and swaps it in, even while the game is running.

## What is in a project

| Path | Contents |
| --- | --- |
| `project.toml` | Name, version, main scene and application id |
| `export.toml` | [Export presets](exporting.md) |
| `assets/` | Scenes, circuits, models, pictures, fonts and translations |
| `code/` | Rust code, an ordinary library crate |
| `swift/` | Swift code, if there is any |
| `.dumb/` | Build files, and in `trash` the files you [deleted](editor.md#files). Safe to delete, and ignored by git |

`project.toml` is short:

```toml
name = "My Game"
version = "0.1.0"
main_scene = "scenes/main.scene"
id = "com.example.my-game"
# For players whose own language the game does not have.
language = "en"
```

Paths to assets are written without `assets/`, everywhere.

## Where to go next

[The Editor](editor.md) shows you around. If you would rather not write code, continue with [Circuits](circuits.md); otherwise with [Rust](rust.md) or [Swift](swift.md). You can mix all three in one project.
