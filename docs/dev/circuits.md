# Circuits

From a graph of chips to bytecode.

## Parts

- [graph.rs](../../crates/circuits/src/graph.rs) reads and writes `.circuit` files.
- [library.rs](../../crates/circuits/src/library.rs) has the chips. A chip has an id, pins, and a function.
- [compile.rs](../../crates/circuits/src/compile.rs) turns a graph into a `Program`.
- [lib.rs](../../crates/circuits/src/lib.rs) runs programs.

`ChipDef` and `Value` are in `dumb_engine`, so that games can add chips without depending on this crate.

## Compiling

Every output pin gets a register. Each chip with an execution pin becomes a block that first computes its inputs and then calls the chip. Chips that only compute something are written into the blocks that use them, so they run when their value is needed, and not at all if it is not.

`math.add`, `math.subtract`, `math.multiply` and `math.divide` become an operation of their own, `Op::Num`, instead of a call. It shares its code with the chips.

The result is a flat list of operations, shared by all entities with the same circuit. An entity itself only has its registers, 20 bytes each, and its running delays.

Problems come with the number of the chip, which the editor uses to mark it.

## Running

An event runs its code to the end. `flow.delay` notes when and where to continue, and ends the run. After a million operations a run is stopped, with a message.

Entities run in their order, whichever circuit they have, since one can change what the next one reads. Each keeps its program, and only looks it up again when `CircuitRuntime::version` has changed, which happens when a circuit or a chip is reloaded.

## Components

The chips `get:Component.field` and `set:Component.field` are made from the table of fields when a circuit is compiled. They remember the position of the field. Reloading code can change it, so once `World::layouts` is a different number, they look it up on each call, until the circuit is compiled again.

## Models

[body.rs](../../crates/circuits/src/body.rs) runs `event.body` apart from the rest, in every frame and in edit mode too. A body can read anything, so nothing could say in advance when its result will change. Running it is cheap compared to making a mesh, and `Models::replace_given` compares the result with the last one.

A `Solid` does not fit into a `Value`, so the wires carry its number in a list that lasts as long as the body runs. The body gets a copy of the registers and its own random numbers, so it leaves no traces. The compiler refuses other chips that do something. The number of parts is limited, since a few `model.join` in a row could ask for billions.

`model.group` is `Special::Collect`: it calls one function before its body and another one after it.

## Adding a chip

Add it to `builtins` in `library.rs`, test it in `tests/circuits.rs`, and describe it in `docs/usr/chips.md`. A test fails if you forget the last part.
