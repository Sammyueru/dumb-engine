//! Turns the Markdown in `docs/` into a static website:
//!
//! ```sh
//! cargo run -p dumb_docs            # writes to dist/docs
//! cargo run -p dumb_docs -- out/    # or elsewhere
//! ```
//!
//! Each folder below `docs/` is a book. Its `index.md` lists the pages under `## Topics`, in groups with
//! `###` headings; that is the sidebar, and the overview. The files are ordinary Markdown that also reads
//! well without this program. A quote that begins with `Note:`, `Tip:`, `Important:` or `Warning:` is set
//! apart.
//!
//! Broken links, pages that no index lists, and unknown code languages are errors, so the documentation
//! cannot fall apart quietly. The editor's build bakes the website in, for its Help menu.

mod page;
mod theme;

use page::{Page, escape};
use std::{collections::HashMap, fmt::Write, fs, path::Path};

/// Folder, name in the navigation bar, and what it is about.
const BOOKS: [(&str, &str, &str); 2] = [
    ("usr", "Making Games", "Scenes, components, scripting, physics, XR, multiplayer and exporting."),
    ("dev", "Engine Development", "How the engine and the editor work inside, and how to change them."),
];

struct Book {
    folder: &'static str,
    name: &'static str,
    about: &'static str,
    index: Page,
    /// Group name, and its pages in order.
    groups: Vec<(String, Vec<Page>)>,
}
impl Book {
    fn pages(&self) -> impl Iterator<Item = &Page> {
        std::iter::once(&self.index).chain(self.groups.iter().flat_map(|g| &g.1))
    }
}

fn read(p: &Path) -> Result<String, String> {
    fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// All files of the website, as (path, contents).
pub fn site(root: &Path) -> Result<Vec<(String, String)>, String> {
    let mut errors = vec![];
    let mut books = vec![];
    for (folder, name, about) in BOOKS {
        books.push(load(&root.join("docs").join(folder), folder, name, about, &mut errors)?);
    }
    check_links(&books, root, &mut errors);
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    let mut out: Vec<(String, String)> = vec![
        ("index.html".into(), front(&books)),
        ("style.css".into(), theme::CSS.into()),
        ("script.js".into(), theme::JS.into()),
        ("search.js".into(), search_index(&books)),
        ("logo.svg".into(), read(&root.join("assets/logo.svg"))?),
        ("icon.svg".into(), read(&root.join("assets/icon.svg"))?),
    ];
    for b in &books {
        for (g, p) in std::iter::once(("", &b.index)).chain(b.groups.iter().flat_map(|(g, ps)| ps.iter().map(move |p| (g.as_str(), p)))) {
            out.push((format!("{}/{}", b.folder, p.file.replace(".md", ".html")), page_html(&books, b, g, p)));
        }
    }
    Ok(out)
}

/// Writes the website into a folder, and returns the number of pages.
pub fn build(root: &Path, out: &Path) -> Result<usize, String> {
    let files = site(root)?;
    for (p, text) in &files {
        let p = out.join(p);
        let err = |e: std::io::Error| format!("{}: {e}", p.display());
        fs::create_dir_all(p.parent().unwrap()).map_err(err)?;
        fs::write(&p, text).map_err(err)?;
    }
    Ok(files.iter().filter(|f| f.0.ends_with(".html")).count())
}

fn load(dir: &Path, folder: &'static str, name: &'static str, about: &'static str, errors: &mut Vec<String>) -> Result<Book, String> {
    let page = |f: &str, errors: &mut Vec<String>| -> Result<Page, String> {
        let (p, e) = Page::parse(f, &read(&dir.join(f))?);
        errors.extend(e.into_iter().map(|e| format!("docs/{folder}/{f}: {e}")));
        Ok(p)
    };
    let index = page("index.md", errors)?;
    let mut groups = vec![];
    let mut listed = vec!["index.md".to_string()];
    for (g, files) in &index.topics {
        let mut pages = vec![];
        for f in files {
            listed.push(f.clone());
            pages.push(page(f, errors)?);
        }
        groups.push((g.clone(), pages));
    }
    for f in fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        if n.ends_with(".md") && !listed.contains(&n) {
            errors.push(format!("docs/{folder}/index.md does not list {n}"));
        }
    }
    Ok(Book { folder, name, about, index, groups })
}

