# Exporting

Turn your project into a program for each platform, with presets that share their settings.

Open the export page with the Export button, choose a preset and export. Or use the command line:

```sh
dumb export my-game linux
```

The first export for a platform compiles the engine and takes several minutes. After that, one with changed code takes about two, and one with only changed assets less than a second.

The result is in `dist/`, in a folder named after the preset. Only the parts of the engine that your project uses are included: a game without physics does not contain a physics engine.

## Presets

`export.toml` has two kinds of sections. A `preset` is something you can export. A `feature` is a bundle of settings that presets share.

```toml
[feature.release]
opt = "speed"

[feature.small]
opt = "size"
max_texture = 1024

[feature.headset]
xr = true
tick_rate = 72

[preset.linux]
target = "linux-x64"
features = ["release"]

[preset.quest]
target = "android-arm64"
features = ["small", "headset"]
max_texture = 2048

[preset.demo]
target = "linux-x64"
features = ["release"]
scene = "scenes/demo.scene"
title = "My Game (Demo)"
```

Change `small` once, and everything that uses it changes. The rules are:

- Later features win over earlier ones.
- What a preset sets itself wins over all of its features.
- Lists, such as `exclude`, are added up.
- Features can use other features with `features`.

The export page shows the resulting settings, and where each comes from. So does `dumb presets my-game`. Mistakes, such as an unknown setting, are reported right away for all presets.

## Targets

| Target | Needs |
| --- | --- |
| `linux-x64`, `linux-arm64` | Linux of the same kind, or a cross compiler |
| `windows-x64` | Windows with Visual Studio's build tools |
| `windows-x64-gnu` | MinGW, also from Linux |
| `macos-arm64`, `macos-x64`, `ios-arm64` | A Mac with Xcode |
| `android-arm64`, `android-x64` | The Android SDK (build tools and a platform) and NDK |
| `web` | A clang that can make WebAssembly; see [Games on the Web](web.md) |

For a target that differs from your computer, add it to Rust first, for example with `rustup target add aarch64-linux-android`.

> Note: Exports are tried on Linux, for Linux and Android. Web exports are built on a Mac, but not yet played in a browser. The others have not been tested yet.

## Size and content

| Setting | Default | What it does |
| --- | --- | --- |
| `opt` | `"speed"` | Or `"size"`, for a smaller and slightly slower program |
| `zstd_level` | 19 | How hard to compress assets, 1 to 22 |
| `max_texture` | - | Scales larger pictures down to this many pixels |
| `bake_meshes` | true | Converts glTF to the engine's own smaller format |
| `bake_models` | true | Makes the meshes of [models in code](models.md) and circuits in advance, for the values they have in scenes |
| `prune_unused` | false | Leaves out assets that no scene, circuit or code mentions |
| `embed_assets` | true | Puts the assets into the program file on Linux and Windows. If false, they are in a file next to it |
| `include`, `exclude` | - | Folders, or endings such as `"*.psd"`. `include` makes exceptions to `exclude` |
| `game_features` | - | Cargo features of your crate |

`prune_unused` looks for the exact path of each asset. If your code puts paths together from parts, keep those files with `include`. Fonts and translations are always kept.

## Parts of the engine

Without these settings, the engine looks at what the project uses.

| Setting | What it is |
| --- | --- |
| `physics3d`, `physics2d` | Box3D and Box2D |
| `circuits` | Circuits |
| `text` | Text and fonts |
| `net` | Multiplayer |
| `xr` | OpenXR. False unless set |
| `gles` | OpenGL ES, for devices without Vulkan. False unless set. On the web: a second build with WebGL 2, for browsers without WebGPU, which only they download. True unless set there |
| `dx12` | Direct3D 12 on Windows, next to Vulkan. False unless set |
| `swift` | Swift code. True unless set |

> Warning: Vector images and text have not been tested with `gles` yet.

## The game

| Setting | Default | What it is |
| --- | --- | --- |
| `title` | The project's name | Title of the window or app |
| `scene` | The main scene | The first scene |
| `width`, `height` | 1280, 720 | Size of the window |
| `fullscreen` | false | |
| `vsync` | true | |
| `samples` | 4 | Smooth edges; 1 is off |
| `shadows` | true | |
| `tick_rate` | 60 | Fixed steps per second |

## Android

| Setting | Default | What it is |
| --- | --- | --- |
| `min_sdk`, `target_sdk` | 29, newest installed | Android versions. With `xr`, the target is 32 |
| `version_code` | 1 | Increase it for every upload to a store |
| `permissions` | - | Further permissions. Internet is added for multiplayer games |
| `keystore`, `keystore_alias` | A debug key | Your signing key |
| `openxr_loader` | - | For headsets: the path to another `libopenxr_loader.so` than the usual one |

The password of the keystore is read from the environment variable `DUMB_KEYSTORE_PASSWORD`, so that it does not end up in a file.

Headsets such as the Quest need the OpenXR loader of Khronos in the app. The first export with `xr` downloads it from Maven Central.

The editor [runs on Android too](android.md), but exporting needs a computer.

## Steam Frame

Use the target `linux-arm64` with `xr = true`, as the `steamframe` preset of new projects does. The game then runs directly on the headset, with the OpenXR loader that SteamVR has there.

If a Linux computer has no OpenXR loader, install its package, or put `libopenxr_loader.so.1` next to the program. The setting `openxr_loader` is only for Android.

> Note: This has not been tried on a Steam Frame yet.

## The web

The result is a folder for a web server. How to put it online, and what the web cannot do yet, is in [Games on the Web](web.md).

## macOS and iOS

`sign_identity` is the name of your signing certificate. Without it, the app is only signed for your own computer. Apple's platforms have no OpenXR, so `xr` is not available there.

## Licenses

Every export has a file `THIRD_PARTY.txt` next to or inside it, with the licenses of the libraries in it. The engine asks for nothing, but those libraries do: keep the file with your game.
