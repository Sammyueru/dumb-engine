# Scenes and Placed Scenes

How scenes are read and written, and how changes to placed scenes are kept.

[Scenes](../usr/scenes.md) describes the file format. All of this is in [scene.rs](../../crates/engine/src/scene.rs).

## Writing

`save_scene` writes entities with their id, and for each component the fields that differ from the defaults. `transient` components are skipped, and so are entities with `Generated`, which came from a placed scene.

Ids stay the same from save to save, because other scenes can refer to them. New ones are random, so that two people who add something do not get the same id in a merge.

## Placed scenes

`instantiate_scenes` runs in `PreUpdate`, in edit mode as well. For each `SceneInstance` whose contents are missing it loads the scene, marks each entity with `Generated { source, instance }`, and attaches them to the instance. Contents that are placed scenes are filled in the same way in the next round, until nothing is left. Before that, `scene_contains` refuses circles.

An entity inside is known by its path: the ids in each scene on the way, such as `%4%7`.

## Overrides

The world only has the final values. What was changed is found by comparing: `Baseline` loads the scene's file into a world of its own, and on saving, every difference becomes a `%` line. Nothing has to be marked as changed while editing, so everything that edits a world works with placed scenes, including game code and circuits.

When a scene file changes, `refresh_instances` does this:

1. Collect the differences with the old text.
2. Remove the contents and load the new text.
3. Apply the differences.

So an instance follows its file, except where it was changed. References to entities inside are carried over by path.

## Nothing gets lost

Lines about unknown components, or about entities that are no longer in the placed scene, go to `UnknownComponents`. They are written back on saving, and tried again after code was loaded.
