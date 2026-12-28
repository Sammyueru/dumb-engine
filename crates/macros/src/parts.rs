//! Lists of parts in a `body`: expressions one after another, with `if`, `for` and `match` between them, as in
//! SwiftUI. Each becomes `__parts.add(...)`. Where one ends has to be found from the tokens: it does when
//! something complete is followed by a word, number or text.

use crate::*;

/// Functions that take a list of parts in braces behind them, and what they get if there are no parentheses.
const CONTAINERS: [(&str, &str); 5] = [("Group", ""), ("Bone", ""), ("HStack", "0.0,"), ("VStack", "0.0,"), ("ZStack", "0.0,")];
/// The same for methods.
const METHODS: [&str; 2] = ["subtracting", "intersecting"];

/// An expression of type `Parts`.
pub fn parts(s: TokenStream) -> Result<TokenStream> {
    Ok(fill("{ #[allow(unused_mut)] let mut __parts = ::dumb_engine::Parts::default(); { __0 } __parts }", &[list(s)?], None))
}

/// Statements that add everything in `s` to `__parts`.
pub fn list(s: TokenStream) -> Result<TokenStream> {
    let t: Vec<TokenTree> = s.into_iter().collect();
    let (mut i, mut out) = (0, TokenStream::new());
    while i < t.len() {
        let start = i;
        match word(&t, i).as_str() {
            "let" | "use" | "const" | "static" | "break" | "continue" | "return" => {
                i = until(&t, i, |x| is(x, ';')) + 1;
                out.extend(containers(&t[start..i.min(t.len())])?);
                out.extend(fill(";", &[], None));
            }
            "fn" => {
                i = until(&t, i, |x| brace(x).is_some()) + 1;
                out.extend(t[start..i.min(t.len())].iter().cloned());
            }
            "if" => loop {
                i = block(&t, i, &mut out, list)?;
                if word(&t, i) != "else" {
                    break;
                }
                out.extend([t[i].clone()]);
                i += 1;
                if word(&t, i) != "if" {
                    i = block(&t, i, &mut out, list)?;
                    break;
                }
            },
            "for" | "while" | "loop" | "unsafe" => i = block(&t, i, &mut out, list)?,
            "match" => i = block(&t, i, &mut out, arms)?,
            _ if is(&t[i], ';') => i += 1,
            _ if is(&t[i], '#') => {
                i = (i + 2).min(t.len());
                out.extend(t[start..i].iter().cloned());
            }
            _ if brace(&t[i]).is_some() => i = block(&t, i, &mut out, list)?,
            _ => {
                i = expression(&t, i);
                out.extend(fill("__parts.add(__0);", &[containers(&t[start..i])?], None));
            }
        }
    }
    Ok(out)
}

/// Copies `if x`, `for x in y` and the like, and what is in the braces behind it after `change`.
fn block(t: &[TokenTree], from: usize, out: &mut TokenStream, change: fn(TokenStream) -> Result<TokenStream>) -> Result<usize> {
    // Braces of a pattern are followed by what it is matched with: `if let Point { x } = p {`.
    let more = |i: usize| t.get(i + 1).is_some_and(|x| is(x, '=') || is(x, '|') || is(x, '.')) || word(t, i + 1) == "in";
    let mut at = from;
    while brace(t.get(at).ok_or((t[from.min(t.len() - 1)].span(), "expected `{ ... }` after this".to_string()))?).is_none() || more(at) {
        at += 1;
    }
    out.extend(containers(&t[from..at])?);
    let g = brace(&t[at]).unwrap();
    let mut new = Group::new(Delimiter::Brace, change(g.stream())?);
    new.set_span(g.span());
    out.extend([TokenTree::Group(new)]);
    Ok(at + 1)
}

/// `pattern => parts, ...`
fn arms(s: TokenStream) -> Result<TokenStream> {
    let t: Vec<TokenTree> = s.into_iter().collect();
    let (mut i, mut out) = (0, TokenStream::new());
    while i < t.len() {
        let start = i;
        while i + 1 < t.len() && !(is(&t[i], '=') && is(&t[i + 1], '>')) {
            i += 1;
        }
        i = (i + 2).min(t.len());
        out.extend(t[start..i].iter().cloned());
        let start = i;
        i = match t.get(i).and_then(brace) {
            Some(_) => i + 1,
            None => until(&t, i, |x| is(x, ',')),
        };
        out.extend(fill("{ __0 }", &[list(t[start..i].iter().cloned().collect())?], None));
        if t.get(i).is_some_and(|x| is(x, ',')) {
            i += 1;
        }
    }
    Ok(out)
}

