# Shader Circuits

Decide how surfaces look by connecting chips: water, glowing edges, moving patterns.

A shader circuit is drawn like any other [circuit](circuits.md), with the same editor. The difference is where it runs. The graphics card runs it for every pixel, so there are no events and no execution wires. It only answers one question: what does this point look like?

## Making one

1. Choose New Shader Circuit from the File menu.
2. Select an entity with a `MeshRenderer`, and choose the file as its `shader`. Or select the entity and drag the file from the list into the scene.
3. Connect chips to `surface.output`, and save. The scene shows it right away.

What you leave unconnected on `surface.output` stays as the `MeshRenderer` says. Many entities can share a shader and still have their own `color`, `metallic`, `roughness` and texture.

`time.elapsed` stands still until you play the game.

## A first shader

Edges that glow, in a colour that changes:

```circuit
dumbcircuit 1
chip 1 surface.rim 0,0 power=2
chip 2 time.elapsed 0,120
chip 3 math.multiply 200,120 b=0.1
chip 4 color.hue 400,120
chip 5 math.multiply 600,0
chip 6 surface.output 800,0
wire 1.out 5.a
wire 2.seconds 3.a
wire 3.out 4.hue
wire 4.out 5.b
wire 5.out 6.emissive
```

## The outputs

| Input of `surface.output` | What it does |
| --- | --- |
| `color` | The colour in the light |
| `alpha` | How much covers what is behind, from 0 to 1. If something is connected here, the surface counts as transparent: it is drawn after everything else, and has no shadow |
| `metallic`, `roughness` | As in [Graphics](graphics.md#models), from 0 to 1 |
| `emissive` | Light of its own, added to the rest |
| `offset` | Moves the surface, in metres in the world. Its light and shadow follow |

`offset` runs for the corners of the mesh, not for its pixels. A plane with four corners cannot have waves, so use a mesh with many. It changes the look only: physics and pointing at things use the mesh as it was. Make the offset depend on `surface.position`, not on `surface.uv` or `surface.normal` alone, so that the light follows it well.

## Variables

Variables are numbers and colours with a name that you can use in several places. A shader cannot change them. For something that is different for each entity, use the colour of its `MeshRenderer`, which code and circuits can change.

## Speed

A shader runs for every pixel that its surface covers, in a headset for both eyes. Most chips cost next to nothing. `noise.clouds` and `noise.cells` cost the most, so use few of them on large surfaces. Every shader needs its own draw calls, so sharing one shader is cheaper than having many that are almost the same.

Exported games contain the finished shaders, which the export makes from the circuits.

[Chip Reference](chips.md#shaders) lists all chips.
