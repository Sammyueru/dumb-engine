<p align="center">
  <img src="assets/logo.svg" alt="Dumb Engine: a brain with a slash through it" width="160">
</p>

<h1 align="center">Dumb Engine</h1>

A small, fast game engine and editor for 3D, 2D and XR games. You make games from entities and components, in **Rust**, in **Swift**, or by wiring chips together in **circuits**, and you can mix all three in one project. The editor works on your desktop and inside your headset, and there is an app of it for Android. The whole thing is a single program, and it is in the public domain.

> [!WARNING]
> Dumb Engine is young. Linux is where it is developed and tested; see [Platforms](#platforms) for what has been tried and what has not.

## Screenshots

![The editor with a 3D scene: a tower, crates with physics, a flag drawn from vector curves and a box with a shader made of chips, with the selected box's components in the inspector](assets/screenshots/scene.jpg)

<table>
<tr>
<td width="50%"><img src="assets/screenshots/play.jpg" alt="The same scene while the game runs inside the editor, with its user interface on top"><br>The game runs inside the editor. Stopping puts everything back</td>
<td width="50%"><img src="assets/screenshots/circuit.jpg" alt="A circuit that makes a sphere bob up and down, with chips for time, sine, maths and the transform"><br>Circuits: game code from chips and wires, no compiler needed</td>
</tr>
<tr>
<td><img src="assets/screenshots/shader.jpg" alt="A shader circuit that mixes moving clouds with a glowing rim"><br>Shaders from chips too, reloaded as you change them</td>
<td><img src="assets/screenshots/code.jpg" alt="Rust game code in the editor, a behavior that rolls the player's ball with forces and a raycast"><br>Or Rust and Swift, rebuilt and swapped in while the game runs</td>
</tr>
<tr>
<td><img src="assets/screenshots/headset.jpg" alt="The editor in a headset: panels float in the scene next to a circuit that can be grabbed and moved"><br>The whole editor works in XR</td>
<td><img src="assets/screenshots/launcher.jpg" alt="The project launcher with recent projects and buttons for new ones"><br>A launcher for your projects</td>
</tr>
</table>

The editor pictures show [examples/playground](examples/playground). All were made with `dumb shot`.

## Features

- **Entity component system** with compact storage, made to use little memory
- **3D and 2D graphics** on Vulkan, Metal and Direct3D 12 through wgpu
- **Vector images, animations and text drawn from their curves**, sharp at every size
- **Models made in code**, described with parts and modifiers as in SwiftUI, with textures and bones, that change while the game runs
- **Physics** with [Box3D](https://github.com/erincatto/box3d) and [Box2D](https://github.com/erincatto/box2d)
- **User interfaces** for the screen and as panels in the world, usable with mouse, touch, controllers and bare hands
- **XR** through OpenXR on Linux and the Steam Frame in games and in the editor
- **Scenes inside scenes**, where every copy can have its own changes
- **Multiplayer** over encrypted QUIC connections
- **Hot reloading** of code, circuits and assets, even while the game runs
- **Version control** with git in the editor: commits, branches, history and conflicts
- **Export presets** that share settings through reusable feature presets, and leave out what a game does not use

And some small things that make the day nicer:

- Stopping the game puts everything back as it was, and undo covers every change to a scene.
- Copied entities are plain text, so you can paste them into another project or a chat.
- Scenes, circuits and settings are readable text files that merge well.
- One translation system for your games and the editor, which speaks English, Esperanto, Toki Pona (Latin letters and Sitelen Pona), Dutch, Spanish, French and Japanese.
- The documentation is built in: press F1.

## Install

There are no ready-made downloads yet, so build it from source. You need:

- [Rust](https://rustup.rs) 1.95 or newer
- git and a C compiler: gcc or clang on Linux, Xcode's command line tools on macOS, Visual Studio's build tools on Windows
- A graphics driver with Vulkan, Metal or Direct3D 12
- Optional: [Swift 6](https://www.swift.org/install) to write games in Swift, and the Android SDK and NDK to export for Android

In a copy of this repository, run:

```sh
cargo install --locked --path crates/editor
```

This gives you the command `dumb`, with everything it needs inside; you can delete the repository afterwards. The build downloads Box2D, Box3D and a font once.

To start it from your menu of apps or the dock, with its icon, run this once (Linux and macOS):

```sh
dumb install-app
```

Started like that, or as plain `dumb`, it opens a launcher with your recent projects.

## Make a game

```sh
dumb new my-game     # add --swift for Swift code
dumb my-game         # opens the editor
```

Press Ctrl+R to play. [Getting Started](docs/usr/getting-started.md) goes on from there. To export:

```sh
dumb export my-game linux
```

[examples/playground](examples/playground) shows Rust, Swift, circuits, placed scenes, vector animation, translations and multiplayer together.

## Platforms

| Platform | Editor | Games | XR | State |
| --- | --- | --- | --- | --- |
| Linux | yes | yes | yes | Tested. XR runs on the Steam Frame |
| Windows | yes | yes | yes | Not tested yet |
| macOS | yes | yes | no | Not tested yet |
| Android | [yes](docs/usr/android.md) | yes | yes, such as Quest | The editor was tried in an Android container on Linux, but not on a phone or a Quest yet. Games are built and checked, but not run |
| iOS | - | yes | no | Not tested yet. Needs a Mac |
| [Web](docs/usr/web.md) | - | yes | yes, with WebXR | Built on a Mac, but not played in a browser yet. WebGPU, and WebGL 2 for older browsers |

Swift code can only be exported for the kind of computer you are on.

If you try one of the untested ones, please say how it went.

## Documentation

- [Making games](docs/usr/index.md)
- [Working on the engine](docs/dev/index.md)

`dumb docs` opens both as a website, and `cargo run -p dumb_docs` builds that website into `dist/docs`.

## Contributing

Help is welcome, and not only with code: trying the engine on other machines, correcting translations and reporting what confused you all count.

1. Read [Building the Engine](docs/dev/building.md) and [Architecture](docs/dev/architecture.md).
2. For anything large, open an issue first, so that nobody does work twice.
3. Keep changes small and focused, and add a test if something was broken.
4. Run `cargo test` before you send them.

By contributing you agree to put your work in the public domain under CC0, and to offer it under the MIT license too, like the rest. Please only send what you may give away in this way.

## Use of AI

Much of Dumb Engine, both code and documentation, was written with the help of AI.

## Support the maintainers

Dumb Engine is free. If it is useful to you, you can support the people who make it:

- Sofia: <https://sammtech.net/donate.html>

## License

Dumb Engine, its editor, the documentation and the logo are dedicated to the public domain under [CC0 1.0](LICENSE). You can use, change and sell them without asking or giving credit, and your games belong to you.

If you or your company would rather have a conventional license, you can use all of it under the [MIT license](LICENSE-MIT) instead. The choice is yours (`CC0-1.0 OR MIT`).

The libraries it builds on have their own permissive licenses, such as MIT, Apache 2.0 and zlib, and most ask you to include their text. Exports do this for you, in a file named `THIRD_PARTY.txt`. `dumb licenses`, or Help > Licenses in the editor, shows those of everything in the editor itself. This is a summary, not legal advice.
