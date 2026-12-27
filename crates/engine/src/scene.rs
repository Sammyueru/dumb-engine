//! The scene text format: one line per component, only non-default fields, so files are small and
//! merge cleanly.
//!
//! ```text
//! dumbscene 1
//! @1
//! Name value="Player"
//! Transform position=0,1,0
//! @2
//! Parent entity=@1
//! @3
//! SceneInstance scene="scenes/tree.scene"
//! %4 Transform scale=2,2,2
//! %4%7 -Light
//! %5 -
//! ```
//!
//! Lines starting with `%` change the contents of the scene placed on that entity: here entity 4 of
//! `tree.scene` gets another scale (its other fields still follow the file), entity 7 of the scene that
//! is placed on its entity 4 loses its light, and entity 5 is deleted. References look inside the same
//! way: `target=@3%4`.
//!
//! Entity ids are kept from save to save, because other scenes may refer to them. New ones are random,
//! so that two people adding entities do not collide when their work is merged.

use crate::*;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    sync::Arc,
};

const HEADER: &str = "dumbscene 1";

/// Component lines that could not be applied: their type is not registered (a game library that failed
/// to build, say), or they concern something in a placed scene that is not there. They are kept and
/// written back on save, so opening a scene never destroys data.
#[derive(Default, Clone)]
pub struct UnknownComponents(pub HashMap<Entity, Vec<String>>);

/// Texts of the scenes that were placed, by path. `None` if a file could not be read. The editor
/// compares against these to know what was changed in an instance.
#[derive(Default, Clone)]
pub struct SceneTexts(pub Arc<HashMap<String, Option<Arc<str>>>>);

component! {
    /// On instances whose contents exist, with the scene they came from.
    transient pub struct SceneLoaded { pub scene: Str = Str::EMPTY }
    /// An entity's id in its scene file.
    transient pub struct SceneId { pub id: u32 = 0 }
}

fn rd<const N: usize>(b: &[u8]) -> [f32; N] {
    std::array::from_fn(|i| f32::from_ne_bytes(b[i * 4..i * 4 + 4].try_into().unwrap()))
}

/// Formats a field. `entity` writes references, such as `@3`; `None` drops them.
pub fn format_field(w: &World, kind: FieldKind, b: &[u8], entity: &dyn Fn(Entity) -> Option<String>) -> String {
    let u = || u32::from_ne_bytes(b[..4].try_into().unwrap());
    let floats = |v: &[f32]| v.iter().map(|f| f.to_string()).collect::<Vec<_>>().join(",");
    match kind {
        FieldKind::F32 => rd::<1>(b)[0].to_string(),
        FieldKind::I32 => (u() as i32).to_string(),
        FieldKind::U32 => u().to_string(),
        FieldKind::Bool => (b[0] != 0).to_string(),
        FieldKind::Vec2 => floats(&rd::<2>(b)),
        FieldKind::Vec3 => floats(&rd::<3>(b)),
        FieldKind::Vec4 | FieldKind::Quat | FieldKind::Color => floats(&rd::<4>(b)),
        FieldKind::Str | FieldKind::Asset => quote(w.str(Str(u()))),
        FieldKind::Entity => entity(read_entity(b)).unwrap_or_else(|| "none".into()),
        FieldKind::Enum(names) => names.get(u() as usize).map_or(u().to_string(), |n| n.to_string()),
    }
}

pub fn read_entity(b: &[u8]) -> Entity {
    let u = |i: usize| u32::from_ne_bytes(b[i..i + 4].try_into().unwrap());
    Entity { index: u(0), generation: u(4) }
}
pub fn write_entity(b: &mut [u8], e: Entity) {
    b[..4].copy_from_slice(&e.index.to_ne_bytes());
    b[4..8].copy_from_slice(&e.generation.to_ne_bytes());
}

