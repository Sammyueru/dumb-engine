# The Editor

Find your way around the editor, and learn its shortcuts.

The files and entities of your project are on the left, what you are working on is in the middle, and the inspector is on the right. Below that is the console, with messages from the game and errors from your code. Click an error to go to its line.

On a Mac, read Ctrl as Cmd.

## Looking around a scene

| Do this | To |
| --- | --- |
| Drag with the right button | Look around |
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

## Files

Drag a file onto another folder in the list to move it there. This works for everything in `assets`. Scenes, circuits, shaders and the project's settings that use the file follow, and so do changes you have not saved.

- Code is not changed. The console lists the source files that still mention the old path.
- A `.gltf` model that has its data or pictures in files of their own cannot be moved, and neither can those files. A `.glb` has everything in one file.
- Undo does not bring a file back. Drag it back instead.
- Stop the game first.

## Reloading

The editor watches the project folder. Code is rebuilt and swapped in when it is saved, by the editor or by any other program, and the same goes for pictures, models, circuits, translations and scenes. Entities keep their data: if you add a field to a component, existing ones get its default value.

If code does not compile, the last version that did keeps running.

> Note: A system that panics is switched off until the next reload, and the console says which. An exported game stops instead.

## Language and appearance

The Help and View menus are where you change the editor's language, and switch between dark and light. The editor speaks English, Esperanto, Toki Pona (in Latin letters or Sitelen Pona), Dutch, Spanish, French and Japanese. Names of components, fields and chips are the same in every language, because they are also what you write in code.
