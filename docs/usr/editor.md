# The Editor

Find your way around the editor, and learn its shortcuts.

The files and entities of your project are on the left, what you are working on is in the middle, and the inspector is on the right. Below that is the console, with messages from the game and errors from your code. Click an error to go to its line.

On a Mac, read Ctrl as Cmd.

## Looking around a scene

| Do this | To |
| --- | --- |
| Drag with the right button | Look around |
| Click with the right button | [Menu](#menus) for what is there |
| Hold the right button and press W A S D, Q or E | Fly |
| Drag with the middle button, or Shift and the right button | Slide sideways |
| Alt and drag with the left button | Circle around what you look at |
| Scroll or pinch | Zoom |
| F | Look at the selection |

The 2D button switches to a flat view, in which the right button slides.

## Changing a scene

| Shortcut | What it does |
| --- | --- |
| W, E, R | Move, rotate or scale |
| Hold Ctrl while dragging | Switch snapping on or off for now |
| Ctrl+Shift+L | Add an entity |
| Ctrl+D | Duplicate |
| F2 | Rename |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste. Entities are plain text, so they can go to another project, or into a chat |
| Delete | Delete |
| Ctrl+A | Select everything |
| Escape | Select nothing |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |

## Everywhere

| Shortcut | What it does |
| --- | --- |
| Ctrl+P | Open a file by typing part of its name |
| Ctrl+S | Save everything |
| Ctrl+R | Play or stop |
| Ctrl+W | Close the tab |
| Ctrl+0 | Show or hide the left side |
| F1 | This documentation |

## Placing assets

Drag models, pictures, scenes and circuits from the file list into the scene. In the inspector, asset fields suggest matching files.

## Menus

Right-click something for what you can do with it: entities, in the list or in the scene itself, files, folders, tabs, chips, and the empty space below the lists. On a touch screen, hold your finger still instead.

`Add Entity...` in the menu of the scene puts the new entity where you clicked.

## Files

The menu of a file or folder can rename and delete it, and that of a folder makes new things in it: folders anywhere, scenes and circuits in `assets`, and source files where your code is. F2 renames what you clicked last in the list. Enter takes the new name, and Escape keeps the old one. The ending of a file, such as `.png`, always stays.

Deleting asks first, and says which files use what you delete. It then goes to `.dumb/trash` in the project. To get it back, move it out of there with your system's file manager. The open scene and the one that the game starts with cannot be deleted.

Drag a file onto another folder in the list to move it there. This works for everything in `assets`.

When you move or rename a file or a folder in `assets`, the scenes, circuits, shaders and project settings that use it follow, and so do changes you have not saved.

- Code is not changed. The console lists the source files that still mention the old path.
- A `.gltf` model that has its data or pictures in files of their own cannot be moved, and neither can those files. You can rename the model, but not what belongs to it. A `.glb` has everything in one file.
- Undo is not for files. Drag it back, or rename it again.
- Stop the game first.

## Changes

The page with the branch, on the left, keeps the history of your project with [git](https://git-scm.com), which has to be installed. If the project has no history yet, press `Keep History`.

It lists every file that differs from the last commit. A letter says what happened: A for added, M for modified, D for deleted, R for renamed and ! for a conflict. The file list shows these letters too.

| Do this | To |
| --- | --- |
| Click a file | See what changed in it |
| Click it with the right button | Open it, or discard its changes |
| Clear its check mark | Leave it out of the next commit |
| Write what you did, and press `Commit` | Commit the files with a check mark |
| Press the name of the branch | Change to another branch, or make a new one |
| Press the arrow up | Push: send your commits to others. The first time, it asks where to |
| Press the arrow down | Pull: get the commits of others |
| Press the clock | See the history. Click a commit to see what it changed |

- Everything is saved first, so that a commit has what you see.
- Discarding puts a copy into `.dumb/trash` in the project.
- If you and others changed the same place, git cannot decide. The file is then marked as a conflict, and its menu has your version and theirs to choose from. You can also edit it yourself and then commit. `Undo Merge` goes back to before the pull.
- Files that git already waits to commit, but that you cleared here, stay as they are.
- If the project is a folder in a larger repository, only the project is shown and committed.

The editor cannot ask for passwords. Pushing and pulling work if they work in a terminal without typing one, so with a key in an SSH agent or a credential helper.

## Writing code

While you type Rust or Swift, the editor suggests what could come next, and marks mistakes before you save.

| Do this | To |
| --- | --- |
| Type, or press Ctrl+Space | See suggestions |
| Up, Down, then Enter or Tab | Take one. Escape closes the list |
| Rest the pointer on a word | See what it is |
| F12, or Ctrl and click | Go to where it is defined. Also in the menu of a right-click |

Definitions in the engine or in a library open too, but can only be read.

This needs a language server. If it is missing, the console says so, and everything else works without it:

- Rust: `rustup component add rust-analyzer`
- Swift: `sourcekit-lsp`, which is part of the [Swift toolchain](https://www.swift.org/install). After adding a file, close all Swift files and open them again, so that it knows about it.

It starts with the first file you open, after the first build, and stops when you close the last one, as it can take more memory than the editor itself. The first time it has to compile a few things, and the top of the window says `Analyzing code` until it is done. `Code Assistance` in the View menu turns it off.

## Reloading

The editor watches the project folder. Code is rebuilt and swapped in when it is saved, by the editor or by any other program, and the same goes for pictures, models, circuits, translations and scenes. Entities keep their data: if you add a field to a component, existing ones get its default value.

If code does not compile, the last version that did keeps running.

> Note: A system that panics is switched off until the next reload, and the console says which. An exported game stops instead.

## Language and appearance

The Help and View menus are where you change the editor's language, and switch between dark and light. The editor speaks English, Esperanto, Toki Pona (in Latin letters or Sitelen Pona), Dutch, Spanish, French and Japanese. Names of components, fields and chips are the same in every language, because they are also what you write in code.