/// Parses a field into `out`, which must be `kind.size()` long. `entity` resolves references.
pub fn parse_field(w: &mut World, kind: FieldKind, s: &str, out: &mut [u8], entity: &dyn Fn(&str) -> Option<Entity>) -> Result<(), String> {
    fn floats(s: &str, out: &mut [u8]) -> Result<(), String> {
        let v: Vec<f32> = s.split(',').map(|p| p.trim().parse()).collect::<Result<_, _>>().map_err(|e| format!("{s:?}: {e}"))?;
        if v.len() * 4 != out.len() {
            return Err(format!("{s:?}: expected {} numbers", out.len() / 4));
        }
        out.chunks_exact_mut(4).zip(v).for_each(|(o, f)| o.copy_from_slice(&f.to_ne_bytes()));
        Ok(())
    }
    let err = |e: &dyn std::fmt::Display| format!("{s:?}: {e}");
    match kind {
        FieldKind::I32 => out.copy_from_slice(&s.parse::<i32>().map_err(|e| err(&e))?.to_ne_bytes()),
        FieldKind::U32 => out.copy_from_slice(&s.parse::<u32>().map_err(|e| err(&e))?.to_ne_bytes()),
        FieldKind::Bool => out[0] = s.parse::<bool>().map_err(|e| err(&e))? as u8,
        FieldKind::Str | FieldKind::Asset => {
            let id = w.intern(&unquote(s).ok_or_else(|| err(&"expected a quoted string"))?);
            out.copy_from_slice(&id.0.to_ne_bytes())
        }
        FieldKind::Entity if s == "none" => write_entity(out, Entity::NONE),
        FieldKind::Entity => write_entity(out, entity(s).unwrap_or(Entity::NONE)),
        FieldKind::Enum(names) => {
            let i = names.iter().position(|n| *n == s).ok_or_else(|| err(&format!("expected one of {names:?}")))?;
            out.copy_from_slice(&(i as u32).to_ne_bytes())
        }
        _ => floats(s, out)?,
    }
    Ok(())
}

pub fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}
pub fn unquote(s: &str) -> Option<String> {
    let mut it = s.strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut o = String::new();
    while let Some(c) = it.next() {
        o.push(match c {
            '\\' => match it.next()? {
                'n' => '\n',
                'r' => '\r',
                c => c,
            },
            c => c,
        });
    }
    Some(o)
}

/// Splits on spaces outside quotes.
pub fn tokens(line: &str) -> Vec<&str> {
    let (mut out, mut start, mut quoted, mut esc) = (vec![], None, false, false);
    for (i, c) in line.char_indices() {
        match c {
            _ if esc => esc = false,
            '\\' if quoted => esc = true,
            '"' => {
                quoted = !quoted;
                start = start.or(Some(i));
            }
            c if c.is_whitespace() && !quoted => {
                if let Some(s) = start.take() {
                    out.push(&line[s..i])
                }
            }
            _ => start = start.or(Some(i)),
        }
    }
    if let Some(s) = start {
        out.push(&line[s..])
    }
    out
}

// ---- where entities are ------------------------------------------------------------------------

/// Follows a generated entity up to an entity that `anchor` accepts. The path holds the entity's id in
/// each scene on the way, outermost first; it is empty if `e` itself is accepted.
fn locate(w: &World, mut e: Entity, anchor: &dyn Fn(Entity) -> bool) -> Option<(Entity, Vec<u32>)> {
    let mut path = vec![];
    while !anchor(e) {
        let g = w.get::<Generated>(e)?;
        path.push(g.source);
        e = g.instance;
    }
    path.reverse();
    Some((e, path))
}

/// The placed scene an entity of the open scene belongs to, and the entity's path in it.
pub fn instance_of(w: &World, e: Entity) -> Option<(Entity, Vec<u32>)> {
    locate(w, e, &|e| w.contains(e) && !w.has::<Generated>(e)).filter(|(_, p)| !p.is_empty())
}

fn show_path(path: &[u32]) -> String {
    path.iter().map(|i| format!("%{i}")).collect()
}
fn parse_path(s: &str) -> Option<Vec<u32>> {
    s.strip_prefix('%')?.split('%').map(|p| p.parse().ok()).collect()
}

/// Contents of instances by (instance, id in its scene).
type Contents = HashMap<(Entity, u32), Entity>;
fn contents(w: &World) -> Contents {
    w.query::<(Entity, &Generated)>().iter().map(|(e, g)| ((g.instance, g.source), e)).collect()
}
fn follow(c: &Contents, from: Entity, path: &[u32]) -> Option<Entity> {
    path.iter().try_fold(from, |e, id| c.get(&(e, *id)).copied())
}

// ---- saving ------------------------------------------------------------------------------------

type ShowEntity<'a> = &'a dyn Fn(Entity) -> Option<String>;

