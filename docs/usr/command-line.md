# Command Line

Everything the `dumb` program can do without its window.

| Command | What it does |
| --- | --- |
| `dumb <project>` | Opens the editor. Add `--xr` to start in the headset |
| `dumb new <folder>` | Creates a project. Add `--swift` for Swift code |
| `dumb run <project>` | Builds the code and plays the main scene. Add `--xr` for the headset |
| `dumb build <project>` | Builds the code and checks the main scene |
| `dumb export <project> <preset>` | [Exports](exporting.md) |
| `dumb android <file.apk> [projects]` | Makes [the editor for Android and Quest](android.md), with these projects in it |
| `dumb presets <project>` | Lists the presets, their settings, and where those come from |
| `dumb setup` | Downloads everything that builds need, to work offline later |
| `dumb clean` | Deletes compiled code. It is made again when needed |
| `dumb docs` | Opens this documentation |
| `dumb licenses` | Prints the licenses of the engine and everything built into the editor |
| `dumb shot <project> <file.png>` | Makes a picture of the editor, without opening a window |

Commands end with an error code if something goes wrong, so they can be used in scripts and on build servers.

## Pictures of the editor

`dumb shot` takes `--size 1920x1080`, `--light`, `--open FILE`, `--select NAME`, `--play SECONDS`, `--export-page` and `--language CODE`. `--click X,Y` and `--right-click X,Y` press something first, in the order given, to see menus. `--type TEXT` types where the cursor is, and `--wait SECONDS` lets [language servers](editor.md#writing-code) start and answer, in the same order. The places are in points, of which a picture has two for every three pixels.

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
