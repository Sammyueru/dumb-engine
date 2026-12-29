//! `behavior!`: a component and the functions that run on it, written like a class.
//!
//! This has to be a procedural macro, because only those can make a `self` that the function bodies see.
//! It takes no syn or quote: the few things it has to recognise are simple, and games build faster without.

use proc_macro::{Delimiter, Group, Ident, Span, TokenStream, TokenTree};
use std::iter::Peekable;

type Tokens = Peekable<proc_macro::token_stream::IntoIter>;
type Result<T> = std::result::Result<T, (Span, String)>;

/// Function in a behavior, the `Hook` it becomes, and what it may be given.
const HOOKS: [(&str, &str, bool); 8] = [
    ("start", "Start", false),
    ("update", "Update", true),
    ("fixed_update", "FixedUpdate", true),
    ("late_update", "LateUpdate", true),
    ("collision_enter", "CollisionEnter", true),
    ("collision_exit", "CollisionExit", true),
    ("ui_click", "UiClick", false),
    ("ui_change", "UiChange", false),
];
/// Functions that become a query of their own, and their stage.
const FAST: [(&str, &str); 3] = [("update_fast", "Update"), ("fixed_update_fast", "FixedUpdate"), ("late_update_fast", "PostUpdate")];
/// What `This` has itself. The same names in a behavior would be hidden by them.
const TAKEN: [&str; 6] = ["world", "entity", "transform", "get", "get_mut", "despawn"];

/// Defines behaviors: components with functions that the engine calls for every entity that has one.
///
/// ```
/// use dumb_engine::*;
///
/// behavior! {
///     /// Turns around, in radians per second.
///     pub struct Spin { pub speed: f32 = 1.0 }
///
///     impl Spin {
///         fn update(delta: f32) {
///             self.transform.rotation = Quat::from_rotation_y(self.speed * delta) * self.transform.rotation;
///         }
///     }
/// }
/// dumb_engine::game!(Spin);
/// ```
/// The functions called by the engine are `start()`, `update(delta)`, `fixed_update(delta)`, `late_update(delta)`,
/// `collision_enter(other)`, `collision_exit(other)`, `ui_click()` and `ui_change()`. All are optional, and so are their
/// parameters. `delta` can be `f32` or `f64`. Others are yours, to call as `self.name()`. Every function has a `self`, which is a
/// `This`; you may write `&mut self` or leave it out.
///
/// `update_fast`, `fixed_update_fast` and `late_update_fast` get references instead of copies. Their parameters are
/// what a query can fetch, such as `&mut Transform`, and `f32` or `f64` for `delta`. Here `self` is only the component,
/// so there is no world, and they may run on several threads at once.
///
/// `struct Zombie requires Health, Collider { ... }` adds these to entities that do not have them, before `start` and
/// when it is added in the editor.
///
/// `body()` makes a mesh from the fields. It lists parts one after another, as [`solid!`] does.
///
/// A field without a default starts as `Default::default()`.
#[proc_macro]
pub fn behavior(input: TokenStream) -> TokenStream {
    or_error(expand(input))
}

/// The inside of a `body`, for ordinary functions: parts of a model one after another, as one `Solid`.
///
/// ```
/// use dumb_engine::*;
///
/// fn ladder(steps: i32) -> Solid {
///     solid! {
///         for x in [-0.25, 0.25] {
///             Cylinder(0.03, steps as f32 * 0.3).offset(x, 0.0, 0.0)
///         }
///         VStack(0.25) {
///             for _ in 0..steps { Cuboid(0.5, 0.05, 0.05) }
///         }
///     }
/// }
/// ```
#[proc_macro]
pub fn solid(input: TokenStream) -> TokenStream {
    or_error(parts(input).map(|p| fill("{ #[allow(unused_imports)] use ::dumb_engine::Part as _; __0 .solid() }", &[p], None)))
}

fn or_error(r: Result<TokenStream>) -> TokenStream {
    r.unwrap_or_else(|(span, message)| {
        let text = TokenStream::from(TokenTree::Literal(proc_macro::Literal::string(&message)));
        fill("::core::compile_error! { __0 }", &[text], Some(span))
    })
}

