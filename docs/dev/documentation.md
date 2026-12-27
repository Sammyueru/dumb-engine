# Documentation Generator

How the Markdown in `docs` becomes this website.

```sh
cargo run -p dumb_docs           # to dist/docs
cargo run -p dumb_docs -- out    # to another folder
```

The result is a folder of plain files. It works from any web server, and when opened directly from disk.

## Writing

Each folder in `docs` is a book: `docs/usr` for people who make games, and `docs/dev` for people who work on the engine. The files are ordinary Markdown, and read well on their own too.

- The first paragraph below the title is the summary, which is also shown in lists and in the search.
- `index.md` lists every page under `## Topics`, in groups with `###`. This is the order in the sidebar as well.
- A quote that begins with `Note:`, `Tip:`, `Important:` or `Warning:` becomes a coloured box.
- Name the language of code: `rust`, `swift`, `c`, `wgsl`, `toml`, `scene`, `circuit`, `sh`, `lang` or `text`.
- Link to pages with their file name, and to sources with a path such as `../../crates/ecs`.
- Write with plain characters: `-`, `...` and straight quotes.

Broken links, pages that no index lists, unknown languages and HTML are errors. The test `the_documentation_is_sound` checks this, and so does every build of the editor, which bakes the website in.

## The code

[page.rs](../../crates/docs/src/page.rs) turns one file into HTML, [lib.rs](../../crates/docs/src/lib.rs) puts the site together, and [theme.rs](../../crates/docs/src/theme.rs) has the style sheet and the little script for searching. Code is highlighted by `dumb_syntax`, the same as in the editor, so pages need no script for that.

Corners use the `corner-shape` property for squircles where the browser has it, and are rounded elsewhere.