/// ` name=value` for the fields of `e` that differ from `base` (given as text per field).
fn write_fields(out: &mut String, w: &World, e: Entity, c: u16, show: ShowEntity, base: &dyn Fn(&FieldInfo) -> Option<String>) {
    let b = w.get_raw(e, c).unwrap();
    for f in w.info(c).fields {
        let v = format_field(w, f.kind, &b[f.offset..f.offset + f.kind.size()], show);
        if base(f).is_none_or(|b| b != v) {
            let _ = write!(out, " {}={v}", f.name);
        }
    }
}
fn default_text(w: &World, c: u16, f: &FieldInfo) -> String {
    format_field(w, f.kind, &w.info(c).default[f.offset..f.offset + f.kind.size()], &|_| None)
}

/// Writes entities (all saveable ones, or just `only`) as text.
pub fn save_scene(w: &World, only: Option<&[Entity]>) -> String {
    let mut list = only.map_or_else(|| w.entities(), <[_]>::to_vec);
    let all: HashSet<Entity> = list.iter().copied().collect();
    // Contents of placed scenes are written as changes to them, unless only the contents were asked for.
    list.retain(|&e| w.contains(e) && !(w.has::<Generated>(e) && (only.is_none() || locate(w, e, &|a| a != e && all.contains(&a)).is_some())));
    let mut used = HashSet::new();
    let mut ids: HashMap<Entity, u32> = HashMap::new();
    for &e in &list {
        if let Some(i) = w.get::<SceneId>(e).filter(|i| i.id != 0 && used.insert(i.id)) {
            ids.insert(e, i.id);
        }
    }
    let mut next = 1;
    for &e in &list {
        ids.entry(e).or_insert_with(|| {
            while !used.insert(next) {
                next += 1;
            }
            next
        });
    }
    let show = |e: Entity| locate(w, e, &|e| ids.contains_key(&e)).map(|(a, p)| format!("@{}{}", ids[&a], show_path(&p)));
    let mut baselines = Baselines::default();
    let mut out = format!("{HEADER}\n");
    for &e in &list {
        let _ = writeln!(out, "@{}", ids[&e]);
        for c in w.components_of(e) {
            let info = w.info(c);
            if !info.transient {
                out.push_str(info.name);
                write_fields(&mut out, w, e, c, &show, &|f| Some(default_text(w, c, f)));
                out.push('\n');
            }
        }
        for l in overrides(w, e, &show, &mut baselines) {
            out.push_str(&l);
            out.push('\n');
        }
        for l in w.resource::<UnknownComponents>().and_then(|u| u.0.get(&e)).into_iter().flatten() {
            // Turn handles (see `hold`) back into scene ids.
            let _ = writeln!(out, "{}", map_refs(l, |r| match held(r).and_then(|(e, p)| Some(show(e)? + &show_path(&p))) {
                Some(s) => s,
                None => "none".into(),
            }));
        }
    }
    out
}

/// Rewrites the entity references of a component line.
fn map_refs(l: &str, f: impl Fn(&str) -> String) -> String {
    let toks: Vec<String> = tokens(l)
        .iter()
        .map(|t| match t.split_once('=') {
            Some((k, v)) if v.starts_with('@') => format!("{k}={}", f(v)),
            _ => t.to_string(),
        })
        .collect();
    toks.join(" ")
}
/// A reference that survives until it can be resolved: `@!bits%path`.
fn hold(e: Entity, path: &str) -> String {
    format!("@!{}{path}", e.to_bits())
}
fn held(r: &str) -> Option<(Entity, Vec<u32>)> {
    let r = r.strip_prefix("@!")?;
    let (bits, path) = r.split_at(r.find('%').unwrap_or(r.len()));
    let path = if path.is_empty() { vec![] } else { parse_path(path)? };
    Some((Entity::from_bits(bits.parse().ok()?), path))
}

