# Games on the Web

Export your game as a page that plays in a browser, on computers, phones and headsets.

> Note: This is new. Web exports are built and checked on a Mac, but have not been played in a browser yet, and WebXR has not been tried in a headset.

## Exporting

New projects have two presets for the web:

```sh
dumb export my-game web     # in the browser's window
dumb export my-game webxr   # the same, with a button to play in a headset
```

Exporting needs the Rust target and a clang that can make WebAssembly, for the parts of the engine written in C:

```sh
rustup target add wasm32-unknown-unknown
brew install llvm            # on a Mac; Apple's clang cannot do it
sudo apt install clang lld   # on Debian and Ubuntu
```

The first web export also installs `wasm-bindgen`, which takes a minute or two. If [Binaryen](https://github.com/WebAssembly/binaryen)'s `wasm-opt` is installed, the code gets smaller and a bit faster.

## Putting it online

The folder in `dist/` is the whole game. Put it on any web server that serves files:

| File | What it is |
| --- | --- |
| `index.html` | The page. It starts the game |
| `game.js`, `game_bg.wasm` | The game, for browsers with WebGPU |
| `game-gl.js`, `game-gl_bg.wasm` | The game, for browsers without it. Only those download it |
| `data.dpak` | The assets |

Browsers do not start games from files on your disk. To try it at home, run a small server in the folder, for example `python3 -m http.server`, and open `http://localhost:8000`.

Serve `.wasm` as `application/wasm`, and let the server compress it with Brotli or gzip, which most do on their own. The code then shrinks to less than half.

## What it looks like

The game fills the page. Put the folder into a frame of another page to give it a size:

```text
<iframe src="my-game/index.html" width="1280" height="720" allow="fullscreen; xr-spatial-tracking"></iframe>
```

`width`, `height` and `fullscreen` of the preset do not apply to the web.

## Fast and compatible

Browsers with WebGPU, which are most of them, get the smaller and faster build, with SIMD. Older ones get a build with WebGL 2, which is about twice as large. The page chooses. Set `gles = false` to make only the one for WebGPU; browsers without WebGPU then show a message.

What makes web games smaller is the same as anywhere: the `small` feature of new projects sets `opt = "size"` and `max_texture = 1024`, and parts of the engine that the game does not use are left out.

## XR

With `xr = true`, the page shows a button in headsets with WebXR, such as the Quest's browser. It starts an immersive session, in which controllers and hands work as in [XR games](xr.md) anywhere. Where the headset can show the room, the session is one for augmented reality, and `passthrough` of the `XrOrigin` works.

WebXR draws with WebGPU where the browser can, and with WebGL 2 otherwise. So an XR preset should keep `gles` on.

## What does not work yet

- [Multiplayer](multiplayer.md): browsers cannot send UDP. Set `net = false`.
- Swift code. Set `swift = false` to export without it.
- Physics and everything else run on one thread, since threads on the web need special server settings.
