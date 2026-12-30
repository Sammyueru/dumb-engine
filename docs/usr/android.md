# The Editor on Android and Quest

Take your projects along on a phone, a tablet or a headset, and work on them there.

> Note: This is new. The window for phones and tablets was tried in Lepton, the Android of SteamOS, with made-up touches. It has not been tried on a phone or a Quest yet, and neither has XR in the app.

## Install it

You need a computer with a copy of the engine's repository, the Android SDK (build tools and a platform) and the NDK. Then:

```sh
rustup target add aarch64-linux-android
dumb android editor.apk my-game another-game
adb install -r editor.apk
```

The projects you name come along. If you leave them out, the app starts with a new one. It needs Android 10 or newer, a 64-bit ARM processor and Vulkan 1.1.

On a Quest, turn on developer mode first. The app is then in the library under unknown sources, and opens [in XR](xr-editor.md) right away. On phones and tablets it opens a window.

## What is different

There is no compiler on these devices. Everything else works: scenes, circuits, models in circuits, shaders, playing the game, undo and the settings.

- Your Rust code comes along compiled, so games play as they do on the computer. You can read and change the code too, but the editor then goes on with what was compiled, and the console says so. The changes take effect once a computer has built them.
- Swift code does not run.
- [Exporting](exporting.md), [language servers](editor.md#writing-code) and [git](editor.md#changes) need a computer.

New projects have the code of the template. Add behavior to them with [circuits](circuits.md).

## Touch

| Do this | To |
| --- | --- |
| Tap | Select |
| Drag with one finger | Look around, or pull a handle |
| Drag with two fingers | Slide sideways, and zoom by pinching |
| Hold a finger still | [Menu](editor.md#menus) |

A keyboard appears at the bottom while you edit a text. It has the letters and symbols of an English keyboard. A mouse or a real keyboard works as on a computer, with the same shortcuts, and then the one on the screen stays away.

The File menu lists all projects on the device, and has `New Project`. The editor saves everything when you leave the app.

## Back to the computer

Projects are in a folder that you can reach with a cable:

```sh
adb pull /sdcard/Android/data/net.dumbengine.editor/files/projects/my-game
```

To bring a project to the device again, or your changed code, make the app again and install it over the old one. A project that is on the device already keeps its files, and only gets the newly compiled code. For other changes, copy the files with `adb push` to the same place.

> Warning: Removing the app removes its projects. Get them to your computer first.