fn check_links(books: &[Book], root: &Path, errors: &mut Vec<String>) {
    let all: HashMap<String, &Page> = books.iter().flat_map(|b| b.pages().map(|p| (format!("{}/{}", b.folder, p.file), p))).collect();
    for (at, p) in &all {
        for l in p.links.iter().filter(|l| !l.contains("://") && !l.starts_with("mailto:")) {
            let (file, anchor) = l.split_once('#').unwrap_or((l, ""));
            let folder = at.split('/').next().unwrap();
            let to = match file {
                "" => at.clone(),
                f => f.strip_prefix("../").map_or(format!("{folder}/{f}"), String::from),
            };
            match all.get(&to) {
                Some(t) if anchor.is_empty() || t.headings.iter().any(|h| h.id == anchor) => {}
                Some(_) => errors.push(format!("docs/{at}: {l}: there is no such heading")),
                // Sources can be linked to; on the website they lead nowhere, so they are shown as text.
                None if file.starts_with("../../") && root.join(&file[6..]).exists() => {}
                None => errors.push(format!("docs/{at}: {l}: there is no such file")),
            }
        }
    }
}

// ---- pages -------------------------------------------------------------------------------------

fn shell(title: &str, up: &str, nav: &str, body: &str) -> String {
    let title = escape(title);
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title}</title>\n<link rel=\"icon\" href=\"{up}icon.svg\">\n<link rel=\"stylesheet\" href=\"{up}style.css\">\n\
         <script>document.documentElement.dataset.theme=localStorage.theme||'';document.documentElement.dataset.up='{up}'</script>\n\
         <script src=\"{up}script.js\" defer></script>\n</head>\n<body>\n<a class=\"skip\" href=\"#main\">Skip to content</a>\n\
         <header class=\"bar\">\n<button class=\"icon menu\" aria-label=\"Show the navigation\" aria-expanded=\"false\">{menu}</button>\n\
         <a class=\"brand\" href=\"{up}index.html\"><img src=\"{up}logo.svg\" alt=\"\" width=\"26\" height=\"26\">Dumb Engine</a>\n<nav aria-label=\"Books\">{nav}</nav>\n\
         <button class=\"find\" aria-label=\"Search\">{glass}<span>Search</span><kbd>/</kbd></button>\n\
         <button class=\"icon theme\" aria-label=\"Switch between light and dark\">{moon}</button>\n</header>\n{body}\n\
         <dialog class=\"search\" aria-label=\"Search\"><label>{glass}<input type=\"search\" placeholder=\"Search the documentation\" autocomplete=\"off\" spellcheck=\"false\"></label><ul></ul></dialog>\n\
         </body>\n</html>\n",
        menu = theme::MENU,
        glass = theme::GLASS,
        moon = theme::MOON,
    )
}

fn nav(books: &[Book], up: &str, here: &str) -> String {
    books.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "<a href=\"{up}{}/index.html\"{}>{}</a>", b.folder, if b.folder == here { " aria-current=\"true\"" } else { "" }, b.name);
        s
    })
}

fn front(books: &[Book]) -> String {
    let mut s = String::from(
        "<main id=\"main\" class=\"front\">\n<div class=\"hero\"><img src=\"logo.svg\" alt=\"\" width=\"168\" height=\"168\">\n<h1>Dumb Engine</h1>\n\
         <p>A small, fast engine and editor for 3D and 2D games on desktop, mobile and in XR. Program it in Rust, Swift, or with circuits. Public domain.</p>\n\
         <p><a class=\"button\" href=\"usr/getting-started.html\">Get Started</a></p></div>\n<div class=\"cards\">\n",
    );
    for b in books {
        let _ = write!(s, "<section class=\"card\"><h2><a href=\"{0}/index.html\">{1}</a></h2><p>{2}</p><ul>", b.folder, b.name, b.about);
        for p in b.groups.iter().flat_map(|g| &g.1).take(6) {
            let _ = write!(s, "<li><a href=\"{}/{}\">{}</a></li>", b.folder, p.file.replace(".md", ".html"), escape(&p.title));
        }
        s += "</ul></section>\n";
    }
    s += "</div>\n</main>";
    shell("Dumb Engine Documentation", "", &nav(books, "", ""), &s)
}

