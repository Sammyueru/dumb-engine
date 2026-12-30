//! Models described by circuits: the event `event.body`, and the chips for it.
//!
//! A body runs in every frame, also while editing. That is quick compared to making a mesh, which only happens when
//! the description differs from the last one. So a model can depend on anything that a circuit can read, and nothing
//! has to keep track of it.

use crate::{compile::Program, library::*, *};
use dumb_engine::{PinType as T, Value as V};

/// More parts than this are a mistake.
const MAX_PARTS: u32 = 1_000_000;

/// While a body runs: what chips made, with how many parts it has, and what was added to each group that is open.
struct Workshop {
    made: Vec<(Solid, u32)>,
    open: Vec<Vec<(Solid, u32)>>,
    parts: u32,
}
impl Workshop {
    fn get(&self, v: V) -> Option<&(Solid, u32)> {
        if let V::Solid(i) = v { self.made.get(i as usize) } else { None }
    }
    fn put(&mut self, s: Solid, parts: u32) -> V {
        self.parts = self.parts.saturating_add(parts);
        if self.parts > MAX_PARTS {
            return V::Solid(NO_SOLID);
        }
        self.made.push((s, parts));
        V::Solid(self.made.len() as u32 - 1)
    }
}
fn join(parts: Vec<(Solid, u32)>) -> (Solid, u32) {
    let n = parts.iter().map(|p| p.1).sum();
    (Solid::Group(parts.into_iter().map(|p| p.0).collect()), n)
}

pub(crate) fn begin() -> ChipFn {
    Arc::new(|c, _, _| {
        if let Some(s) = c.world.resource_mut::<Workshop>() {
            s.open.push(vec![]);
        }
    })
}
/// What the `body` of this adds becomes one part.
pub(crate) fn group() -> Chip {
    let pin = |name: &str, ty| Pin { name: name.into(), ty, default: V::zero(ty) };
    let run: ChipFn = Arc::new(|c, _, o| {
        o[0] = V::Solid(NO_SOLID);
        if let Some(w) = c.world.resource_mut::<Workshop>()
            && w.open.len() > 1
        {
            let (s, n) = join(w.open.pop().unwrap());
            o[0] = w.put(s, n);
        }
    });
    let outputs = vec![pin("body", T::Exec), pin("then", T::Exec), pin("solid", T::Solid)];
    Chip { def: ChipDef { id: "model.group".into(), inputs: vec![pin("run", T::Exec)], outputs, run }, special: Special::Collect }
}