/// A scene as its file has it, in a world of its own, to compare instances with.
pub struct Baseline {
    pub world: World,
    pub root: Entity,
    contents: Contents,
}
impl Baseline {
    pub fn new(w: &World, scene: &str) -> Option<Baseline> {
        w.resource::<SceneTexts>()?.0.get(scene)?.as_ref()?;
        let mut b = World::with_pool(w.pool.clone());
        (0..w.component_count()).for_each(|i| _ = b.register_info(w.info(i).clone()));
        b.insert_resource(w.resource::<SceneTexts>().cloned().unwrap());
        if let Some(a) = w.resource::<AssetSource>() {
            b.insert_resource(a.clone());
        }
        b.insert_resource(Quiet);
        let scene = b.asset(scene);
        let root = b.spawn((SceneInstance { scene }, Transform::default()));
        instantiate_scenes(&mut b);
        Some(Baseline { contents: contents(&b), world: b, root })
    }
    pub fn get(&self, path: &[u32]) -> Option<Entity> {
        follow(&self.contents, self.root, path)
    }
    fn show(&self, e: Entity) -> Option<String> {
        locate(&self.world, e, &|a| a == self.root).map(|(_, p)| format!("%{}", show_path(&p)))
    }
}
/// Baselines made so far.
#[derive(Default)]
pub struct Baselines(HashMap<Str, Option<Baseline>>);
impl Baselines {
    pub fn get(&mut self, w: &World, scene: Str) -> Option<&Baseline> {
        self.0.entry(scene).or_insert_with(|| Baseline::new(w, w.str(scene))).as_ref()
    }
}

/// Formats references for comparing with a baseline: relative within the instance.
fn relative<'a>(w: &'a World, instance: Entity, show: ShowEntity<'a>) -> impl Fn(Entity) -> Option<String> + 'a {
    move |e| match locate(w, e, &|a| a == instance) {
        Some((_, p)) => Some(format!("%{}", show_path(&p))),
        None => show(e),
    }
}

/// The names of the fields of a component in a placed scene that differ from the scene's file. `None`
/// if the whole component was added.
pub fn overridden(w: &World, base: &Baseline, e: Entity, c: u16) -> Option<Vec<&'static str>> {
    let (root, path) = instance_of(w, e)?;
    let old = base.get(&path)?;
    let bytes = base.world.get_raw(old, base.world.id_by_name(w.info(c).name)?)?;
    let show = relative(w, root, &|e| Some(hold(e, "")));
    let now = w.get_raw(e, c)?;
    let differs = |f: &&FieldInfo| {
        let r = f.offset..f.offset + f.kind.size();
        format_field(w, f.kind, &now[r.clone()], &show) != format_field(&base.world, f.kind, &bytes[r], &|e| base.show(e))
    };
    Some(w.info(c).fields.iter().filter(differs).map(|f| f.name).collect())
}

/// Sets a component in a placed scene back to what the scene's file says.
pub fn revert(w: &mut World, base: &Baseline, e: Entity, c: u16) {
    let Some((root, path)) = instance_of(w, e) else { return };
    let info = w.info(c).clone();
    let old = base.get(&path).and_then(|o| base.world.get_raw(o, base.world.id_by_name(info.name)?));
    let Some(old) = old else {
        w.remove_id(e, c);
        return;
    };
    let (mut new, inside) = (old.to_vec(), contents(w));
    for f in info.fields {
        let r = f.offset..f.offset + f.kind.size();
        // Strings and entities mean something else in the other world.
        let s = format_field(&base.world, f.kind, &old[r.clone()], &|e| base.show(e));
        let _ = parse_field(w, f.kind, &s, &mut new[r], &|s| match s {
            "%" => Some(root),
            s => follow(&inside, root, &parse_path(&s[1..])?),
        });
    }
    w.insert_raw(e, c, &new);
}

