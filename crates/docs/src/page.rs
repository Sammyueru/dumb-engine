//! One Markdown file.

use dumb_syntax::{Kind, Lang, highlight};
use pulldown_cmark::{CodeBlockKind, CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd, html};
use std::fmt::Write;

pub struct Heading {
    pub level: usize,
    pub id: String,
    pub text: String,
}

pub struct Page {
    pub file: String,
    pub title: String,
    /// The first paragraph, as HTML.
    pub summary: String,
    pub html: String,
    pub headings: Vec<Heading>,
    pub links: Vec<String>,
    /// From `## Topics`: groups and their files.
    pub topics: Vec<(String, Vec<String>)>,
    /// For the search: id and title of a heading, and the text below it.
    pub sections: Vec<(String, String, String)>,
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn slug(s: &str) -> String {
    let words: Vec<String> = s.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()).map(String::from).collect();
    words.join("-")
}

fn code(tag: &str, src: &str) -> Result<String, String> {
    let lang = match tag {
        "text" | "lang" => Lang::Plain,
        t => Some(Lang::from_tag(t)).filter(|l| *l != Lang::Plain).ok_or(format!("unknown code language {tag:?}; use text for none"))?,
    };
    let mut s = format!("<div class=\"code\"><button class=\"copy\" aria-label=\"Copy\">Copy</button><pre tabindex=\"0\"><code class=\"{tag}\">");
    let src = src.trim_end();
    let mut at = 0;
    for (end, kind) in highlight(lang, src) {
        let t = escape(&src[at..end]);
        let class = match kind {
            Kind::Plain => "",
            Kind::Keyword => "k",
            Kind::Type => "t",
            Kind::Function => "f",
            Kind::Property => "p",
            Kind::String => "s",
            Kind::Number => "n",
            Kind::Comment => "c",
            Kind::Attribute => "a",
        };
        let _ = if class.is_empty() { write!(s, "{t}") } else { write!(s, "<i class=\"{class}\">{t}</i>") };
        at = end;
    }
    Ok(s + "</code></pre></div>\n")
}

