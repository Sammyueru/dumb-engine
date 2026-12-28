# Circuits

Make things happen by connecting chips with wires, without writing code.

If you know the circuits of Rec Room, this will look familiar. A circuit is a file with chips and wires. An entity runs it when it has a `Circuit` component that points at the file, and any number of entities can share one.

## Two kinds of wires

Execution wires say when something happens. They leave an event chip, such as `event.update`, and go from chip to chip.

Data wires say what values are used: numbers, texts, colours, entities. A chip asks for its inputs at the moment it runs, so chips without an execution pin need no wiring for order.

## Building one

1. Create a circuit from the File menu, or open an existing one.
2. Double-click the background to add a chip, and type part of its name.
3. Drag from a pin to another pin to connect them. Let go over empty space to add a chip that is connected right away.
4. Type values for inputs that have no wire into the chip itself.
5. Drag the file onto an entity in the scene.

In a headset the circuit [floats in the scene](xr-editor.md#circuits) instead.

Mistakes, such as a missing chip, are marked on the chip in question. Save, and running copies switch to the new version while keeping the values of their variables.

## A first circuit

This turns an entity around its vertical axis:

```circuit
dumbcircuit 1
chip 1 event.update 0,0
chip 2 time.elapsed 0,120
chip 3 math.multiply 200,120 b=90
chip 4 vec.make 400,120
chip 5 rotation.euler 600,120
chip 6 set:Transform.rotation 800,0
wire 1.then 6.run
wire 2.seconds 3.a
wire 3.out 4.y
wire 4.out 5.degrees
wire 5.out 6.value
```

Circuit files are text. You will normally draw them, but you can also paste this into a file.

## Components

For every field of every component there is a chip that reads it (`get:Transform.position`) and one that writes it (`set:Transform.position`). That includes your own components from Rust and Swift, so programmers can prepare the building blocks and others can use them. Leave the `entity` input empty to mean the entity that runs the circuit.

## Variables

Variables keep a value from one moment to the next. Each entity has its own. Read them with `var.get` and write them with `var.set`.

## Events and signals

`event.start` runs once, `event.update` every frame, `event.collision` when something is touched and `event.key` for a key. With `signal.send` a circuit can wake up `event.signal` chips with the same name, in one entity or, without a target, in all.

`flow.delay` waits before it continues; the rest of the game goes on meanwhile. `flow.for` repeats something within one frame.

> Note: A circuit that goes round in circles without end is stopped after a million steps, with a message in the console, so it cannot freeze the game.

## Models

A circuit can also describe the mesh of its entity, out of boxes, balls and tubes. That begins with `event.body`; see [Models in Code](models.md#in-circuits).

## Speed

Circuits are translated to a compact form when they load. Running one takes no memory allocations, and values are only computed where they are used. They are fine for hundreds of entities; for tens of thousands, write a system in [Rust](rust.md) or [Swift](swift.md).

[Chip Reference](chips.md) lists all chips.
