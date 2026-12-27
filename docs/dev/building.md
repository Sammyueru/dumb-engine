# Building the Engine

Get the sources running, and learn which command does what.

You need Rust 1.95 or newer, a C compiler and git. On Linux, the libraries for windows and keyboards (`libxkbcommon`, Wayland or X11) and a Vulkan driver have to be there, as they are on most desktops.

```sh
cargo run -p dumb_editor -- examples/playground   # the editor, with an example
cargo run -p dumb_editor -- new /tmp/my-game      # any other command of the editor
cargo build --release -p dumb_editor              # the standalone editor: target/release/dumb
cargo run -p dumb_docs                            # this website, in dist/docs
```

The first build downloads Box2D, Box3D and a font into `third_party/`, which git ignores. See [Dependencies](dependencies.md).

## Debug and release differ

A debug build of the editor uses the repository it was built from: game projects depend on the crates here, and compiled code goes to `target/`. Change the engine, build the editor, and games use the new version.

A release build has the engine's sources inside and never looks at the repository. See [Exporting and the Standalone Editor](exporting.md).

To test the release build's behaviour without touching your own editor, give it other folders:

```sh
XDG_DATA_HOME=/tmp/d XDG_CACHE_HOME=/tmp/c target/release/dumb new /tmp/my-game
```

## Features of the editor

| Feature | What it adds |
| --- | --- |
| `docs` | This documentation, for the Help menu and `dumb docs`. On by default |

`cargo build -p dumb_editor --no-default-features` leaves it out.

## Looking at the interface

`dumb shot <project> out.png` draws the editor into a picture, without a window. Together with `--open`, `--select`, `--play`, `--light` and `--language` it can show most states. `DUMB_FRAMES=100 dumb edit <project>` opens a real window and quits after 100 frames.

## Disk space

`target/` grows to several gigabytes. Debug information is limited to line tables to keep it from being far more. If you synchronise the folder with other machines, exclude `target/` and `third_party/`.