/// What was changed in the scene placed on `e`, as `%` lines.
fn overrides(w: &World, e: Entity, show: ShowEntity, baselines: &mut Baselines) -> Vec<String> {
    let mut out = vec![];
    let Some(loaded) = w.get::<SceneLoaded>(e) else { return out };
    let Some(base) = baselines.get(w, loaded.scene) else { return out };
    let rel = relative(w, e, show);
    let mut now: Vec<(Vec<u32>, Entity)> =
        w.query::<(Entity, &Generated)>().iter().filter_map(|(g, _)| Some((locate(w, g, &|a| a == e)?.1, g))).collect();
    now.sort();
    let present: HashSet<&Vec<u32>> = now.iter().map(|n| &n.0).collect();
    for (path, g) in &now {
        let Some(old) = base.get(path) else { continue };
        let old_ids: HashMap<&str, u16> = base.world.components_of(old).into_iter().map(|c| (base.world.info(c).name, c)).collect();
        let ids = w.components_of(*g);
        for &c in ids.iter().filter(|c| !w.info(**c).transient) {
            let info = w.info(c);
            let mut line = format!("{} {}", show_path(path), info.name);
            let bare = line.len();
            match old_ids.get(info.name) {
                Some(&oc) => {
                    let b = base.world.get_raw(old, oc).unwrap();
                    let mut changed = String::new();
                    // Compare relatively, but write references so that they can be read back.
                    let old_text = |f: &FieldInfo| format_field(&base.world, f.kind, &b[f.offset..f.offset + f.kind.size()], &|e| base.show(e));
                    write_fields(&mut changed, w, *g, c, &rel, &|f| Some(old_text(f)));
                    let names: HashSet<&str> = tokens(&changed).iter().filter_map(|t| Some(t.split_once('=')?.0)).collect();
                    write_fields(&mut line, w, *g, c, show, &|f| (!names.contains(f.name)).then(|| {
                        let b = w.get_raw(*g, c).unwrap();
                        format_field(w, f.kind, &b[f.offset..f.offset + f.kind.size()], show)
                    }));
                    if line.len() > bare {
                        out.push(line);
                    }
                }
                None => {
                    write_fields(&mut line, w, *g, c, show, &|f| Some(default_text(w, c, f)));
                    out.push(line);
                }
            }
        }
        let mut old_ids: Vec<_> = old_ids.into_iter().collect();
        old_ids.sort();
        for (n, oc) in old_ids {
            if !base.world.info(oc).transient && !ids.iter().any(|c| w.info(*c).name == n) {
                out.push(format!("{} -{n}", show_path(path)));
            }
        }
    }
    // Last, so that children that moved elsewhere are out of the way by then.
    let mut gone: Vec<Vec<u32>> = base.world.query::<Entity>().with::<Generated>().iter().filter_map(|o| Some(locate(&base.world, o, &|a| a == base.root)?.1)).collect();
    gone.retain(|p| !present.contains(p));
    gone.sort();
    out.extend(gone.iter().filter(|p| p.len() < 2 || present.contains(&p[..p.len() - 1].to_vec())).map(|p| format!("{} -", show_path(p))));
    out
}

// ---- loading -----------------------------------------------------------------------------------

/// Adds a scene's entities to the world. Problems in single lines are reported and skipped. Scenes
/// placed in it appear with the next [`instantiate_scenes`].
pub fn load_scene(w: &mut World, text: &str) -> Result<(Vec<Entity>, Vec<String>), String> {
    let (list, warnings) = load(w, text)?;
    let mut used: HashSet<u32> = w.query::<&SceneId>().iter().map(|i| i.id).collect();
    for &(e, id) in &list {
        // Something pasted next to its original gets a new id when saving.
        if used.insert(id) {
            w.insert(e, SceneId { id });
        }
    }
    Ok((list.into_iter().map(|(e, _)| e).collect(), warnings))
}

fn load(w: &mut World, text: &str) -> Result<(Vec<(Entity, u32)>, Vec<String>), String> {
    let mut lines = text.lines().enumerate();
    match lines.next() {
        Some((_, l)) if l.trim() == HEADER => {}
        Some((_, l)) if l.starts_with("dumbscene") => return Err(format!("unsupported scene version {l:?}")),
        _ => return Err("not a scene file".into()),
    }
    // Entities first: references may point forwards.
    let mut map = HashMap::new();
    for (n, l) in lines.clone() {
        if let Some(id) = l.trim().strip_prefix('@') {
            let id: u32 = id.parse().map_err(|_| format!("line {}: bad entity id", n + 1))?;
            if map.insert(id, Entity::NONE).is_some() {
                return Err(format!("line {}: duplicate entity @{id}", n + 1));
            }
        }
    }
    let mut order = Vec::with_capacity(map.len());
    let mut warnings = vec![];
    for l in text.lines() {
        if let Some(id) = l.trim().strip_prefix('@') {
            let (id, e) = (id.parse().unwrap(), w.spawn(()));
            map.insert(id, e);
            order.push((e, id));
        }
    }
    let find = |r: &str| -> Option<Entity> { map.get(&r.strip_prefix('@')?.parse::<u32>().ok()?).copied() };
    let keep = |r: &str| {
        let (id, path) = r.split_at(r.find('%').unwrap_or(r.len()));
        find(id).map_or("none".to_string(), |e| hold(e, path))
    };
    let mut cur = None;
    for (n, l) in lines {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if l.starts_with('@') {
            cur = find(l);
            continue;
        }
        let Some(e) = cur else { return Err(format!("line {}: component before any entity", n + 1)) };
        let toks = tokens(l);
        // What concerns the insides of placed scenes has to wait until they are there.
        let deep = |t: &&str| t.split_once("=@").is_some_and(|(k, r)| !k.contains('"') && r.contains('%'));
        let mut later = vec![];
        if l.starts_with('%') {
            later.push(map_refs(l, keep));
        } else {
            later.extend(toks.iter().filter(|t| deep(t)).map(|t| map_refs(&format!("{} {t}", toks[0]), keep)));
            let now: Vec<&str> = toks.iter().filter(|t| !deep(t)).copied().collect();
            if let Err((m, unknown)) = apply(w, e, &now, &find) {
                warnings.push(format!("line {}: {m}", n + 1));
                if unknown {
                    later.insert(0, map_refs(&now.join(" "), keep));
                }
            }
        }
        if !later.is_empty() {
            w.resource_or_default::<UnknownComponents>().0.entry(e).or_default().extend(later);
        }
    }
    Ok((order, warnings))
}

