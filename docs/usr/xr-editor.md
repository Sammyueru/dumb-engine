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
| Select and move something | Point at it and pinch or pull the trigger, or reach out and grab it |
| Resize it | Hold it with both hands and pull them apart |
| Push it away, pull it closer | Stick up or down while holding |
| Turn it | Stick left or right while holding, or just turn your hand |
| Move yourself | Make a fist or squeeze in empty space, and pull |
| Turn and scale the world | The same with both hands |
| Undo | A, or pinch the middle finger of the right hand |
| Redo | X, or pinch the middle finger of the left hand |
| Bring the panel | B or Y, or pinch the ring finger |
| Select nothing | Pinch in empty space |

Scaling the world is the quickest way to get around: shrink it to a model on a table, take hold of the place you want to go to, and grow it again.

## The panel

The panel floats in front of you and has the list of entities, the inspector, and buttons to add things and to play. Touch it with a fingertip, or point at it and pinch. Grab it with a fist to put it somewhere else. Press Y, or pinch the left ring finger, to hide it.

While you play, your hands belong to the game, but the panel still works, so you can stop.

Turn on Snap on the panel to move things in steps of 25 centimetres and 15 degrees.

> Tip: If tracking of a hand is lost for a moment, what it held stays held.
