# Rendering

A small forward renderer, made for the kind of graphics chip that is in phones and headsets.

## The frame

One pass for the sun's shadows, then one for everything else, with tone mapping at the end of the shader rather than in a pass of its own. Depth and multisampled colour never have to leave the chip's tile memory. All of the shaders are in [shader.wgsl](../../crates/render/src/shader.wgsl).

Everything visible becomes an instance in one buffer. Instances are sorted by pipeline, mesh and texture, and each group is one draw call. Transparent things are sorted by distance.

Both eyes share this list. Each is drawn into its own image, with one uniform buffer for all views.

wgpu is used with Vulkan, Metal, and optionally Direct3D 12 and OpenGL ES.

## Shader circuits

[shader.rs](../../crates/circuits/src/shader.rs) in `dumb_circuits` turns a `.shader` file into two WGSL functions: `custom_look` for pixels and `custom_offset` for corners. [custom.rs](../../crates/render/src/custom.rs) puts them behind `shader.wgsl`, where it also switches on the lines that begin with `//+`, and makes pipelines from that. So custom surfaces get the same light, tone mapping and shadows as others, and those without a shader pay nothing for it.

The renderer does not depend on circuits. The runtime hands over the compiler as `ShaderCompiler`. An export compiles the files, so games have WGSL in their `.shader` files and work without the `circuits` feature.

Types are worked out from the wires while writing: `Any` pins get the widest type that comes in, as when normal circuits calculate. Inputs become names of their own, since WGSL refuses calculations with constants that go wrong, such as 1 / 0. If a shader is broken, the console says so and the mesh looks as if it had none.

A moved surface needs new normals. They come from two more points close by, so `custom_offset` runs three times per corner. Meshes with an offset are never culled, since only the shader knows where they are.

## User interfaces

[ui.rs](../../crates/render/src/ui.rs) turns each `UiPlace` into vector shapes, pictures and text, which are drawn with everything else. Canvases over the screen use one more view, which places them in front of all depths. So there is neither a pipeline nor a pass for them. Lists cut off what is outside by making the rectangles smaller, not with a scissor, because that also works for a canvas that is tilted in the world.

## Assets

Meshes and textures load when something first uses them. `invalidate` drops one when its file changes. Exported games have meshes in a form that is copied to the graphics card as it is, with 16-bit indices when possible.

## Models in code

[solid.rs](../../crates/render/src/solid.rs) turns a `Solid` into triangles; built-in meshes come from there too. It is in the renderer because game code should stay small, and because the editor's copy is optimised while a game's is not.

The system `models` runs in edit mode as well. It looks at components with a `body` in chunks that changed, and gives each entity a transient `ModelMesh` with the path of its mesh, such as `model:3`. The key is the component's bytes, so equal ones share a mesh. Paths are used again when nobody has them any more, because texts are never freed, and each has a version by which renderers and physics notice that it is a different mesh now. Nothing is kept but the key: whoever loads the path runs the `body`. Models from circuits are the exception: they are kept as a `Solid`, and their key is a hash of it.

An export has no such numbers to go by. It loads the game's code, opens each scene without playing, and stores the meshes under a hash of the component's name and fields. `MeshData::load` looks there first. If the code cannot be loaded, the export says so and goes on, since the game can make the meshes too.

Parts may overlap, so cutting takes each closed body by itself. It uses a tree of planes for both sides. Pieces that turn out to belong together become one triangle again, or a hole in a wall would shatter all of it.

Triangles are sorted by picture, and `MeshData::parts` says where each begins. Every part is a draw of its own, except in the shadow map.

A mesh with bones has a [table](#tables) with up to four bones for each vertex, and how much it follows them ([`Skin`](../../crates/render/src/mesh.rs)). The shader finds its entry by `vertex_index`. So the layout of vertices and the pipelines are the same with and without bones, and meshes without them pay nothing.

`Mesher::follow` works out the skin when a `Bone` closes, since then all bones in it are known. A point begins with all of itself at the bone that the skin is in, and hands it on to the next ones as far as it is behind the plane through their joint. Where bones fork, the distance to each branch decides.

`Joint` is an ordinary component, and `Joints` in the renderer looks all of them up once per frame. The matrices of all posed models go into one table, and an instance has in `params.w` where its own begin, or 0 if it is not posed. So differently posed models are still instances of one draw. How far the bones reach decides whether a model is visible. Bones are named, and their places are only known after layout, so `add_joints` asks the renderer through the function in `ModelBones`.

## Vector images

Nothing is ever turned into pixels in advance. The curves of a shape go into a table, and the pixel shader calculates how much of the pixel the shape covers, by counting how often rays to the right and upwards cross its outline. This is the idea of Lengyel's Slug algorithm, whose patent its author [gave to the public](https://terathon.com/blog/decade-slug.html) in 2026. The code here is our own.

1. Import splits all curves into quadratic ones, each going only one way in x and in y. A ray crosses such a curve at most once, which keeps the shader short and free of special cases.
2. Curves are sorted into horizontal and vertical bands. A pixel reads the bands it is in, so its cost depends on what is near it, not on the size of the picture.
3. Colours and gradients are per shape. Shapes are drawn on top of each other within one quad.

Animated images keep several frames. If two frames have the same shapes with the same curves, `smooth` mixes their points in the shader.

Text is the same thing: [text.rs](../../crates/render/src/text.rs) stores the outline of each letter once. A line of text only adds a few numbers per letter.

## Limits

- One sun with shadows, in one map of 2048 pixels, and 16 point lights without
- Skinned meshes only from models in code, not from glTF files
- No normal maps or post-processing
- SVG features that are not supported are reported by the import, not ignored silently

## Tables

Arrays that shaders read, such as poses, skins and the curves of vector images, are textures, read texel by texel with `textureLoad` ([table.rs](../../crates/render/src/table.rs)). WebGL 2 has no storage buffers, and elsewhere this is as fast. A table fills rows of up to 1024 texels, and a small one is only as wide as its contents, so a small mesh with bones does not take a whole row. The shader takes the width from the texture.