impl Page {
    /// Also returns what is wrong with it.
    pub fn parse(file: &str, src: &str) -> (Page, Vec<String>) {
        let mut errors = vec![];
        let mut p = Page {
            file: file.into(), title: String::new(), summary: String::new(), html: String::new(), headings: vec![], links: vec![], topics: vec![],
            sections: vec![(String::new(), String::new(), String::new())],
        };
        let events: Vec<Event> = Parser::new_ext(src, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH).collect();
        let mut out: Vec<Event> = vec![];
        let mut i = 0;
        let mut topics = false;
        // The events up to the end of what starts at `i`.
        let block = |i: usize| {
            let mut depth = 0;
            let n = events[i..].iter().position(|e| {
                match e {
                    Event::Start(_) => depth += 1,
                    Event::End(_) => depth -= 1,
                    _ => {}
                }
                depth == 0
            });
            &events[i..=i + n.unwrap()]
        };
        let plain = |es: &[Event]| {
            es.iter().fold(String::new(), |mut s, e| {
                match e {
                    Event::Text(t) | Event::Code(t) => s += t,
                    Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::TableCell) => s.push(' '),
                    _ => {}
                }
                s
            })
        };
        while i < events.len() {
            match &events[i] {
                Event::Start(Tag::Heading { level, .. }) => {
                    let b = block(i);
                    let text = plain(b);
                    i += b.len();
                    if *level == HeadingLevel::H1 {
                        if !p.title.is_empty() {
                            errors.push("has two titles".into());
                        }
                        p.sections[0].1 = text.clone();
                        p.title = text;
                        continue;
                    }
                    if file == "index.md" && text == "Topics" {
                        topics = true;
                        continue;
                    }
                    if topics {
                        p.topics.push((text, vec![]));
                        continue;
                    }
                    let mut id = slug(&text);
                    while p.headings.iter().any(|h| h.id == id) {
                        id += "-2";
                    }
                    let n = *level as usize;
                    let mut inner = String::new();
                    html::push_html(&mut inner, b[1..b.len() - 1].iter().cloned());
                    out.push(Event::Html(format!("<h{n} id=\"{id}\">{inner}<a class=\"anchor\" href=\"#{id}\" aria-label=\"Link to this heading\">#</a></h{n}>\n").into()));
                    p.sections.push((id.clone(), text.clone(), String::new()));
                    p.headings.push(Heading { level: n, id, text });
                }
                Event::Start(Tag::List(_)) if topics => {
                    let b = block(i);
                    i += b.len();
                    let files = b.iter().filter_map(|e| if let Event::Start(Tag::Link { dest_url, .. }) = e { Some(dest_url.to_string()) } else { None });
                    match p.topics.last_mut() {
                        Some(t) => t.1.extend(files),
                        None => errors.push("topics need a ### heading".into()),
                    }
                }
                Event::Start(Tag::Paragraph) if p.summary.is_empty() && !p.title.is_empty() => {
                    let b = block(i);
                    i += b.len();
                    p.sections[0].2 += &plain(b);
                    html::push_html(&mut p.summary, b[1..b.len() - 1].iter().cloned().map(|e| relink(e, &mut p.links)));
                }
                Event::Start(Tag::CodeBlock(k)) => {
                    let b = block(i);
                    i += b.len();
                    let tag = if let CodeBlockKind::Fenced(t) = k { t.as_ref() } else { "" };
                    match code(tag, &plain(b)) {
                        Ok(h) => out.push(Event::Html(h.into())),
                        Err(e) => errors.push(e),
                    }
                }
                Event::Start(Tag::BlockQuote(_)) => {
                    let b = block(i);
                    let text = plain(b);
                    let kind = ["Note", "Tip", "Important", "Warning"].into_iter().find(|k| text.starts_with(&format!("{k}:")));
                    let Some(kind) = kind else {
                        out.push(events[i].clone());
                        i += 1;
                        continue;
                    };
                    i += b.len();
                    p.sections.last_mut().unwrap().2 += &text;
                    let mut inner = String::new();
                    let mut first = true;
                    let es: Vec<Event> = b[1..b.len() - 1]
                        .iter()
                        .cloned()
                        .map(|e| match e {
                            Event::Text(t) if std::mem::take(&mut first) => Event::Text(CowStr::from(t[kind.len() + 1..].trim_start().to_string())),
                            e => relink(e, &mut p.links),
                        })
                        .collect();
                    html::push_html(&mut inner, es.into_iter());
                    out.push(Event::Html(format!("<aside class=\"box {}\"><p class=\"kind\">{kind}</p>{inner}</aside>\n", kind.to_lowercase()).into()));
                }
                e => {
                    if let Event::Text(t) | Event::Code(t) = e {
                        p.sections.last_mut().unwrap().2 += t;
                    } else if let Event::SoftBreak | Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::TableCell) = e {
                        p.sections.last_mut().unwrap().2.push(' ');
                    }
                    if let Event::Html(h) | Event::InlineHtml(h) = e {
                        errors.push(format!("contains HTML, which does not read well as text: {}", h.trim()));
                    }
                    let e = match e {
                        Event::Start(Tag::Table(_)) => {
                            out.push(Event::Html("<div class=\"table\">".into()));
                            e.clone()
                        }
                        Event::End(TagEnd::Table) => {
                            out.push(e.clone());
                            Event::Html("</div>\n".into())
                        }
                        e => relink(e.clone(), &mut p.links),
                    };
                    out.push(e);
                    i += 1;
                }
            }
        }
        html::push_html(&mut p.html, out.into_iter());
        if p.title.is_empty() || p.summary.is_empty() {
            errors.push("needs a title and a first paragraph".into());
        }
        (p, errors)
    }
}

/// Notes links, and turns those to other pages from `.md` into `.html`.
fn relink<'a>(e: Event<'a>, links: &mut Vec<String>) -> Event<'a> {
    let Event::Start(Tag::Link { link_type, dest_url, title, id }) = e else { return e };
    links.push(dest_url.to_string());
    let dest_url = if dest_url.contains("://") { dest_url } else { dest_url.replacen(".md", ".html", 1).into() };
    Event::Start(Tag::Link { link_type, dest_url, title, id })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown() {
        let src = "# A `B`\n\nFirst [x](y.md#z).\n\n## One\n\ntext <- 1\n\n## One\n\n> Note: careful\n\n```rust\nlet x = \"<\";\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        let (p, e) = Page::parse("p.md", src);
        assert!(e.is_empty(), "{e:?}");
        assert_eq!((p.title.as_str(), p.summary.as_str()), ("A B", "First <a href=\"y.html#z\">x</a>."));
        assert_eq!(p.links, ["y.md#z"]);
        assert_eq!(p.headings.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["one", "one-2"]);
        assert!(p.html.contains("<aside class=\"box note\"><p class=\"kind\">Note</p><p>careful</p>"), "{}", p.html);
        assert!(p.html.contains("<i class=\"k\">let</i>") && p.html.contains("&lt;"));
        assert_eq!(p.sections[1].2.trim(), "text <- 1");
        for bad in ["text\n", "# A\n\nb\n\n```\nx\n```\n", "# A\n\nb\n\n<b>x</b>\n"] {
            assert!(!Page::parse("p.md", bad).1.is_empty(), "{bad}");
        }
        let (p, _) = Page::parse("index.md", "# A\n\nb\n\n## Topics\n\n### G\n\n- [x](x.md)\n- [y](y.md)\n");
        assert_eq!(p.topics, [("G".to_string(), vec!["x.md".to_string(), "y.md".to_string()])]);
    }
}
