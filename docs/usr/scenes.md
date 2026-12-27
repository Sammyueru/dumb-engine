# Scenes

Arrange entities in scenes, and place scenes inside other scenes.

A scene is a text file with entities and their components. Anything you use more than once, such as a tree or an enemy, can be a scene of its own that you place in others.

## Placing a scene

Drag a `.scene` file into the view, or choose it when adding an entity. This makes an entity with a `SceneInstance` component, and the contents of the scene appear below it. Placed scenes can contain further placed scenes. Only a scene that contains itself is refused.

Edit the original, and every place that uses it follows.

## Changing one of them

Select something inside a placed scene and change it like anything else. Only what you changed is stored, in the scene you are working in; the rest keeps following the original. The inspector marks changed fields, and its menu can set a component back to what the original says.

You can also add and remove components, delete entities, and attach your own to those inside.

To cut the connection, choose Make Local in the entity's menu. The contents become ordinary entities. The opposite, Save Branch as Scene, puts an entity and everything below it into a file of its own, and an instance of that file in their place.

## Variants

Choose New Inherited Scene in the menu of a scene file to make a scene that starts out as another one and follows its changes: a red car that is otherwise like the car. It is a scene with a placed scene as its only entity.

## Scenes from code

```rust
use dumb_engine::*;

fn next_level(w: &mut World) {
    // Contents appear at the start of the next frame, below the returned entity.
    let tree = w.instantiate("scenes/tree.scene", Transform::at(2.0, 0.0, -3.0));
    w.despawn_tree(tree);

    // Leaves this scene for another one, before the next frame.
    w.change_scene("scenes/level2.scene");
}
```

Swift has `world.instantiate(_:at:)` and `world.changeScene(_:)`; circuits have `entity.spawn` and `scene.change`.

## The file format

You never have to look at it, but it is made to be read, compared and merged:

```scene
dumbscene 1
@1
Name value="Player"
Transform position=0,1,0
@2
Name value="Tree"
SceneInstance scene="scenes/tree.scene"
%4 Transform scale=2,2,2
%4%7 -Light
%5 -
```

Each entity starts with `@` and a number that never changes. Below it is one line per component, with only the fields that differ from their defaults.

Lines that start with `%` change the placed scene. Here, entity 4 of `tree.scene` is larger, entity 7 of the scene placed on its entity 4 has no light, and entity 5 is gone.

If a component's type is unknown, for example because your code does not compile right now, its line is kept and written back when you save. Opening a scene never loses data.