/// Adds the component of a line to an entity, or changes just the given fields if it has it already.
/// Errors tell whether the component's type is unknown.
fn apply(w: &mut World, e: Entity, toks: &[&str], ent: &dyn Fn(&str) -> Option<Entity>) -> Result<(), (String, bool)> {
    let name = toks.first().copied().unwrap_or("");
    let (name, remove) = name.strip_prefix('-').map_or((name, false), |n| (n, true));
    let Some(id) = w.id_by_name(name) else {
        return Err((format!("unknown component {name} (kept as is)"), true));
    };
    if remove {
        w.remove_id(e, id);
        return Ok(());
    }
    let info = w.info(id).clone();
    let mut bytes = w.get_raw(e, id).unwrap_or(&info.default).to_vec();
    let mut problem = None;
    for t in &toks[1..] {
        let r = t.split_once('=').ok_or_else(|| format!("{t:?}: expected name=value")).and_then(|(k, v)| {
            let f = info.field(k).ok_or_else(|| format!("{} has no field {k:?}", info.name))?;
            parse_field(w, f.kind, v, &mut bytes[f.offset..f.offset + f.kind.size()], ent)
        });
        problem = r.err().or(problem);
    }
    w.insert_raw(e, id, &bytes);
    problem.map_or(Ok(()), |p| Err((p, false)))
}

/// Retries [`UnknownComponents`], after new types were registered by a (re)loaded module or placed
/// scenes were loaded.
pub fn resolve_unknown(w: &mut World) {
    let Some(u) = w.resource_mut::<UnknownComponents>().map(std::mem::take).filter(|u| !u.0.is_empty()) else { return };
    let mut inside = contents(w);
    // What a scene says about itself comes first, then what the scenes around it change, outermost last.
    let mut todo: Vec<(Entity, String)> = u.0.into_iter().flat_map(|(e, l)| l.into_iter().map(move |l| (e, l))).collect();
    todo.sort_by_cached_key(|(e, l)| {
        let depth = locate(w, *e, &|e| !w.has::<Generated>(e)).map_or(0, |(_, p)| p.len());
        (l.starts_with('%'), std::cmp::Reverse(depth), *e)
    });
    let mut kept = UnknownComponents::default();
    for (at, l) in todo {
        let toks = tokens(&l);
        let (target, toks) = match parse_path(toks.first().unwrap_or(&"")) {
            Some(p) => (follow(&inside, at, &p), &toks[1..]),
            None => (Some(at), &toks[..]),
        };
        // An entity that is only gone for now (deleted, which can be undone) keeps its lines too.
        let resolved = |r: &str| held(r).and_then(|(e, p)| follow(&inside, e, &p));
        let ready = toks.iter().filter_map(|t| t.split_once('=')).filter(|(_, v)| v.starts_with("@!")).all(|(_, v)| resolved(v).is_some());
        let done = match target.filter(|t| ready && w.contains(*t)) {
            Some(t) if toks == ["-"] => {
                w.despawn_tree(t);
                inside.retain(|_, e| w.contains(*e));
                true
            }
            Some(t) => !matches!(apply(w, t, toks, &resolved), Err((_, true))),
            None => false,
        };
        if !done {
            kept.0.entry(at).or_default().push(l);
        }
    }
    w.insert_resource(kept);
}