mod parts;
use parts::{list, parts};

struct Behavior {
    name: Ident,
    namespace: String,
    /// The struct, as `component!` wants it.
    component: TokenStream,
    /// `Behavior::REQUIRES`.
    requires: TokenStream,
    functions: Vec<Function>,
}

struct Function {
    name: Ident,
    /// The declaration for the trait, and the whole function.
    declaration: TokenStream,
    definition: TokenStream,
    has_parameter: bool,
    parameters: TokenStream,
}

fn expand(input: TokenStream) -> Result<TokenStream> {
    let mut t = input.into_iter().peekable();
    let (mut all, mut namespace) = (Vec::<Behavior>::new(), String::new());
    let mut impls = vec![];
    while t.peek().is_some() {
        let attributes = attributes(&mut t);
        let visibility = visibility(&mut t);
        let word = ident(&mut t, "`struct`, `impl` or `namespace`")?;
        match word.to_string().as_str() {
            "namespace" => {
                namespace.clear();
                while let Some(x) = t.next().filter(|x| !is(x, ';')) {
                    namespace += &x.to_string();
                }
            }
            "struct" => {
                let name = ident(&mut t, "a name")?;
                // `struct Name(Behavior) { ... }` says the same.
                t.next_if(|x| x.to_string() == "(Behavior)");
                let mut requires = TokenStream::new();
                if t.next_if(|x| x.to_string() == "requires").is_some() {
                    let mut list = TokenStream::new();
                    while let Some(x) = t.next_if(|x| !matches!(x, TokenTree::Group(_))) {
                        list.extend([x]);
                    }
                    for p in split(list) {
                        let span = p[0].span();
                        requires.extend(fill("|w| w.register_info(<__0 as ::dumb_engine::Component>::info()),", &[p.into_iter().collect()], Some(span)));
                    }
                    if requires.is_empty() {
                        return Err((name.span(), "expected components after `requires`".into()));
                    }
                }
                let fields = fields(group(&mut t, Delimiter::Brace, name.span())?.stream())?;
                let component = fill("__0 __1 struct __2 { __3 }", &[attributes, visibility, one(name.clone()), fields], None);
                all.push(Behavior { name, namespace: namespace.clone(), component, requires, functions: vec![] });
            }
            "impl" => {
                let name = ident(&mut t, "the name of a behavior")?;
                impls.push((group(&mut t, Delimiter::Brace, name.span())?, name));
            }
            _ => return Err((word.span(), "expected `struct`, `impl` or `namespace`".into())),
        }
    }
    for (body, name) in impls {
        let text = name.to_string();
        let Some(b) = all.iter_mut().find(|b| b.name.to_string() == text) else {
            return Err((name.span(), format!("`{name}` is not a behavior in this `behavior!`")));
        };
        functions(body.stream(), &mut b.functions)?;
    }
    Ok(all.into_iter().map(output).collect())
}

/// The hook for one of `FAST`: a query for its parameters.
fn fast(f: &Function, stage: &str, behavior: &Ident) -> TokenStream {
    let (mut types, mut names, mut arguments) = (TokenStream::new(), String::new(), String::new());
    for (i, p) in split(f.parameters.clone()).into_iter().enumerate() {
        let written: TokenStream = p.iter().skip_while(|x| !is(x, ':')).skip(1).cloned().collect();
        if i == 0 {
            // `self`, which the function has as `&self` or `&mut self`.
            let write = p.iter().any(|x| x.to_string() == "mut");
            types.extend(fill(if write { "&mut __0," } else { "&__0," }, &[one(behavior.clone())], None));
        } else if ["f32", "f64"].contains(&written.to_string().as_str()) {
            arguments += "x as _,";
            continue;
        } else {
            types.extend(fill("__0,", &[written], None));
        }
        names += &format!("a{i},");
        arguments += &format!("a{i},");
    }
    let code = format!(
        "::dumb_engine::Hook::Fast(::dumb_engine::Stage::{stage}, \"{}\", |w| ::dumb_engine::run_fast::<__0, (__1)>(w, |({names}), x| {{
            let _ = x;
            __0::__2({arguments});
        }})),",
        f.name
    );
    fill(&code, &[one(behavior.clone()), types, one(f.name.clone())], Some(f.name.span()))
}