pub(crate) fn chips() -> Vec<ChipDef> {
    const NONE: V = V::Solid(NO_SOLID);
    const F0: V = V::Float(0.0);
    const F1: V = V::Float(1.0);
    const HALF: V = V::Float(0.5);
    const V0: V = V::Vec3(Vec3::ZERO);
    const V1: V = V::Vec3(Vec3::ONE);
    let out = [("out", T::Solid)];
    let shape = |id: &str, inputs: &[(&str, V)], f: fn(&[V]) -> Solid| {
        ChipDef::pure(id, inputs, &out, move |c, i, o| o[0] = c.world.resource_mut::<Workshop>().map_or(NONE, |w| w.put(f(i), 1)))
    };
    // The first input is the part, and texts are for those that need the world.
    let modifier = |id: &str, inputs: &[(&str, V)], f: fn(Solid, &[V], &str) -> Solid| {
        let all: Vec<_> = std::iter::once(("part", NONE)).chain(inputs.iter().copied()).collect();
        ChipDef::pure(id, &all, &out, move |c, i, o| {
            let text = i.get(1).map_or(String::new(), |v| c.world.str(v.str()).to_string());
            o[0] = c.world.resource_mut::<Workshop>().map_or(NONE, |w| match w.get(i[0]).cloned() {
                Some((s, n)) => w.put(f(s, &i[1..], &text), n),
                None => NONE,
            })
        })
    };
    // Takes several parts, of which some can be missing.
    let several = |id: &str, names: &[&str], inputs: &[(&str, V)], f: fn(Vec<Solid>, &[V]) -> Solid| {
        let count = names.len();
        let all: Vec<_> = names.iter().map(|n| (*n, NONE)).chain(inputs.iter().copied()).collect();
        ChipDef::pure(id, &all, &out, move |c, i, o| {
            o[0] = c.world.resource_mut::<Workshop>().map_or(NONE, |w| {
                let parts: Vec<_> = i[..count].iter().filter_map(|v| w.get(*v).cloned()).collect();
                let n = parts.iter().map(|p| p.1).sum();
                w.put(f(parts.into_iter().map(|p| p.0).collect(), &i[count..]), n)
            })
        })
    };
    let two = |id: &str, names: [&'static str; 2], f: fn(Solid, Solid) -> Solid| {
        ChipDef::pure(id, &names.map(|n| (n, NONE)), &out, move |c, i, o| {
            o[0] = c.world.resource_mut::<Workshop>().map_or(NONE, |w| match (w.get(i[0]).cloned(), w.get(i[1]).cloned()) {
                (Some(a), Some(b)) => w.put(f(a.0, b.0), a.1.saturating_add(b.1)),
                (Some(_), None) => i[0],
                _ => NONE,
            })
        })
    };
    vec![
        ChipDef::action("model.add", &[("part", NONE)], &[], |c, i, _| {
            if let Some(w) = c.world.resource_mut::<Workshop>()
                && let Some(p) = w.get(i[0]).cloned()
            {
                w.parts = w.parts.saturating_add(p.1);
                if w.parts <= MAX_PARTS {
                    w.open.last_mut().unwrap().push(p);
                }
            }
        }),
        shape("model.box", &[("size", V1), ("radius", F0)], |i| {
            let s = i[0].vec3();
            RoundedCuboid(s.x, s.y, s.z, i[1].float())
        }),
        shape("model.sphere", &[("radius", HALF)], |i| Sphere(i[0].float())),
        shape("model.cylinder", &[("radius", HALF), ("height", F1)], |i| Cylinder(i[0].float(), i[1].float())),
        shape("model.cone", &[("bottom", HALF), ("top", F0), ("height", F1)], |i| Cone(i[0].float(), i[1].float(), i[2].float())),
        shape("model.capsule", &[("radius", HALF), ("height", V::Float(2.0))], |i| Capsule(i[0].float(), i[1].float())),
        shape("model.torus", &[("radius", HALF), ("tube", V::Float(0.1))], |i| Torus(i[0].float(), i[1].float())),
        shape("model.plane", &[("x", F1), ("z", F1)], |i| Plane(i[0].float(), i[1].float())),
        shape("model.tube", &[("from", V0), ("bend", V::Vec3(vec3(0.0, 0.5, 0.0))), ("to", V::Vec3(Vec3::Y)), ("start", V::Float(0.1)), ("end", V::Float(0.1))], |i| {
            // Through the middle point, not only towards it.
            let (a, b, c) = (i[0].vec3(), i[1].vec3(), i[2].vec3());
            let b = b * 2.0 - (a + c) / 2.0;
            Tube((0..=16).map(|k| k as f32 / 16.0).map(|t| a.lerp(b, t).lerp(b.lerp(c, t), t)), i[3].float(), i[4].float())
        }),
        modifier("model.move", &[("by", V0)], |s, i, _| {
            let v = i[0].vec3();
            s.offset(v.x, v.y, v.z)
        }),
        modifier("model.rotate", &[("rotation", V::Quat(Quat::IDENTITY))], |s, i, _| s.rotate(i[0].quat())),
        modifier("model.scale", &[("by", V1)], |s, i, _| {
            let v = i[0].vec3();
            s.stretch(v.x, v.y, v.z)
        }),
        modifier("model.anchor", &[("point", V::Vec3(Vec3::NEG_Y))], |s, i, _| {
            let v = i[0].vec3();
            s.anchor(v.x, v.y, v.z)
        }),
        modifier("model.color", &[("color", V::Color(Color::WHITE))], |s, i, _| s.color(i[0].color())),
        modifier("model.segments", &[("count", V::Int(32))], |s, i, _| s.segments(i[0].int().max(0) as u32)),
        modifier("model.flat", &[], |s, _, _| s.flat()),
        modifier("model.texture", &[("picture", V::Str(Str::EMPTY))], |s, _, text| s.texture(text)),
        modifier("model.tile", &[("metres", F1)], |s, i, _| s.tile(i[0].float())),
        modifier("model.uv", &[("left", F0), ("top", F0), ("width", F1), ("height", F1)], |s, i, _| s.uv(i[0].float(), i[1].float(), i[2].float(), i[3].float())),
        modifier("model.bone", &[("name", V::Str(Str::EMPTY))], |s, _, text| Solid::Bone(text.into(), s.into())),
        modifier("model.skin", &[("softness", V::Float(0.1))], |s, i, _| s.skin(i[0].float())),
        two("model.cut", ["from", "hole"], |a, b| a.subtracting(b)),
        two("model.intersect", ["a", "b"], |a, b| a.intersecting(b)),
        several("model.join", &["a", "b", "c", "d"], &[], |p, _| Solid::Group(p)),
        several("model.stack", &["a", "b", "c", "d"], &[("direction", V::Vec3(Vec3::Y)), ("spacing", F0)], |parts, i| Solid::Stack {
            direction: i[0].vec3(),
            spacing: i[1].float(),
            parts,
        }),
    ]
}