/// Set by whoever tells the user about [`UnknownComponents`] themselves, once all code is loaded.
pub struct ReportsUnknown;

/// Set on worlds that must not log.
struct Quiet;
fn report(w: &mut World, l: Level, m: String) {
    if w.resource::<Quiet>().is_none() {
        w.log(l, m);
    }
}

/// The text of a scene, read once.
fn scene_text(w: &mut World, path: &str) -> Option<Arc<str>> {
    if let Some(t) = w.resource_or_default::<SceneTexts>().0.get(path) {
        return t.clone();
    }
    let t: Option<Arc<str>> = w.read_asset(path).and_then(|b| String::from_utf8(b).ok()).map(Into::into);
    Arc::make_mut(&mut w.resource_or_default::<SceneTexts>().0).insert(path.into(), t.clone());
    t
}

/// Brings the contents of every [`SceneInstance`] in line with its scene, nested ones too.
pub fn instantiate_scenes(w: &mut World) {
    for _depth in 0..32 {
        let todo: Vec<(Entity, Str)> = w
            .query::<(Entity, &SceneInstance)>()
            .iter()
            .filter(|(e, s)| w.get::<SceneLoaded>(*e).map_or(Str::EMPTY, |l| l.scene) != s.scene.0)
            .map(|(e, s)| (e, s.scene.0))
            .collect();
        if todo.is_empty() {
            return;
        }
        for (e, scene) in todo {
            if w.has::<SceneLoaded>(e) {
                remove_contents(w, e);
            }
            w.insert(e, SceneLoaded { scene });
            if scene == Str::EMPTY {
                continue;
            }
            let path = w.str(scene).to_string();
            let mut up = w.get::<Generated>(e).map(|g| g.instance);
            while let Some(p) = up {
                if w.get::<SceneInstance>(p).is_some_and(|s| s.scene.0 == scene) {
                    break;
                }
                up = w.get::<Generated>(p).map(|g| g.instance);
            }
            if up.is_some() {
                report(w, Level::Error, format!("{path} contains itself; the inner one stays empty"));
                continue;
            }
            match scene_text(w, &path).ok_or("cannot read file".to_string()).and_then(|t| load(w, &t)) {
                Ok((es, warnings)) => {
                    for (c, source) in es {
                        w.insert(c, Generated { source, instance: e });
                        if !w.has::<Parent>(c) {
                            w.insert(c, Parent { entity: e });
                        }
                    }
                    let known = w.resource::<ReportsUnknown>().is_some();
                    warnings.into_iter().filter(|m| !known || !m.contains("unknown component")).for_each(|m| report(w, Level::Warn, format!("{path}: {m}")));
                }
                Err(m) => report(w, Level::Error, format!("{path}: {m}")),
            }
        }
        resolve_unknown(w);
    }
    report(w, Level::Error, "scenes are nested too deeply".into());
}

fn remove_contents(w: &mut World, instance: Entity) {
    let own: Vec<Entity> = w.query::<(Entity, &Generated)>().iter().filter(|(_, g)| g.instance == instance).map(|(e, _)| e).collect();
    for e in own {
        remove_contents(w, e);
        w.despawn(e);
    }
}

/// Creates all placed scenes again from `texts`, keeping what was changed in them. `texts` starts out
/// as what they were made from; `None` entries and missing ones are read again.
pub fn refresh_instances(w: &mut World, texts: SceneTexts) {
    let show = |e: Entity| locate(w, e, &|e| w.contains(e) && !w.has::<Generated>(e)).map(|(a, p)| hold(a, &show_path(&p)));
    let mut lines: Vec<(Entity, String)> = vec![];
    let mut baselines = Baselines::default();
    for e in w.query::<Entity>().without::<Generated>().iter() {
        lines.extend(overrides(w, e, &show, &mut baselines).into_iter().map(|l| (e, l)));
        // References into placed scenes would point at the old contents.
        for c in w.components_of(e) {
            let info = w.info(c);
            for f in info.fields.iter().filter(|f| f.kind == FieldKind::Entity) {
                let to = read_entity(&w.get_raw(e, c).unwrap()[f.offset..]);
                if w.has::<Generated>(to) && !info.transient {
                    lines.push((e, format!("{} {}={}", info.name, f.name, show(to).unwrap_or("none".into()))));
                }
            }
        }
    }
    let all: Vec<Entity> = w.query::<Entity>().with::<Generated>().iter().collect();
    let unknown = w.resource_or_default::<UnknownComponents>();
    all.iter().for_each(|e| _ = unknown.0.remove(e));
    lines.into_iter().for_each(|(e, l)| unknown.0.entry(e).or_default().push(l));
    all.into_iter().for_each(|e| _ = w.despawn(e));
    let loaded: Vec<Entity> = w.query::<Entity>().with::<SceneLoaded>().iter().collect();
    loaded.into_iter().for_each(|e| _ = w.remove::<SceneLoaded>(e));
    w.insert_resource(texts);
    instantiate_scenes(w);
}