/// Parameters, without the commas between them.
fn split(s: TokenStream) -> Vec<Vec<TokenTree>> {
    let (mut out, mut depth) = (vec![vec![]], 0);
    for x in s {
        depth += is(&x, '<') as i32 - is(&x, '>') as i32;
        if depth == 0 && is(&x, ',') { out.push(vec![]) } else { out.last_mut().unwrap().push(x) }
    }
    out.retain(|p| !p.is_empty());
    out
}

fn output(mut b: Behavior) -> TokenStream {
    let (mut hooks, mut unused, mut direct) = (TokenStream::new(), TokenStream::new(), TokenStream::new());
    // Handled first, since it is neither called on a `This` nor a query.
    let (mut model, mut requires) = (TokenStream::new(), b.requires);
    if let Some(i) = b.functions.iter().position(|f| f.name.to_string() == "body") {
        let f = b.functions.remove(i);
        model = f.definition;
        requires.extend(fill("|w| w.register_info(<::dumb_engine::MeshRenderer as ::dumb_engine::Component>::info()),", &[], None));
        hooks.extend(fill("::dumb_engine::Hook::Body(::dumb_engine::run_body::<__0>),", &[one(b.name.clone())], Some(f.name.span())));
    }
    let stage = |f: &Function| FAST.iter().find(|h| h.0 == f.name.to_string()).map(|h| h.1);
    for f in &b.functions {
        if let Some(stage) = stage(f) {
            hooks.extend(fast(f, stage, &b.name));
            direct.extend(f.definition.clone());
        }
    }
    for f in &b.functions {
        let name = f.name.to_string();
        if stage(f).is_some() {
            continue;
        }
        let Some((_, hook, parameter)) = HOOKS.iter().find(|h| h.0 == name) else {
            // Rust does not notice unused functions of this kind, such as a misspelled `update`. This one it does.
            if !b.functions.iter().any(|f| mentions(f.definition.clone(), &name)) {
                unused.extend(fill("fn __0() {}", &[one(f.name.clone())], Some(f.name.span())));
            }
            continue;
        };
        let given = match (parameter, f.has_parameter) {
            (true, true) if hook.starts_with("Collision") => ", x",
            // Whichever kind of float the function wants.
            (true, true) => ", x as _",
            _ => "",
        };
        let closure = if *parameter { "|me, x|" } else { "|me|" };
        let code = format!("::dumb_engine::Hook::{hook}({closure} {{ let _ = &x; Methods::__0(me{given}); }}),");
        let code = if *parameter { code } else { code.replace("let _ = &x;", "") };
        hooks.extend(fill(&code, &[one(f.name.clone())], Some(f.name.span())));
    }
    let (declarations, definitions): (TokenStream, TokenStream) = b.functions.into_iter().filter(|f| stage(f).is_none()).map(|f| (f.declaration, f.definition)).unzip();
    let methods = if declarations.is_empty() { "" } else { "trait Methods { __3 } impl Methods for ::dumb_engine::This<'_, __2> { __4 }" };
    let fast = if direct.is_empty() { "" } else { "impl __2 { __6 }" };
    let body = if model.is_empty() { "" } else { "impl ::dumb_engine::Model for __2 { __8 }" };
    let (in_namespace, inner) = match b.namespace.as_str() {
        "" => (String::new(), "namespace __2;".to_string()),
        n => (format!("namespace {n};"), format!("namespace {n}::__2;")),
    };
    // The inner block keeps `Started` out of sight of the functions.
    let code = format!(
        "::dumb_engine::component! {{ {in_namespace} __0 }}
        const _: () = {{
            {methods}
            {fast}
            {body}
            const _: () = {{
                __5
                ::dumb_engine::component! {{ {inner} transient pub struct Started {{}} }}
                impl ::dumb_engine::Behavior for __2 {{
                    type Started = Started;
                    const HOOKS: &'static [::dumb_engine::Hook<Self>] = &[__1];
                    const REQUIRES: &'static [fn(&mut ::dumb_engine::World) -> u16] = &[__7];
                }}
            }};
        }};"
    );
    fill(&code, &[b.component, hooks, one(b.name), declarations, definitions, unused, direct, requires, model], None)
}

