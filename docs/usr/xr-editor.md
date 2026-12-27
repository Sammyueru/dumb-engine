# Editing in XR

Put on a headset and build your scene from the inside, with your hands.

Start your headset's OpenXR runtime (SteamVR, Monado, WiVRn or the like), open the project, and choose Edit in the Headset. Or start there right away:

```sh
dumb edit my-game --xr
```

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

Lights and cameras have no shape of their own, so a small cube shows where they are.

A fist takes hold of what is right at your hand, and otherwise of the world. Use a pinch or the trigger for things further away.

Scaling the world is the quickest way to get around: shrink it to a model on a table, take hold of the place you want to go to, and grow it again.

## The panel

The panel floats in front of you and has the list of entities, the inspector, and buttons to add things and to play. Touch it with a fingertip, or point at it and pinch. Scroll with the stick. Grab it with a fist or by squeezing to put it somewhere else. Press Y, or pinch the left ring finger, to hide it.

While you play, your hands belong to the game, but the panel still works, so you can stop.

Choose on the panel whether the handles move, rotate or scale. Turn on Snap there to move things in steps of 25 centimetres and 15 degrees.

## Seeing your room

On headsets that can show the room around you, such as the Steam Frame, the toolbar of the panel has a button with a house. The scene then stands in your room instead of in the dark. The editor remembers this choice. While you play, the `passthrough` setting of the scene's `XrOrigin` decides, [as in the game](xr.md).

> Tip: If tracking of a hand is lost for a moment, what it held stays held.
