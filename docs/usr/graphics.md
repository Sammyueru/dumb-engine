# Graphics

Show models, pictures, vector images, text and light.

## Models

`MeshRenderer` draws a mesh: one of `builtin:cube`, `builtin:sphere`, `builtin:plane`, `builtin:cylinder` and `builtin:capsule`, or a glTF file (`.glb` or `.gltf`) from your project. Blender and most other 3D programs can export those.

`color` is multiplied with the texture. `metallic` and `roughness` work like everywhere else, and `emissive` makes something shine by itself. Entities with the same mesh and texture are drawn together, so a thousand crates cost little more than one.

> Note: From glTF files the engine takes the shapes, base colours and the first colour texture. Skeletons, animations and other textures are not imported yet.

A `shader` changes how the surface looks, with patterns, glow or waves. You draw one like a circuit, see [Shader Circuits](shaders.md).

You can also [describe meshes in code or circuits](models.md), with bones and pictures, and change them while the game runs.

## Light

A `Directional` light is the sun: it shines along the entity's -Z direction. Only the brightest one is used. It casts shadows, up to 30 metres around the camera. Up to 16 `Point` lights can be on at once; the engine picks the closest. They do not cast shadows.

## Pictures and vector images

`Sprite` shows a picture on a flat square. It takes `.png` and `.jpg`, and also `.svg`.

Vector images are never turned into pixels beforehand. The graphics card draws their curves directly in every frame, so they are sharp at any size and from any angle, and take the same small amount of memory whether they fill a stamp or a wall. This goes for text as well.

For shapes that need it, colours, gradients, strokes, opacity and the usual fill rules are supported. The following are left out, and the console tells you when an image has them: text (convert it to paths), clip paths, masks, filters, blend modes, patterns, embedded pictures, repeating gradients and off-centre radial gradients.

`layer` decides what is on top when sprites overlap.

## Animation

`SpriteAnimation` plays frames, from one of two sources:

- A sprite sheet, as pixels or vectors: set `columns` and `rows`. Frames are counted row by row.
- A vector image with groups named `frame1`, `frame2` and so on, at the top level. What is outside those groups is shown in every frame. Turn on `smooth` to let shapes move from frame to frame, as long as they have the same points in each.

`first` and `count` choose a part, for example the walking frames. `mode` is `Loop`, `Once` or `PingPong`. Set `time` to 0 to start over.

## Text

`Text` needs a font: put a `.ttf` or `.otf` file anywhere in `assets/`. Letters that one font does not have are taken from the project's other fonts, so you can combine a Latin and a Japanese one. `size` is the height of a line in metres, and `width` breaks lines.

Texts are [translated](translations.md) when there is a translation. Turn off `localized` for texts that should stay as they are, such as names of players.

## Cameras

The `Camera` with the highest `priority` is the one you see. `Perspective` is for 3D and `Orthographic` for 2D, where `size` is the height of the view in metres.

## Memory and speed

- Textures are the largest part of most games. Set [`max_texture`](exporting.md) for phones instead of keeping two versions.
- `samples` is 4 by default, which smooths edges and costs little on phones and headsets. Use 1 to turn it off.
- The editor's inspector shows the time per frame, draw calls and memory when nothing is selected.