/// Adds the defaults that were left out.
fn fields(s: TokenStream) -> Result<TokenStream> {
    let (mut t, mut out) = (s.into_iter().peekable(), TokenStream::new());
    while t.peek().is_some() {
        out.extend(attributes(&mut t));
        out.extend(visibility(&mut t));
        let name = ident(&mut t, "the name of a field")?;
        free(&name)?;
        let mut has_default = false;
        out.extend(one(name));
        while let Some(x) = t.next().filter(|x| !is(x, ',')) {
            has_default |= is(&x, '=');
            out.extend([x]);
        }
        out.extend(fill(if has_default { "," } else { "= ::core::default::Default::default()," }, &[], None));
    }
    Ok(out)
}

fn functions(s: TokenStream, out: &mut Vec<Function>) -> Result<()> {
    let mut t = s.into_iter().peekable();
    while t.peek().is_some() {
        let mut definition = attributes(&mut t);
        // Only this macro sees the functions, so how visible they are does not matter.
        visibility(&mut t);
        let mut declaration = TokenStream::new();
        loop {
            let word = ident(&mut t, "a function")?;
            let text = word.to_string();
            if !["fn", "unsafe", "async", "extern"].contains(&text.as_str()) {
                return Err((word.span(), "a behavior can only have functions; put other things outside".into()));
            }
            declaration.extend(one(word));
            if text == "fn" {
                break;
            }
        }
        let name = ident(&mut t, "the name of a function")?;
        free(&name)?;
        declaration.extend(one(name.clone()));
        // Generics, which can have parentheses of their own.
        let (mut depth, mut arrow) = (0, false);
        let parameters = loop {
            match t.next() {
                Some(TokenTree::Group(g)) if depth == 0 && g.delimiter() == Delimiter::Parenthesis => break g,
                Some(x) => {
                    depth += is(&x, '<') as i32 - (is(&x, '>') && !arrow) as i32;
                    arrow = is(&x, '-');
                    declaration.extend([x]);
                }
                None => return Err((name.span(), "expected parameters".into())),
            }
        };
        if name.to_string() == "body" {
            out.push(Function { definition: body(definition, &name, parameters, &mut t)?, name, declaration, has_parameter: false, parameters: TokenStream::new() });
            continue;
        }
        definition.extend(declaration.clone());
        let (declared, defined, has_parameter) = with_self(parameters.stream(), name.span());
        let all = defined.clone();
        for (to, stream) in [(&mut declaration, declared), (&mut definition, defined)] {
            let mut g = Group::new(Delimiter::Parenthesis, stream);
            g.set_span(parameters.span());
            to.extend([TokenTree::Group(g)]);
        }
        loop {
            match t.next() {
                Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
                    definition.extend([TokenTree::Group(g)]);
                    break;
                }
                Some(x) => {
                    declaration.extend([x.clone()]);
                    definition.extend([x]);
                }
                None => return Err((name.span(), "expected a body, `{ ... }`".into())),
            }
        }
        declaration.extend(fill(";", &[], None));
        out.push(Function { name, declaration, definition, has_parameter, parameters: all });
    }
    Ok(())
}

/// The function of `Model`.
fn body(attributes: TokenStream, name: &Ident, parameters: Group, t: &mut Tokens) -> Result<TokenStream> {
    if !["", "self", "& self", "&self"].contains(&parameters.stream().to_string().trim_end_matches(',')) {
        return Err((parameters.span(), "`body` gets nothing but `&self`: it may only depend on the fields".into()));
    }
    let g = match t.next() {
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => g,
        x => return Err((x.map_or(name.span(), |x| x.span()), "expected `{ ... }`; `body` does not name what it returns, it only lists parts".into())),
    };
    let me = fill("&self", &[], Some(name.span()));
    Ok(fill("__0 fn body(__1, __parts: &mut ::dumb_engine::Parts) { #[allow(unused_imports)] use ::dumb_engine::Part as _; __2 }", &[attributes, me, list(g.stream())?], None))
}

