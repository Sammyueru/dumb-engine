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

The result is a flat list of operations, shared by all entities with the same circuit. An entity itself only has its registers, 20 bytes each, and its running delays.

Problems come with the number of the chip, which the editor uses to mark it.

## Running

An event runs its code to the end. `flow.delay` notes when and where to continue, and ends the run. After a million operations a run is stopped, with a message.

## Components

The chips `get:Component.field` and `set:Component.field` are made from the table of fields when a circuit is compiled. They look up the position of the field on each call, because reloading code can change it.

## Adding a chip

Add it to `builtins` in `library.rs`, test it in `tests/circuits.rs`, and describe it in `docs/usr/chips.md`. A test fails if you forget the last part.