fn page_html(books: &[Book], b: &Book, group: &str, p: &Page) -> String {
    let link = |p: &Page| p.file.replace(".md", ".html");
    let mut side = format!("<a class=\"top\" href=\"index.html\"{}>{}</a>\n", if p.file == "index.md" { " aria-current=\"page\"" } else { "" }, b.name);
    for (g, ps) in &b.groups {
        let _ = write!(side, "<h2>{}</h2>\n<ul>", escape(g));
        for q in ps {
            let here = if q.file == p.file { " aria-current=\"page\"" } else { "" };
            let _ = write!(side, "<li><a href=\"{}\"{here}>{}</a></li>", link(q), escape(&q.title));
        }
        side += "</ul>\n";
    }
    let eyebrow = if group.is_empty() { "Overview" } else { group };
    let mut s = format!("<p class=\"eyebrow\">{}</p>\n<h1>{}</h1>\n<p class=\"abstract\">{}</p>\n{}", escape(eyebrow), escape(&p.title), p.summary, p.html);
    if p.file == "index.md" {
        s += "<h2 id=\"topics\">Topics</h2>\n";
        for (g, ps) in &b.groups {
            let _ = write!(s, "<section class=\"topics\"><h3>{}</h3><div>", escape(g));
            for q in ps {
                let _ = write!(s, "<p><a href=\"{}\">{}</a><br>{}</p>", link(q), escape(&q.title), q.summary);
            }
            s += "</div></section>\n";
        }
    } else {
        let all: Vec<&Page> = b.pages().collect();
        let i = all.iter().position(|q| q.file == p.file).unwrap();
        s += "<nav class=\"turn\" aria-label=\"Neighbouring pages\">";
        let _ = write!(s, "<a href=\"{}\"><small>Previous</small>{}</a>", link(all[i - 1]), escape(&all[i - 1].title));
        if let Some(n) = all.get(i + 1) {
            let _ = write!(s, "<a class=\"next\" href=\"{}\"><small>Next</small>{}</a>", link(n), escape(&n.title));
        }
        s += "</nav>\n";
    }
    let mut toc = String::new();
    let heads: Vec<_> = p.headings.iter().filter(|h| h.level <= 3).collect();
    if heads.len() > 1 {
        toc += "<aside class=\"toc\" aria-label=\"On this page\"><h2>On This Page</h2><ul>";
        for h in heads {
            let _ = write!(toc, "<li class=\"l{}\"><a href=\"#{}\">{}</a></li>", h.level, h.id, escape(&h.text));
        }
        toc += "</ul></aside>";
    }
    let body = format!("<div class=\"layout\">\n<nav class=\"side\" aria-label=\"Pages\">{side}</nav>\n<main id=\"main\"><article>\n{s}</article></main>\n{toc}\n</div>");
    shell(&format!("{} - Dumb Engine", p.title), "../", &nav(books, "../", b.folder), &body)
}

/// One entry per heading: [page, heading, link, text].
fn search_index(books: &[Book]) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace(['\n', '\r'], " ").replace('<', "\\u003c"));
    let mut s = String::from("window.SEARCH=[");
    for b in books {
        for p in b.pages() {
            for t in &p.sections {
                let at = format!("{}/{}{}", b.folder, p.file.replace(".md", ".html"), if t.0.is_empty() { String::new() } else { format!("#{}", t.0) });
                let _ = write!(s, "[{},{},{},{}],\n", q(&p.title), q(&t.1), q(&at), q(&t.2));
            }
        }
    }
    s + "]"
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_documentation_is_sound() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
        let out = std::env::temp_dir().join(format!("dumb-docs-{}", std::process::id()));
        let n = super::build(root, &out).unwrap_or_else(|e| panic!("{e}"));
        assert!(n > 10);
        std::fs::remove_dir_all(out).unwrap();
    }
}
