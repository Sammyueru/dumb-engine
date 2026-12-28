# Swift and the C API

How code in other languages talks to the engine.

[capi.rs](../../crates/engine/src/capi.rs) has a struct of C functions, `DumbApi`, mirrored in [dumb_engine.h](../../sdk/swift/CDumb/dumb_engine.h). A library exports `dumb_module_c`, and gets the table and the app when it is loaded. It never links to anything in the engine by name.

The Swift SDK is one file, [DumbEngine.swift](../../sdk/swift/DumbEngine.swift), that is compiled into the game's own module. So the compiler can see through it, `each` becomes a plain loop, and there is no package to install.

## Components

Swift structs are laid out in memory like C structs, and so are the engine's components. `register` finds the names, types and positions of the fields with `Mirror`, and passes them on. After that, both sides work on the same memory.

Rust code is compiled for a certain layout of its components. If Swift declares one of the same name, it has to match; if it does not, it is refused with a message that lists the right fields. After such a mistake the component has no id, and the C functions do nothing for it. A mistake in game code must not take the editor down.

## Models

A `body` in Swift returns a `Solid`, which here is a function that describes the part to the engine when it is called. For that there is one C function, `add_solid`, and not one for each shape: it takes a number from `DumbSolid`, and lists of numbers. Shapes go onto a stack. Modifiers and containers take what they need off it, and put one part back. If something is missing, the model has an error instead of a mesh.

`set_body` connects such a function to a component. Registering a component removes its old body first, so that one that is gone from the code is gone after a reload too.

`Random` is written twice, in [random.rs](../../crates/engine/src/random.rs) and in the SDK, and has to give the same numbers.

## Safety

Memory that `each` hands out would become invalid if entities were moved meanwhile. The functions that could do that check whether a loop is running, and refuse with a message.

## Changing the table

Add new functions at the end, raise `VERSION`, and change the header to match. The SDK checks the version when it is loaded. SDK and editor are always delivered together, so there is no need to support older versions.

## Another language

Anything that can make a C library can use the same table. It has to export `dumb_module_c`, and a way to describe structs.