/// The circuits that have a body. `None` for others, and for those that do not work, about which the circuit itself says
/// something once it runs.
#[derive(Default)]
struct Bodies {
    programs: HashMap<Str, Option<Arc<Program>>>,
    /// Reloaded code can bring new chips and components.
    known: (u32, usize),
    shown: bool,
}

pub(crate) fn reload(w: &mut World, path: Str) {
    w.resource_or_default::<Bodies>().programs.remove(&path);
}

fn load(w: &mut World, path: Str) -> Option<Arc<Program>> {
    let text = String::from_utf8(w.read_asset(w.str(path))?).ok()?;
    let g = Graph::parse(&text).ok().filter(|g| g.nodes.values().any(|n| n.chip == "event.body"))?;
    let lib = Library::new(w);
    compile(w, &lib, &g).ok().map(Arc::new)
}

/// Runs all bodies and hands over what they describe.
pub(crate) fn update(w: &mut World) {
    let all: Vec<(Entity, Str)> = w.query::<(Entity, &Circuit)>().iter().filter(|(_, c)| c.enabled && c.graph.0 != Str::EMPTY).map(|(e, c)| (e, c.graph.0)).collect();
    w.resource_or_default::<Bodies>();
    w.with_resource::<Bodies, _>(|w, b| {
        if all.is_empty() && !b.shown {
            return;
        }
        let known = (w.resource::<ChipRegistry>().map_or(0, |r| r.version), w.component_count().into());
        if std::mem::replace(&mut b.known, known) != known {
            b.programs.clear();
        }
        let component = w.register::<Circuit>();
        let mut models = vec![];
        for (e, path) in all {
            if !b.programs.contains_key(&path) {
                let p = load(w, path);
                b.programs.insert(path, p);
            }
            if let Some(p) = b.programs[&path].clone() {
                match run(w, e, &p) {
                    Some(s) => models.push((e, s)),
                    None => {
                        let text = format!("{}: a model with more than {MAX_PARTS} parts, stopped", w.str(path));
                        w.log(Level::Error, text);
                        // Until the file changes.
                        b.programs.insert(path, None);
                    }
                }
            }
        }
        b.shown = !models.is_empty();
        w.with_resource::<Models, _>(|_, m| m.replace_given(component, models));
    });
}

/// `None` if it makes too much.
fn run(w: &mut World, e: Entity, p: &Arc<Program>) -> Option<Solid> {
    // The variables of the running circuit, on a copy: a body changes nothing.
    let mut i = Instance { path: Str::EMPTY, prog: None, version: 0, regs: vec![], delays: vec![], started: true };
    i.adopt(Some(p.clone()));
    if let Some(r) = w.resource::<CircuitRuntime>().and_then(|r| r.instances.get(&e))
        && let Some(o) = &r.prog
    {
        i.take_variables(o, &r.regs);
    }
    // The same random numbers each time, or it would be another model in every frame.
    let random = w.resource::<Rng>().map(|r| r.0);
    w.insert_resource(Rng(0x9E37_79B9));
    w.insert_resource(Workshop { made: vec![], open: vec![vec![]], parts: 0 });
    i.fire(w, e, p, Event::Body, |_| Some(0), &[]);
    let done = w.resource_mut::<Workshop>().filter(|s| s.parts <= MAX_PARTS).map(|s| std::mem::take(&mut s.open));
    w.remove_resource::<Workshop>();
    match random {
        Some(r) => w.insert_resource(Rng(r)),
        None => w.remove_resource::<Rng>(),
    }
    Some(join(done?.into_iter().flatten().collect()).0)
}
