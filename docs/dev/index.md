# Engine Development

How Dumb Engine works inside, and how to change it.

This part is for people who work on the engine and its editor. To make a game with it, read [Making Games](../usr/index.md).

A few rules hold everywhere, and explain most decisions in the code:

- **Memory first.** Data is stored once, close together, and in the smallest form that works. Things that nobody uses are not in the program.
- **The editor may never make people wait.** Work that takes longer than a frame happens on another thread, and what can be updated in part is.
- **Text files for people, binary files for games.** Projects are readable and merge well. Exports are small.
- **Little code.** Less to read, to compile and to go wrong. A dependency has to earn its place.

## Topics

### Start here

- [Building the Engine](building.md)
- [Architecture](architecture.md)
- [Testing](testing.md)

### The engine

- [Entity Component System](ecs.md)
- [Scenes and Placed Scenes](scenes.md)
- [Rendering](rendering.md)
- [Physics Integration](physics.md)
- [Circuits](circuits.md)
- [Networking](networking.md)
- [XR](xr.md)
- [Swift and the C API](swift.md)

### Tools

- [The Editor](editor.md)
- [Hot Reloading](hot-reloading.md)
- [Exporting and the Standalone Editor](exporting.md)
- [Dependencies](dependencies.md)
- [Documentation Generator](documentation.md)
