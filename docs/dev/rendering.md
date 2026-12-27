# Rendering

A small forward renderer, made for the kind of graphics chip that is in phones and headsets.

## The frame

One pass for the sun's shadows, then one for everything else, with tone mapping at the end of the shader rather than in a pass of its own. Depth and multisampled colour never have to leave the chip's tile memory. All of the shaders are in [shader.wgsl](../../crates/render/src/shader.wgsl).

Everything visible becomes an instance in one buffer. Instances are sorted by pipeline, mesh and texture, and each group is one draw call. Transparent things are sorted by distance.

Both eyes share this list. Each is drawn into its own image, with one uniform buffer for all views.

wgpu is used with Vulkan, Metal, and optionally Direct3D 12 and OpenGL ES.

## Assets

Meshes and textures load when something first uses them. `invalidate` drops one when its file changes. Exported games have meshes in a form that is copied to the graphics card as it is, with 16-bit indices when possible.

## Vector images

Nothing is ever turned into pixels in advance. The curves of a shape go into a buffer, and the pixel shader calculates how much of the pixel the shape covers, by counting how often rays to the right and upwards cross its outline. This is the idea of Lengyel's Slug algorithm, whose patent its author [gave to the public](https://terathon.com/blog/decade-slug.html) in 2026. The code here is our own.

1. Import splits all curves into quadratic ones, each going only one way in x and in y. A ray crosses such a curve at most once, which keeps the shader short and free of special cases.
2. Curves are sorted into horizontal and vertical bands. A pixel reads the bands it is in, so its cost depends on what is near it, not on the size of the picture.
3. Colours and gradients are per shape. Shapes are drawn on top of each other within one quad.

Animated images keep several frames. If two frames have the same shapes with the same curves, `smooth` mixes their points in the shader.

Text is the same thing: [text.rs](../../crates/render/src/text.rs) stores the outline of each letter once. A line of text only adds a few numbers per letter.

## Limits

- One sun with shadows, in one map of 2048 pixels, and 16 point lights without
- No skinned meshes, normal maps or post-processing
- SVG features that are not supported are reported by the import, not ignored silently
