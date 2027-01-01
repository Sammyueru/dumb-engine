# The Editor

One editor behind three faces: a window, a headset and the tests.

| File | What it does |
| --- | --- |
| [core.rs](../../crates/editor/src/core.rs) | The open project, undo, play mode, builds. No interface at all |
| [android.rs](../../crates/editor/src/android.rs) | Starts the [app for Android](exporting.md#the-editor-for-android) |
| [host.rs](../../crates/editor/src/host.rs) | Draws the interface into a window, a picture or a panel in XR |
| [launcher.rs](../../crates/editor/src/launcher.rs) | The window that `dumb` opens without a project. It runs on the event loop first (`run_app_on_demand`), then hands it to the editor |
| [desktop.rs](../../crates/editor/src/desktop.rs) | `dumb install-app`: a `.desktop` entry on Linux, an app bundle on macOS. Also adds `~/.cargo/bin` to `PATH` for programs started from a menu |
| [ui.rs](../../crates/editor/src/ui.rs) | Toolbar, lists, tabs, menus, console |
| [viewport.rs](../../crates/editor/src/viewport.rs) | The scene: camera, selecting, gizmos |
| [xr_mode.rs](../../crates/editor/src/xr_mode.rs), [xr_gizmo.rs](../../crates/editor/src/xr_gizmo.rs) | [The headset](xr.md): hands and handles |
| [inspector.rs](../../crates/editor/src/inspector.rs) | Fields of components, made from their tables |
| [code_ui.rs](../../crates/editor/src/code_ui.rs), [circuit_ui.rs](../../crates/editor/src/circuit_ui.rs), [export_ui.rs](../../crates/editor/src/export_ui.rs) | The other kinds of pages |
| [lsp.rs](../../crates/editor/src/lsp.rs) | [Language servers](#language-servers) |
| [git.rs](../../crates/editor/src/git.rs) | [Changes](#git): commits, branches, history |
| [keys.rs](../../crates/editor/src/keys.rs) | Real keys for egui, where no window gets them |
| [theme.rs](../../crates/editor/src/theme.rs) | Colours, squircles, icons, fonts |
| [tr.rs](../../crates/editor/src/tr.rs) | Translations |

## Changing the scene

Always go through `Editor::change`:

```rust
use dumb_engine::*;

fn paint_red(ed: &mut Editor, e: Entity) {
    ed.change("Paint", None, |ed| {
        if let Some(m) = ed.app.world.get_mut::<MeshRenderer>(e) {
            m.color = Color::rgb(1.0, 0.0, 0.0);
        }
    });
}
```

It takes a snapshot first, which is [nearly free](ecs.md). With a key instead of `None`, changes with the same key become one step until `end_merge`, for sliders and dragging.

## Moving files

`Editor::move_file` changes the string that all uses of the path share (`World::rename_str`), so components, snapshots and the renderer's caches follow without being looked at. Texts are searched for the path in quotes: files, the texts of placed scenes, unknown components, and the literals of open circuits.

`Editor::rename_file` does the same for a new name. For folders both paths end with a slash, and then `follow` and `moved` replace the beginnings of paths. `Editor::delete_file` moves things to `.dumb/trash`, since undo has no files.

## Menus

Use `context_menu` and `menu_entry` from `ui.rs`, which look the same everywhere and get larger lines in the headset. A widget with a menu needs nothing else for touch screens and bare hands: egui takes a finger that is held still for a right-click.

## Drawing

The interface is made with egui and shares the renderer's graphics device. It is only drawn when something happens, so an idle editor uses no processor time. Everything that does its work elsewhere (builds, file watching, exports) calls `wake` when it is done.

## The look

Shapes come from `squircle_shape` in `theme.rs`: corners whose curve begins gradually, instead of a quarter circle. Use the functions and the palette there rather than egui's own frames, so that both appearances fit. Icons are drawn from lines in code. They stay sharp, and cost no files.

## Touch screens

egui makes a mouse out of the first finger. `Viewport` handles what remains: two fingers, larger handles, and a tap that only becomes a drag when the finger moves. `UiState::fit` makes room on small screens.

Android's own keyboard needs Java to work with text, and the app has none. `TouchKeys` therefore shows the [keyboard of the headset](xr.md#the-editor-in-xr) at the bottom.

## Git

[git.rs](../../crates/editor/src/git.rs) runs the `git` program, so that keys, credential helpers, hooks and large files work as people have set them up. Threads do that, and send a `Reply`. The page only shows the last answer.

- `git status` runs when files change, and when the window gets the focus back.
- Paths go through standard input with `--pathspec-from-file`, so that their number and names do not matter.
- Commits use `--only`, so what someone put into the index for another commit stays there.
- Nothing may ask for a password, since nobody would see the question. `GIT_TERMINAL_PROMPT=0` and `BatchMode` make it fail instead.
- What changes files saves everything first (`wants_save`), and the editor reloads what is different afterwards, as after any change from outside.

## Language servers

[lsp.rs](../../crates/editor/src/lsp.rs) runs rust-analyzer and sourcekit-lsp as processes of their own, and speaks JSON with them. One thread writes and one reads; the interface only looks at what has arrived, once per frame. Answers to old questions are dropped.

- A changed document is sent as a whole. `CodeDoc::rev` says whether it has changed, so raise it wherever the text does.
- Columns are in UTF-16 units there, and characters here.
- rust-analyzer does not run `cargo check`, because the editor builds after saving anyway. It has a target folder of its own, or the two would wait for each other.
- It waits for the first build, which downloads what it needs too.
- It can be behind the compiler. Some versions do not understand `offset_of!` of a newer standard library, which `component!` and `behavior!` use, and report mistakes with types called `{unknown}`. Those are not shown.
- sourcekit-lsp gets a `compile_commands.json` in `.dumb/sourcekit`, written when it starts.
- In the headset, only the interface there has servers.

> Note: Swift has not been tried with this yet, only Rust on Linux.

## Translations

The English text is the key: `t("Save All")`. `tf` fills in names and `tn` numbers. Every other language has a file in [lang](../../crates/editor/lang). A test finds texts in the code that are missing there, and lines that nothing uses.

To add a language, copy a file, translate it, and add it to the list in `tr.rs`. Sitelen Pona falls back to Toki Pona, so only what differs has to be there.

Do not translate names of components, fields and chips. They are what people type in code.

> Note: The present translations were made by a language model. Corrections from people who speak these languages are very welcome.
