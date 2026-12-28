# Entity Component System

How entities are stored, and why undo costs next to nothing.

## Chunks

Entities with the same set of components form an archetype. Its data is in chunks of up to 16 KiB, and in a chunk each component has a column of its own:

```text
[offsets][versions][entities][Transform ...][Velocity ...]
```

Chunks start small and double, so an archetype with one entity does not take 16 KiB. Removing an entity moves the last one into its place, so there are no holes.

## Copy on write

A chunk is an `Arc`. `World::snapshot` copies pointers, not data, and the first write to a chunk that is also in a snapshot copies that chunk. This one mechanism gives the editor:

- undo, where a step only takes the chunks that changed
- play mode, which restores the snapshot from before
- the comparison of placed scenes with their files

Only the world is in a snapshot, not its resources.

## Changes

Each column of a chunk has the number of the last moment it could have been written. `changed_since::<T>` compares it. Asking for `&mut T` in a query counts as a write, whether you write or not, so queries should ask for `&T` where that is enough.

## Queries

`Query` collects matching chunks once, and then walks plain arrays. `query` only takes types that read (`ReadOnly`), so it works with a shared world. `query_mut` checks that no component is asked for twice with one of them mutable, and panics otherwise. `par_for_each` gives each chunk to a small pool of threads that lives as long as the world.

## Visiting

`visit` is for behaviors: it calls a function for one entity after the other, which gets copies of two components and may do anything to the world. As long as no entity comes, goes or moves, it walks the chunks like a query. After that it looks up each remaining entity. Only copies that changed are written back.

## Components are plain data

Fields can be the types in `FieldKind`, and nothing with a destructor. `component!` checks at compile time that every type fits. A component is identified by the hash of its full name, `namespace::Name`, which is the same in Rust, Swift and files.

If two crates define the same name, registering the second one fails and says to use a namespace. If the same crate defines it again with other fields, that is a hot reload: existing data is converted field by field, by name and type. Components from Swift may not change those of Rust, because Rust code was compiled for a certain layout.

There can be 512 types of components, of up to 4 KiB each.

## Unsafe code

Chunks are raw memory, so this crate has most of the engine's unsafe code. Every block says why it is right. If you change [storage.rs](../../crates/ecs/src/storage.rs) or [query.rs](../../crates/ecs/src/query.rs), run the tests with Miri as well:

```sh
cargo +nightly miri test -p dumb_ecs
```
