# Command Line

Everything the `dumb` program can do, most of it without a window.

| Command | What it does |
| --- | --- |
| `dumb` | Opens the [project launcher](#the-launcher-and-your-apps) |
| `dumb <project>` | Opens the editor. Add `--xr` to start in the headset |
| `dumb new <folder>` | Creates a project. Add `--swift` for Swift code |
| `dumb run <project>` | Builds the code and plays the main scene. Add `--xr` for the headset |
| `dumb build <project>` | Builds the code and checks the main scene |
| `dumb export <project> <preset>` | [Exports](exporting.md) |
| `dumb android <file.apk> [projects]` | Makes [the editor for Android and Quest](android.md), with these projects in it |
| `dumb presets <project>` | Lists the presets, their settings, and where those come from |
| `dumb install-app` | Puts Dumb Engine with its icon among your apps, on Linux and macOS |
| `dumb setup` | Downloads everything that builds need, to work offline later |
| `dumb clean` | Deletes compiled code. It is made again when needed |
| `dumb docs` | Opens this documentation |
| `dumb licenses` | Prints the licenses of the engine and everything built into the editor |
| `dumb shot <project> <file.png>` | Makes a picture of the editor, without opening a window |

Commands end with an error code if something goes wrong, so they can be used in scripts and on build servers.

## The launcher and your apps

Without a project, `dumb` opens a small window with the projects you opened before. From there you can make a new one, open a folder, or drop a project folder onto the window. Projects that fail to open show why, and you can pick another.

`dumb install-app` (or Add to Apps in the launcher) makes Dumb Engine start from the menu or dock like any other program, with its icon:

- On Linux, it writes `~/.local/share/applications/dumb-engine.desktop` and the icon into `~/.local/share/icons/hicolor`. The entry starts the `dumb` that you ran the command with, so run it again if you move that program.
- On macOS, it makes `~/Applications/Dumb Engine.app` with a copy of `dumb` inside. Run it again after you update `dumb`, so that the copy follows.

To take it away again, delete those files. Programs started from a menu do not get the paths that your shell adds, so the editor adds `~/.cargo/bin` itself (and Homebrew's folders on macOS), to find `cargo`, `swiftc` and `rust-analyzer`. To choose folders the launcher uses the system's dialog: on Linux that is `zenity` or `kdialog`, and without them you can type the folder.

## Pictures of the editor

`dumb shot` takes `--size 1920x1080`, `--light`, `--open FILE`, `--select NAME`, `--play SECONDS`, `--export-page` and `--language CODE`. `--click X,Y` and `--right-click X,Y` press something first, in the order given, to see menus. `--type TEXT` types where the cursor is, and `--wait SECONDS` lets [language servers](editor.md#writing-code) start and answer, in the same order. The places are in points, of which a picture has two for every three pixels.

With `--launcher` it shows [the launcher](#the-launcher-and-your-apps) instead, and the project is not used.

With `--headset` it shows what you would see [in XR](xr-editor.md), without needing a headset. `--open` a circuit to see it floating in the scene, and add `--find chip` for the list of chips and the keyboard. `--select NAME --menu` shows the menu of something in the scene.

## Where things are kept

| What | Linux | macOS | Windows |
| --- | --- | --- | --- |
| The engine, libraries and settings | `~/.local/share/dumb-engine` | `~/Library/Application Support/dumb-engine` | `%LOCALAPPDATA%\dumb-engine` |
| Compiled code | `~/.cache/dumb-engine` | `~/Library/Caches/dumb-engine` | the same folder |

Both are shared by all projects, and safe to delete; what is needed is made or downloaded again. The first one also has your editor settings.

## Environment variables

| Variable | What it does |
| --- | --- |
| `DUMB_KEYSTORE_PASSWORD` | Password for signing Android apps |
| `DUMB_DEPS_MIRROR` | An address to try first for Box2D and Box3D. `{name}` and `{commit}` are filled in |
| `DUMB_THIRD_PARTY` | A folder in which those libraries already are, or should be kept |
| `XKB_DEFAULT_LAYOUT` | The layout of a real keyboard [in XR](xr-editor.md#typing) on the Steam Frame |
| `ANDROID_HOME`, `ANDROID_NDK_HOME` | Where the Android SDK and NDK are, if not in the usual place |
