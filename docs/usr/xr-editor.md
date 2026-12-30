# Editing in XR

Put on a headset and build your scene from the inside, with your hands.

Start your headset's OpenXR runtime (SteamVR, Monado, WiVRn or the like), open the project, and choose Edit in the Headset. Or start there right away:

```sh
dumb edit my-game --xr
```

On a Quest, the editor is [an app of its own](android.md) and always starts like this. To change to another project, use the File menu.

Everything works the same with controllers, gloves and bare hands. The project is the same one as on the desktop, with the same undo history.

## Gestures

| To do this | Do that |
| --- | --- |
| Select something | Point at it and pinch or pull the trigger |
| Move it | The same, and move your hand while holding. Or reach out and grab it |
| Move, rotate or scale it along one axis | Select it, then point at a colored handle and pull it |
| Resize it | Hold it with both hands and pull them apart |
| Push it away, pull it closer | Stick up or down while holding |
| Turn it | Stick left or right while holding, or just turn your hand |
| Move yourself | Make a fist or squeeze in empty space, and pull |
| Turn and scale the world | The same with both hands |
| Undo | A, or pinch the middle finger of the right hand |
| Redo | X (D-pad down on the Steam Frame), or pinch the middle finger of the left hand |
| Bring the panel | B or Y (D-pad up on the Steam Frame), or pinch the ring finger |
| Select nothing | Pinch in empty space |
| Right-click on the panel, a circuit or something in the scene | Point at it and press either stick down. With bare hands, pinch and hold still for a second |

Lights and cameras have no shape of their own, so a small cube shows where they are.

A fist takes hold of what is right at your hand, and otherwise of the world. Use a pinch or the trigger for things further away.

Scaling the world is the quickest way to get around: shrink it to a model on a table, take hold of the place you want to go to, and grow it again.

## The panel

The panel floats in front of you and has the list of entities, the inspector, and buttons to add things and to play. Touch it with a fingertip, or point at it and pinch. Scroll with the stick. Grab it with a fist or by squeezing to put it somewhere else. While you hold it, push the stick up or down to move it away or closer. Hold it with both hands and pull them apart to make it larger. Press Y, or pinch the left ring finger, to hide it.

Press a stick down to right-click, for the [menus](editor.md#menus) of entities, files and tabs. With bare hands, hold a pinch or a fingertip still for about a second. Because of that, let go sooner when you only want to click.

Drag a file from the list out of the panel and let go to put it in the scene. A small cube shows where it will be. Or drop it on [another folder](editor.md#files) to move it there. Hold the trigger or a pinch for this rather than using a fingertip, which lets go when it leaves the panel.

While you play, your hands belong to the game, but the panel still works, so you can stop.

Choose on the panel whether the handles move, rotate or scale. Turn on Snap there to move things in steps of 25 centimetres and 15 degrees.

## Menus in the scene

Right-click something in the scene, and its menu appears next to it. Rename it there, and the panel comes with the name to type. `Add Entity...` puts something new where you pointed. Press anywhere else to close the menu.

## Circuits

Open a [circuit](circuits.md) from the list of files, or with the button beside it in the inspector of an entity that has one. It floats in the scene as a flat board that you can see through, close to what runs it. A thread leads from the board to each entity with that circuit.

- Point at chips and pins, or touch them. Drag from pin to pin to connect them.
- Add a chip with the plus button, by double-clicking the background, or by letting go of a wire over empty space.
- Press a stick down on a chip for its menu, or on the background to add a chip there.
- Drag the background to look around, and zoom with the stick.
- The panel's inspector shows the settings of the chip you select. Select something in the scene to get back to its own.
- While you point at the board, undo and redo are for the circuit.

Grab the board like the panel to move, push, pull or resize it. It stays where you put it in the scene when you move yourself. If you lose it, choose its tab on the panel, then `Bring it here`. Its close button only puts it away. The tab on the panel stays, with your changes.

## Typing

A keyboard appears in front of you whenever you edit a text or a number, or search for something, and leaves when you are done. Tap the keys with your fingertips, or point and pull the trigger. It can be grabbed too. The key with the arrow down hides it.

It works the same on all headsets, including the Steam Frame. It has the letters and symbols of an English keyboard.

You can also use a real keyboard. It types into what has the focus, and the shortcuts are [the same as in the window](editor.md): Ctrl+S saves, Ctrl+Z undoes, and Escape leaves a text. The floating keyboard stays away once you type on a real one.

- On the Steam Frame, connect a Bluetooth or USB keyboard in the system's settings. It works in XR while the editor has the focus, and also in [games](input.md) that run in XR. For a layout other than English, set `XKB_DEFAULT_LAYOUT`, for example to `de`.
- On other Linux computers, the keyboard types into the headset while the editor's window has the focus.
- On a Quest, connect it in the system's settings.

## Seeing your room

On headsets that can show the room around you, such as the Steam Frame, the toolbar of the panel has a button with a house. The scene then stands in your room instead of in the dark. The editor remembers this choice. While you play, the `passthrough` setting of the scene's `XrOrigin` decides, [as in the game](xr.md).

> Tip: If tracking of a hand is lost for a moment, what it held stays held.
