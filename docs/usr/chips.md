# Chip Reference

All chips that come with the engine.

Chips marked with "runs" have an execution pin: they do something when their turn comes, and then continue. The others only compute a value. Types are converted where that makes sense, so a whole number fits into a number, and a number into all three parts of a vector.

## Events

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `event.start` | - | `then` | Once, when the entity comes to life |
| `event.update` | - | `then`, `dt` | Every frame. `dt` is the time since the last one |
| `event.collision` | - | `began`, `ended`, `other`, `sensor` | When this entity touches something, or stops touching it |
| `event.click` | - | `then` | When the player clicks this entity, a [button or another control](ui.md) |
| `event.change` | - | `then`, `value` | When the player changes this toggle, slider or text field |
| `event.key` | `key` | `pressed`, `released` | When a key such as `Space` or `W` goes down or up |
| `event.signal` | `name` | `then` | When `signal.send` sends this name |
| `event.body` | - | `then` | Describes a [model](models.md#in-circuits). Runs while editing too |
| `event.message` | `name` | `then`, `value`, `from` | When a multiplayer message with this name arrives. `from` is the player who sent it |

## Flow

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `flow.if` | runs, `condition` | `then`, `else` | Continues in one of two ways |
| `flow.for` | runs, `count` | `body`, `done`, `index` | Runs `body` a number of times, then `done` |
| `flow.sequence` | runs | `first`, `second`, `third` | Runs up to three things one after another |
| `flow.delay` | runs, `seconds` | `then` | Continues after some time |

## Numbers

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `math.add` | `a`, `b` | `out` | Adds numbers or vectors |
| `math.subtract` | `a`, `b` | `out` | Subtracts |
| `math.multiply` | `a`, `b` | `out` | Multiplies |
| `math.divide` | `a`, `b` | `out` | Divides |
| `math.modulo` | `a`, `b` | `out` | What remains after dividing |
| `math.min` | `a`, `b` | `out` | The smaller one |
| `math.max` | `a`, `b` | `out` | The larger one |
| `math.lerp` | `a`, `b`, `t` | `out` | A value between `a` and `b`; `t` goes from 0 to 1 |
| `math.clamp` | `x`, `min`, `max` | `out` | Keeps a number between two others |
| `math.noise` | `position` | `out` | Soft hills and valleys, from -1 to 1 |
| `math.random` | `min`, `max` | `out` | A random number |
| `math.abs` | `x` | `out` | Without the minus sign |
| `math.negate` | `x` | `out` | With the sign switched |
| `math.floor` | `x` | `out` | Rounded down |
| `math.round` | `x` | `out` | Rounded |
| `math.sqrt` | `x` | `out` | Square root |
| `math.sin` | `x` | `out` | Sine, of radians |
| `math.cos` | `x` | `out` | Cosine, of radians |

## Logic

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `logic.equal` | `a`, `b` | `out` | Whether two values are the same |
| `logic.less` | `a`, `b` | `out` | Whether `a` is less than `b` |
| `logic.greater` | `a`, `b` | `out` | Whether `a` is greater than `b` |
| `logic.and` | `a`, `b` | `out` | Whether both are true |
| `logic.or` | `a`, `b` | `out` | Whether at least one is true |
| `logic.not` | `a` | `out` | The opposite |
| `logic.select` | `condition`, `true`, `false` | `out` | One of two values |

## Vectors

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `vec.make` | `x`, `y`, `z` | `out` | Three numbers into a vector |
| `vec.split` | `v` | `x`, `y`, `z` | A vector into three numbers |
| `vec.length` | `v` | `out` | Its length |
| `vec.normalize` | `v` | `out` | The same direction, 1 long |
| `vec.distance` | `a`, `b` | `out` | Between two points |
| `vec.dot` | `a`, `b` | `out` | Dot product |
| `vec.cross` | `a`, `b` | `out` | Cross product |

## Rotations

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `rotation.euler` | `degrees` | `out` | From degrees around x, y and z |
| `rotation.combine` | `first`, `then` | `out` | One rotation and then another |
| `rotation.apply` | `rotation`, `v` | `out` | Turns a vector |
| `rotation.look` | `direction` | `out` | Looks in a direction |

## Entities

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `entity.self` | - | `entity` | The entity that runs the circuit |
| `entity.find` | `name` | `entity` | An entity by its name |
| `entity.exists` | `entity` | `out` | Whether it is still there |
| `entity.destroy` | runs, `entity` | - | Removes it, with everything below it |
| `entity.spawn` | runs, `scene`, `position` | `entity` | [Places a scene](scenes.md) |

## Input

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `input.key` | `key` | `held` | Whether a key is held |
| `input.movement` | - | `x`, `y` | WASD, arrow keys and the left stick |
| `input.hand` | `right` | `position`, `rotation`, `select`, `grab` | A tracked hand or controller. See [XR Games](xr.md) |

## Time

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `time.elapsed` | - | `seconds` | Seconds since the game began |

## Physics

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `physics.force` | runs, `entity`, `force` | - | Pushes for this moment |
| `physics.impulse` | runs, `entity`, `impulse` | - | Kicks once |
| `physics.raycast` | `origin`, `ray` | `hit`, `entity`, `point`, `normal` | The first thing in a direction |

## Models

For [models in circuits](models.md#in-circuits). They only work in `event.body`. With nothing connected to `part`, they give nothing.

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `model.add` | runs, `part` | `then` | Adds a part to the model, or to the group that is running |
| `model.group` | runs | `body`, `then`, `solid` | Runs `body`. What that adds becomes one part, `solid` |
| `model.box` | `size`, `radius` | `out` | A box. `radius` makes its edges round |
| `model.sphere` | `radius` | `out` | A ball |
| `model.cylinder` | `radius`, `height` | `out` | A cylinder |
| `model.cone` | `bottom`, `top`, `height` | `out` | A cone, with its radius at the bottom and at the top |
| `model.capsule` | `radius`, `height` | `out` | A cylinder with round ends, which count for the height |
| `model.torus` | `radius`, `tube` | `out` | A ring that lies flat |
| `model.plane` | `x`, `z` | `out` | A flat rectangle that faces up |
| `model.tube` | `from`, `bend`, `to`, `start`, `end` | `out` | A pipe through three points, with its radius at the start and at the end |
| `model.move` | `part`, `by` | `out` | Moves |
| `model.rotate` | `part`, `rotation` | `out` | Turns around the origin |
| `model.scale` | `part`, `by` | `out` | Resizes, by itself on each axis |
| `model.anchor` | `part`, `point` | `out` | Moves this point of its bounding box to the origin, from -1 to 1 on each axis |
| `model.color` | `part`, `color` | `out` | Colours what has no colour of its own |
| `model.segments` | `part`, `count` | `out` | How many sides round things have |
| `model.flat` | `part` | `out` | Shows the triangles instead of smoothing them |
| `model.texture` | `part`, `picture` | `out` | Shows a picture, such as `images/brick.png` |
| `model.tile` | `part`, `metres` | `out` | Repeats the picture after this distance |
| `model.uv` | `part`, `left`, `top`, `width`, `height` | `out` | Shows a piece of the picture, with numbers from 0 to 1 |
| `model.bone` | `part`, `name` | `out` | Moves with a [joint](models.md#bones-and-joints), which is at the origin of the part |
| `model.skin` | `part`, `softness` | `out` | Bends at joints |
| `model.cut` | `from`, `hole` | `out` | Cuts one part out of another |
| `model.intersect` | `a`, `b` | `out` | Leaves only what is in both |
| `model.join` | `a`, `b`, `c`, `d` | `out` | Makes one part out of up to four |
| `model.stack` | `a`, `b`, `c`, `d`, `direction`, `spacing` | `out` | Places parts next to each other |

## Text

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `text.join` | `a`, `b` | `out` | Two values as one text |
| `text.translate` | `key`, `value` | `out` | The text for a key in the player's language. A whole number in `value` takes the place of `{n}`, anything else that of `{value}` |
| `text.language` | - | `code` | The language in use |
| `text.set_language` | runs, `code` | - | Changes the language |

## Scenes

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `scene.change` | runs, `scene` | - | Leaves for another scene |

## Multiplayer

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `net.host` | runs, `port`, `players` | - | Starts a [multiplayer game](multiplayer.md) |
| `net.join` | runs, `ticket` | - | Joins one with a ticket |
| `net.leave` | runs | - | Leaves it |
| `net.status` | - | `online`, `host`, `me`, `players`, `ticket`, `error` | What is going on |
| `net.send` | runs, `name`, `value`, `to` | - | Sends a message to a player, or to everyone if `to` is -1 |
| `net.give` | runs, `entity`, `player` | - | Gives an entity to a player |
| `net.mine` | `entity` | `out` | Whether this machine controls it |

## Signals

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `signal.send` | runs, `name`, `to` | - | Wakes up `event.signal` chips, in one entity or everywhere |

## Testing

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `debug.log` | runs, `value` | - | Writes to the console |

## Components

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `get:Transform.position` | `entity` | `value`, `found` | Reads a field. `found` is false if the entity does not have the component |
| `set:Transform.position` | runs, `entity`, `value` | - | Writes a field, if the entity has the component |

There is a pair like this for each field of each component. Fields of [namespaced](components.md#namespaces) components look like `get:combat::Health.now`. An empty `entity` means the entity that runs the circuit. The position in the world is `get:GlobalTransform.t`, which can only be read.

## Variables

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `var.get:score` | - | `value` | Reads the variable `score` |
| `var.set:score` | runs, `value` | - | Writes it |

## Shaders

[Shader circuits](shaders.md) have chips of their own. They can also use `var.get`, `time.elapsed`, `logic.*`, `vec.*`, and the `math.*` chips except `math.random`. There, all of `math.*` but `math.smoothstep` and `math.power` also works on vectors and colours.

| Chip | Inputs | Outputs | What it does |
| --- | --- | --- | --- |
| `surface.output` | `color`, `alpha`, `metallic`, `roughness`, `emissive`, `offset` | - | The result. What is left alone comes from the `MeshRenderer` |
| `surface.color` | - | `color`, `alpha` | The colour and texture of the `MeshRenderer`. Not for `offset` |
| `surface.position` | - | `world`, `local` | Where this point is, in the world and in the mesh |
| `surface.normal` | - | `normal` | Which way the surface faces |
| `surface.uv` | - | `uv`, `u`, `v` | Where this point is on the texture |
| `surface.view` | - | `direction`, `distance` | To the camera |
| `surface.rim` | `power` | `out` | 0 where the surface faces the camera, 1 at its edges. More `power` makes the edge thinner |
| `texture.sample` | `uv` | `color`, `alpha` | The texture of the `MeshRenderer` at another place. Not for `offset` |
| `color.make` | `red`, `green`, `blue`, `alpha` | `out` | Four numbers into a colour |
| `color.split` | `color` | `red`, `green`, `blue`, `alpha` | A colour into four numbers |
| `color.hue` | `hue`, `saturation`, `value` | `out` | A colour of the rainbow, which `hue` goes through from 0 to 1 |
| `noise.smooth` | `point`, `scale` | `out` | Soft random spots, from 0 to 1. More `scale` makes them smaller |
| `noise.clouds` | `point`, `scale` | `out` | The same with finer details |
| `noise.cells` | `point`, `scale` | `distance`, `random` | Cells like those of a honeycomb or cracked earth: how far the middle is, and a number for each cell |
| `math.smoothstep` | `x`, `min`, `max` | `out` | Goes softly from 0 to 1 while `x` goes from `min` to `max` |
| `math.power` | `x`, `exponent` | `out` | `x` to a power. Below 0 counts as 0 |
| `math.fraction` | `x` | `out` | What is behind the decimal point, so that things repeat |

## Your own

Rust code can [add chips](rust.md#new-chips-for-circuits). They appear in the same list.
