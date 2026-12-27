# Translations

Show your game in the player's own language.

Put one file per language in `assets/lang/`, named after its code: `en.lang`, `nl.lang`, `pt-BR.lang`. They are found by themselves.

```lang
@name Nederlands
# Lines that start with a hash are comments.
menu.play = Spelen
greeting = Hallo {name}!
coins = {n} munten
coins[one] = {n} munt
```

The editor reloads them when you save, so you see changes while the game runs.

## Text in scenes

Write a key into the `value` of a `Text`, and it shows the translation. Plain sentences work as keys too: without a translation, the key itself is shown.

## Text from code

```rust
use dumb_engine::*;

fn say(w: &mut World) {
    let play = w.tr("menu.play").to_string();
    let hello = w.tr_with("greeting", &[("name", &"Mira")]);
    let coins = w.tr_count("coins", 3); // chooses coins[one] or coins
    w.log(Level::Info, format!("{play} {hello} {coins}"));
    w.set_language("nl");
}
```

Swift has `world.translate(_:)` and `world.setLanguage(_:)`; circuits have `text.translate` and `text.set_language`.

## Which language is used

The game starts in the language of the player's system, or the closest one there is: someone with Canadian French gets `fr`, and someone with British English gets `en-US` if that is the only English. If nothing fits, `language` in `project.toml` decides, or else the first file.

When a language lacks a text, the engine looks further in this order:

1. The language named after `@fallback`, if the file has such a line.
2. The same code without its last part. `pt-BR.lang` only has to contain what differs from `pt.lang`.
3. The default language.
4. The key itself.

`@alias` gives a language further codes it should be found by.

## Numbers

Use `[one]` for the form that goes with a single thing. The engine knows that Japanese and Toki Pona have no such form, and that French uses it for zero as well.

> Note: Languages with more than two forms, such as Polish or Arabic, are not fully covered yet.

## Letters

Make sure a font in your project has the letters you need. See [Text](graphics.md#text).

The editor uses the same mechanism for its own languages.