/// Turns a placed scene into ordinary entities of the scene around it.
pub fn make_local(w: &mut World, instance: Entity) {
    let own: Vec<Entity> = w.query::<(Entity, &Generated)>().iter().filter(|(_, g)| g.instance == instance).map(|(e, _)| e).collect();
    let outer = w.get::<Generated>(instance).copied();
    if outer.is_none() {
        own.into_iter().for_each(|e| _ = w.remove::<Generated>(e));
        w.remove::<SceneInstance>(instance);
        w.remove::<SceneLoaded>(instance);
    }
}

/// Gives every entity of the open scene the id it keeps from now on.
pub fn assign_scene_ids(w: &mut World) {
    let new: Vec<Entity> = w.query::<Entity>().without::<SceneId>().without::<Generated>().iter().collect();
    if new.is_empty() {
        return;
    }
    let mut used: HashSet<u32> = w.query::<&SceneId>().iter().map(|i| i.id).collect();
    for e in new {
        // Random per process and call; see the module's documentation.
        let random = std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), e);
        let mut id = (random % 100_000_000) as u32;
        while id == 0 || !used.insert(id) {
            id += 1;
        }
        w.insert(e, SceneId { id });
    }
}

/// Whether the scene at `path` is `other` or contains it, at any depth.
pub fn scene_contains(w: &mut World, path: &str, other: &str) -> bool {
    let (mut todo, mut seen) = (vec![path.to_string()], HashSet::new());
    while let Some(p) = todo.pop() {
        if p == other {
            return true;
        }
        if seen.insert(p.clone())
            && let Some(t) = scene_text(w, &p)
        {
            let scenes = t.lines().filter(|l| l.contains("SceneInstance")).flat_map(tokens);
            todo.extend(scenes.filter_map(|t| unquote(t.strip_prefix("scene=")?)));
        }
    }
    false
}

/// The path of the scene that was loaded last, and one to load next.
#[derive(Default, Clone, Debug)]
pub struct CurrentScene {
    pub path: String,
    pub next: Option<String>,
}

/// Replaces everything in the world with a scene. Games call [`SceneExt::change_scene`] instead, which
/// waits until no system is in the middle of something.
pub fn replace_scene(w: &mut World, path: &str) {
    let text = w.read_asset(path).and_then(|b| String::from_utf8(b).ok());
    let Some(text) = text else { return w.log(Level::Error, format!("{path}: cannot read file")) };
    w.clear();
    w.insert_resource(UnknownComponents::default());
    match load_scene(w, &text) {
        Ok((_, warnings)) => warnings.into_iter().for_each(|m| w.log(Level::Warn, format!("{path}: {m}"))),
        Err(e) => w.log(Level::Error, format!("{path}: {e}")),
    }
    instantiate_scenes(w);
    *w.resource_or_default::<CurrentScene>() = CurrentScene { path: path.into(), next: None };
}

pub(crate) fn change_scenes(w: &mut World) {
    if let Some(p) = w.resource_mut::<CurrentScene>().and_then(|c| c.next.take()) {
        replace_scene(w, &p);
    }
}

pub trait SceneExt {
    /// Leaves this scene for another one, at the start of the next frame. In a network game the host
    /// does this, and the others follow.
    fn change_scene(&mut self, path: &str);
    /// Places a scene in the world. Its contents become children of the returned entity.
    fn instantiate(&mut self, scene: &str, at: Transform) -> Entity;
}
impl SceneExt for World {
    fn change_scene(&mut self, path: &str) {
        self.resource_or_default::<CurrentScene>().next = Some(path.into());
    }
    fn instantiate(&mut self, scene: &str, at: Transform) -> Entity {
        let scene = self.asset(scene);
        let e = self.spawn((at, SceneInstance { scene }));
        instantiate_scenes(self);
        e
    }
}