/// The parameters for the trait and for the function, with a `self` if there was none, and whether there are more.
fn with_self(s: TokenStream, span: Span) -> (TokenStream, TokenStream, bool) {
    let all: Vec<TokenTree> = s.into_iter().collect();
    let first = all.iter().position(|x| is(x, ',')).unwrap_or(all.len());
    let has_self = all[..first].iter().any(|x| x.to_string() == "self");
    let rest = if has_self { all.len() > first + 1 } else { !all.is_empty() };
    // The span makes it the same `self` as the one in the body.
    let mut defined = if has_self { TokenStream::new() } else { fill("&mut self,", &[], Some(span)) };
    let mut declared = defined.clone();
    for (i, x) in all.iter().enumerate() {
        // Declarations may not say `mut x: T`.
        if x.to_string() != "mut" || i > 0 && !is(&all[i - 1], ',') {
            declared.extend([x.clone()]);
        }
    }
    defined.extend(all);
    (declared, defined, rest)
}

// ---- small tools -------------------------------------------------------------------------------

fn is(t: &TokenTree, c: char) -> bool {
    matches!(t, TokenTree::Punct(p) if p.as_char() == c)
}

fn one(i: Ident) -> TokenStream {
    TokenTree::Ident(i).into()
}

fn free(name: &Ident) -> Result<()> {
    match TAKEN.contains(&name.to_string().as_str()) {
        true => Err((name.span(), format!("`self.{name}` belongs to the engine in a behavior; use another name"))),
        false => Ok(()),
    }
}

fn ident(t: &mut Tokens, what: &str) -> Result<Ident> {
    match t.next() {
        Some(TokenTree::Ident(i)) => Ok(i),
        x => Err((x.map_or_else(Span::call_site, |x| x.span()), format!("expected {what}"))),
    }
}

fn group(t: &mut Tokens, d: Delimiter, at: Span) -> Result<Group> {
    match t.next() {
        Some(TokenTree::Group(g)) if g.delimiter() == d => Ok(g),
        x => Err((x.map_or(at, |x| x.span()), "expected `{ ... }`".into())),
    }
}

/// Whether a body in `s` has the word `name`.
fn mentions(s: TokenStream, name: &str) -> bool {
    s.into_iter().any(|x| match x {
        TokenTree::Group(g) => g.stream().into_iter().any(|x| x.to_string() == name) || mentions(g.stream(), name),
        _ => false,
    })
}

/// Attributes and doc comments.
fn attributes(t: &mut Tokens) -> TokenStream {
    let mut out = TokenStream::new();
    while let Some(x) = t.next_if(|x| is(x, '#')) {
        out.extend([x]);
        out.extend(t.next());
    }
    out
}

/// `pub`, `pub(crate)` or nothing.
fn visibility(t: &mut Tokens) -> TokenStream {
    let mut out = TokenStream::new();
    if let Some(x) = t.next_if(|x| x.to_string() == "pub") {
        out.extend([x]);
        out.extend(t.next_if(|x| matches!(x, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis)));
    }
    out
}

/// Parses `code` and puts `with[n]` where it says `__n`. The span is for errors, and for whose `self` it is.
fn fill(code: &str, with: &[TokenStream], span: Option<Span>) -> TokenStream {
    fn go(s: TokenStream, with: &[TokenStream], span: Option<Span>) -> TokenStream {
        s.into_iter()
            .flat_map(|mut x| {
                if let Some(n) = x.to_string().strip_prefix("__").and_then(|n| n.parse::<usize>().ok()) {
                    return with[n].clone();
                }
                if let TokenTree::Group(g) = &x {
                    x = TokenTree::Group(Group::new(g.delimiter(), go(g.stream(), with, span)));
                }
                if let Some(s) = span {
                    x.set_span(s);
                }
                x.into()
            })
            .collect()
    }
    go(code.parse().expect("the macro's own code"), with, span)
}