/// Where the expression that begins at `i` ends.
fn expression(t: &[TokenTree], from: usize) -> usize {
    // Whether what came so far could be all.
    let mut complete = false;
    for i in from..t.len() {
        let name = word(t, i);
        match &t[i] {
            x if is(x, ';') => return i,
            TokenTree::Punct(p) => match p.as_char() {
                '#' if complete => return i,
                '?' => {}
                _ => complete = false,
            },
            TokenTree::Ident(_) if !complete && ["if", "match", "loop", "unsafe"].contains(&name.as_str()) => return until(t, i, |x| is(x, ';')),
            TokenTree::Ident(_) if complete && name != "as" => return i,
            TokenTree::Ident(_) => complete = !["as", "mut", "move", "ref", "dyn"].contains(&name.as_str()),
            TokenTree::Literal(_) if complete => return i,
            // `Leg { height: 1.0 }` belongs together, and so does `HStack(0.1) { ... }`.
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace && complete => {
                let named = matches!(&t[i - 1], TokenTree::Ident(_)) || i >= 2 && takes_parts(&word(t, i - 2));
                if !named {
                    return i;
                }
            }
            _ => complete = true,
        }
    }
    t.len()
}

/// Turns `HStack(0.1) { ... }` into `HStack(0.1, parts)`, everywhere in `t`.
fn containers(t: &[TokenTree]) -> Result<TokenStream> {
    let (mut i, mut out) = (0, TokenStream::new());
    while i < t.len() {
        let name = word(t, i);
        let method = METHODS.contains(&name.as_str());
        if takes_parts(&name) && method == (i > 0 && is(&t[i - 1], '.')) {
            let given = match t.get(i + 1) {
                Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => Some(g),
                _ => None,
            };
            let at = i + 1 + given.is_some() as usize;
            if let Some(g) = t.get(at).and_then(brace) {
                let default = CONTAINERS.iter().find(|c| c.0 == name).map_or("", |c| c.1);
                let mut inside = match given {
                    Some(g) if !g.stream().is_empty() => {
                        let mut s = containers(&g.stream().into_iter().collect::<Vec<_>>())?;
                        s.extend(fill(",", &[], None));
                        s
                    }
                    _ => fill(default, &[], None),
                };
                inside.extend(parts(g.stream())?);
                if method {
                    inside.extend(fill(".solid()", &[], None));
                }
                let mut arguments = Group::new(Delimiter::Parenthesis, inside);
                arguments.set_span(g.span());
                out.extend(if method { TokenStream::new() } else { fill("::dumb_engine::", &[], None) });
                out.extend([t[i].clone(), TokenTree::Group(arguments)]);
                i = at + 1;
                continue;
            }
        }
        out.extend([match &t[i] {
            TokenTree::Group(g) => {
                let mut new = Group::new(g.delimiter(), containers(&g.stream().into_iter().collect::<Vec<_>>())?);
                new.set_span(g.span());
                TokenTree::Group(new)
            }
            x => x.clone(),
        }]);
        i += 1;
    }
    Ok(out)
}

fn takes_parts(name: &str) -> bool {
    CONTAINERS.iter().any(|c| c.0 == name) || METHODS.contains(&name)
}

/// The word at `i`, or nothing.
fn word(t: &[TokenTree], i: usize) -> String {
    match t.get(i) {
        Some(TokenTree::Ident(w)) => w.to_string(),
        _ => String::new(),
    }
}

fn brace(x: &TokenTree) -> Option<&Group> {
    match x {
        TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => Some(g),
        _ => None,
    }
}

fn until(t: &[TokenTree], from: usize, end: impl Fn(&TokenTree) -> bool) -> usize {
    (from..t.len()).find(|i| end(&t[*i])).unwrap_or(t.len())
}
