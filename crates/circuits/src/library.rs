//! Built-in chips, plus the ones generated from components and variables.

use crate::graph::Graph;
use dumb_engine::{PinType as T, Value as V, *};
use std::sync::Arc;

/// Chips the compiler handles itself instead of calling a function.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Special {
    None,
    Event(Event),
    If,
    For,
    Sequence,
    Delay,
    /// Collects what its body adds. The function of the chip ends it.
    Collect,
    GetVar,
    SetVar,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    Start,
    Update,
    Collision,
    UiClick,
    UiChange,
    Key,
    Signal,
    /// From another machine.
    Message,
    /// Describes a model. Runs apart from everything else, see `body.rs`.
    Body,
}

#[derive(Clone)]
pub struct Chip {
    pub def: ChipDef,
    pub special: Special,
}

/// Signals sent this frame: (target or NONE for everyone, name).
#[derive(Default)]
pub struct Signals(pub Vec<(Entity, Str)>);

pub(crate) struct Rng(pub u32);

fn num(a: V, b: V, f: impl Fn(f32, f32) -> f32, i: impl Fn(i32, i32) -> i32) -> V {
    match (a, b) {
        (V::Int(a), V::Int(b)) => V::Int(i(a, b)),
        (V::Vec3(_), _) | (_, V::Vec3(_)) => {
            let (a, b) = (a.vec3(), b.vec3());
            V::Vec3(vec3(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z)))
        }
        (V::Color(_), _) | (_, V::Color(_)) => {
            let c = |v: V| if let V::Color(c) = v { c.0 } else { [v.float(); 4] };
            let (a, b) = (c(a), c(b));
            V::Color(Color(std::array::from_fn(|i| f(a[i], b[i]))))
        }
        _ => V::Float(f(a.float(), b.float())),
    }
}

/// Chips that the interpreter runs itself, since circuits are full of them.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Num {
    Add,
    Subtract,
    Multiply,
    Divide,
}
impl Num {
    const ALL: [(&str, Num); 4] = [("math.add", Num::Add), ("math.subtract", Num::Subtract), ("math.multiply", Num::Multiply), ("math.divide", Num::Divide)];

    pub fn of(chip: &str) -> Option<Num> {
        Self::ALL.iter().find(|n| n.0 == chip).map(|n| n.1)
    }
    #[inline(always)]
    fn float(self, a: f32, b: f32) -> f32 {
        match self {
            Num::Add => a + b,
            Num::Subtract => a - b,
            Num::Multiply => a * b,
            Num::Divide => if b == 0.0 { 0.0 } else { a / b },
        }
    }
    fn int(self, a: i32, b: i32) -> i32 {
        match self {
            Num::Add => a.wrapping_add(b),
            Num::Subtract => a.wrapping_sub(b),
            Num::Multiply => a.wrapping_mul(b),
            Num::Divide => a.checked_div(b).unwrap_or(0),
        }
    }
    /// The first cases are only there for speed: built into the interpreter, and without copying whole
    /// values, which takes longer than the arithmetic.
    #[inline(always)]
    pub fn apply(self, a: &V, b: &V) -> V {
        let f = |a, b| self.float(a, b);
        match (a, b) {
            (V::Float(a), V::Float(b)) => V::Float(f(*a, *b)),
            (V::Vec3(a), V::Vec3(b)) => V::Vec3(vec3(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z))),
            (V::Vec3(a), V::Float(b)) => V::Vec3(vec3(f(a.x, *b), f(a.y, *b), f(a.z, *b))),
            _ => self.any(*a, *b),
        }
    }
    #[inline(never)]
    fn any(self, a: V, b: V) -> V {
        num(a, b, |a, b| self.float(a, b), |a, b| self.int(a, b))
    }
}

fn target(c: &ChipCtx, v: V) -> Entity {
    let e = v.entity();
    if e.is_none() { c.owner } else { e }
}

const ENT: V = V::Entity(Entity::NONE);
const F0: V = V::Float(0.0);
const F1: V = V::Float(1.0);
const V0: V = V::Vec3(Vec3::ZERO);
const S0: V = V::Str(Str::EMPTY);

/// All chips known to a world, or those for shaders.
pub struct Library {
    pub chips: Vec<Chip>,
    pub(crate) shader: bool,
}

impl Library {
    pub fn new(w: &World) -> Self {
        let mut chips = specials();
        let plain = |def| Chip { def, special: Special::None };
        chips.push(crate::body::group());
        chips.extend(builtins().into_iter().chain(crate::body::chips()).map(plain));
        chips.extend(w.resource::<ChipRegistry>().into_iter().flat_map(|r| &r.chips).cloned().map(plain));
        Library { chips, shader: false }
    }

    pub fn shaders() -> Self {
        Library { chips: crate::shader::chips(), shader: true }
    }

    /// The right ones for a file.
    pub fn of(w: &World, path: &str) -> Self {
        if path.ends_with(".shader") { Self::shaders() } else { Self::new(w) }
    }

    /// Every id that can be placed, for the palette. Includes generated component and variable chips.
    pub fn palette(&self, w: &World, g: &Graph) -> Vec<String> {
        let mut v: Vec<String> = self.chips.iter().map(|c| c.def.id.clone()).collect();
        for var in &g.vars {
            v.push(format!("var.get:{}", var.name));
            if !self.shader {
                v.push(format!("var.set:{}", var.name));
            }
        }
        if self.shader {
            return v;
        }
        for i in 0..w.component_count() {
            let info = w.info(i);
            for f in info.fields.iter().filter(|_| !info.transient || info.name == "GlobalTransform") {
                v.push(format!("get:{}.{}", info.name, f.name));
                if !info.transient {
                    v.push(format!("set:{}.{}", info.name, f.name));
                }
            }
        }
        v
    }

    pub fn find(&self, w: &World, g: &Graph, id: &str) -> Option<Chip> {
        if let Some(c) = self.chips.iter().find(|c| c.def.id == id) {
            return Some(c.clone());
        }
        let (kind, rest) = id.split_once(':')?;
        if self.shader && kind != "var.get" {
            return None;
        }
        if let "var.get" | "var.set" = kind {
            let v = g.vars.iter().find(|v| v.name == rest)?;
            let nop = |_: &mut ChipCtx, _: &[V], _: &mut [V]| {};
            return Some(if kind == "var.get" {
                Chip { def: ChipDef::pure(id, &[], &[("value", v.ty)], nop), special: Special::GetVar }
            } else {
                Chip { def: ChipDef::action(id, &[("value", V::zero(v.ty))], &[], nop), special: Special::SetVar }
            });
        }
        let (comp, field) = rest.split_once('.')?;
        let info = w.info(w.id_by_name(comp)?);
        let ty = V::type_of_field(info.field(field)?.kind);
        let (hash, field) = (hash_name(comp), field.to_string());
        let find = move |w: &World| {
            let id = w.id_by_hash(hash)?;
            w.info(id).field(&field).map(|f| (id, *f))
        };
        // Reloaded code can change the fields. After that, it is looked up again on each call.
        let (known, layouts) = (find(w), w.layouts());
        let look = move |w: &World| if w.layouts() == layouts { known } else { find(w) };
        let def = match kind {
            "get" => ChipDef::pure(id, &[("entity", ENT)], &[("value", ty), ("found", T::Bool)], move |c, i, o| {
                let e = target(c, i[0]);
                let v = look(c.world).and_then(|(id, f)| c.world.get_raw(e, id).map(|b| V::from_field(f.kind, &b[f.offset..f.offset + f.kind.size()])));
                o[0] = v.unwrap_or(V::zero(ty));
                o[1] = V::Bool(v.is_some());
            }),
            "set" if !info.transient => ChipDef::action(id, &[("entity", ENT), ("value", V::zero(ty))], &[], move |c, i, _| {
                let e = target(c, i[0]);
                if let Some((id, f)) = look(c.world)
                    && let Some(b) = c.world.get_raw_mut(e, id)
                {
                    i[1].to_field(f.kind, &mut b[f.offset..f.offset + f.kind.size()]);
                }
            }),
            _ => return None,
        };
        Some(Chip { def, special: Special::None })
    }
}

fn specials() -> Vec<Chip> {
    let pin = |name: &str, ty: T, default: V| Pin { name: name.into(), ty, default };
    let nop: ChipFn = Arc::new(|_, _, _| {});
    let chip = |id: &str, special, i: &[(&str, T, V)], o: &[(&str, T)]| Chip {
        def: ChipDef {
            id: id.into(),
            inputs: i.iter().map(|(n, t, d)| pin(n, *t, *d)).collect(),
            outputs: o.iter().map(|(n, t)| pin(n, *t, V::zero(*t))).collect(),
            run: nop.clone(),
        },
        special,
    };
    use Special::*;
    let run = ("run", T::Exec, V::Nil);
    vec![
        chip("event.start", Event(self::Event::Start), &[], &[("then", T::Exec)]),
        chip("event.update", Event(self::Event::Update), &[], &[("then", T::Exec), ("dt", T::Float)]),
        chip("event.collision", Event(self::Event::Collision), &[], &[("began", T::Exec), ("ended", T::Exec), ("other", T::Entity), ("sensor", T::Bool)]),
        chip("event.click", Event(self::Event::UiClick), &[], &[("then", T::Exec)]),
        chip("event.change", Event(self::Event::UiChange), &[], &[("then", T::Exec), ("value", T::Any)]),
        chip("event.key", Event(self::Event::Key), &[("key", T::Str, S0)], &[("pressed", T::Exec), ("released", T::Exec)]),
        chip("event.signal", Event(self::Event::Signal), &[("name", T::Str, S0)], &[("then", T::Exec)]),
        chip("event.message", Event(self::Event::Message), &[("name", T::Str, S0)], &[("then", T::Exec), ("value", T::Any), ("from", T::Int)]),
        chip("event.body", Event(self::Event::Body), &[], &[("then", T::Exec)]),
        chip("flow.if", If, &[run, ("condition", T::Bool, V::Bool(false))], &[("then", T::Exec), ("else", T::Exec)]),
        chip("flow.for", For, &[run, ("count", T::Int, V::Int(1))], &[("body", T::Exec), ("done", T::Exec), ("index", T::Int)]),
        chip("flow.sequence", Sequence, &[run], &[("first", T::Exec), ("second", T::Exec), ("third", T::Exec)]),
        chip("flow.delay", Delay, &[run, ("seconds", T::Float, F1)], &[("then", T::Exec)]),
    ]
}

fn builtins() -> Vec<ChipDef> {
    use ChipDef as C;
    let any2 = [("a", V::Nil), ("b", V::Nil)];
    let mut v: Vec<_> = Num::ALL.iter().map(|&(id, n)| C::pure(id, &any2, &[("out", T::Any)], move |_, i, o| o[0] = n.apply(&i[0], &i[1]))).collect();
    v.extend([
        C::pure("math.modulo", &any2, &[("out", T::Any)], |_, i, o| {
            o[0] = num(i[0], i[1], |a, b| if b == 0.0 { 0.0 } else { a.rem_euclid(b) }, |a, b| a.checked_rem_euclid(b).unwrap_or(0))
        }),
        C::pure("math.min", &any2, &[("out", T::Any)], |_, i, o| o[0] = num(i[0], i[1], f32::min, i32::min)),
        C::pure("math.max", &any2, &[("out", T::Any)], |_, i, o| o[0] = num(i[0], i[1], f32::max, i32::max)),
        C::pure("math.lerp", &[("a", V::Nil), ("b", V::Nil), ("t", F0)], &[("out", T::Any)], |_, i, o| {
            let t = i[2].float();
            let f = |v| if let V::Int(i) = v { V::Float(i as f32) } else { v };
            o[0] = num(f(i[0]), f(i[1]), |a, b| a + (b - a) * t, |a, _| a)
        }),
        C::pure("math.clamp", &[("x", F0), ("min", F0), ("max", F1)], &[("out", T::Float)], |_, i, o| {
            o[0] = V::Float(i[0].float().min(i[2].float()).max(i[1].float()))
        }),
        C::pure("math.noise", &[("position", V0)], &[("out", T::Float)], |_, i, o| o[0] = V::Float(noise(i[0].vec3()))),
        C::pure("math.random", &[("min", F0), ("max", F1)], &[("out", T::Float)], |c, i, o| {
            if c.world.resource::<Rng>().is_none() {
                c.world.insert_resource(Rng(0x9E37_79B9));
            }
            let r = &mut c.world.resource_mut::<Rng>().unwrap().0;
            *r ^= *r << 13;
            *r ^= *r >> 17;
            *r ^= *r << 5;
            let t = (*r >> 8) as f32 / (1 << 24) as f32;
            o[0] = V::Float(i[0].float() + (i[1].float() - i[0].float()) * t)
        }),
        C::pure("logic.equal", &any2, &[("out", T::Bool)], |_, i, o| {
            o[0] = V::Bool(match (i[0], i[1]) {
                (V::Int(_) | V::Float(_), V::Int(_) | V::Float(_)) => i[0].float() == i[1].float(),
                (a, b) => a == b,
            })
        }),
        C::pure("logic.less", &[("a", F0), ("b", F0)], &[("out", T::Bool)], |_, i, o| o[0] = V::Bool(i[0].float() < i[1].float())),
        C::pure("logic.greater", &[("a", F0), ("b", F0)], &[("out", T::Bool)], |_, i, o| o[0] = V::Bool(i[0].float() > i[1].float())),
        C::pure("logic.and", &[("a", V::Bool(false)), ("b", V::Bool(false))], &[("out", T::Bool)], |_, i, o| o[0] = V::Bool(i[0].bool() && i[1].bool())),
        C::pure("logic.or", &[("a", V::Bool(false)), ("b", V::Bool(false))], &[("out", T::Bool)], |_, i, o| o[0] = V::Bool(i[0].bool() || i[1].bool())),
        C::pure("logic.not", &[("a", V::Bool(false))], &[("out", T::Bool)], |_, i, o| o[0] = V::Bool(!i[0].bool())),
        C::pure("logic.select", &[("condition", V::Bool(false)), ("true", V::Nil), ("false", V::Nil)], &[("out", T::Any)], |_, i, o| {
            o[0] = if i[0].bool() { i[1] } else { i[2] }
        }),
        C::pure("vec.make", &[("x", F0), ("y", F0), ("z", F0)], &[("out", T::Vec3)], |_, i, o| o[0] = V::Vec3(vec3(i[0].float(), i[1].float(), i[2].float()))),
        C::pure("vec.split", &[("v", V0)], &[("x", T::Float), ("y", T::Float), ("z", T::Float)], |_, i, o| {
            let v = i[0].vec3();
            (o[0], o[1], o[2]) = (V::Float(v.x), V::Float(v.y), V::Float(v.z))
        }),
        C::pure("vec.length", &[("v", V0)], &[("out", T::Float)], |_, i, o| o[0] = V::Float(i[0].vec3().length())),
        C::pure("vec.normalize", &[("v", V0)], &[("out", T::Vec3)], |_, i, o| o[0] = V::Vec3(i[0].vec3().normalize_or_zero())),
        C::pure("vec.distance", &[("a", V0), ("b", V0)], &[("out", T::Float)], |_, i, o| o[0] = V::Float(i[0].vec3().distance(i[1].vec3()))),
        C::pure("vec.dot", &[("a", V0), ("b", V0)], &[("out", T::Float)], |_, i, o| o[0] = V::Float(i[0].vec3().dot(i[1].vec3()))),
        C::pure("vec.cross", &[("a", V0), ("b", V0)], &[("out", T::Vec3)], |_, i, o| o[0] = V::Vec3(i[0].vec3().cross(i[1].vec3()))),
        C::pure("rotation.euler", &[("degrees", V0)], &[("out", T::Quat)], |_, i, o| {
            let d = i[0].vec3() * (std::f32::consts::PI / 180.0);
            o[0] = V::Quat(Quat::from_euler(EulerRot::YXZ, d.y, d.x, d.z))
        }),
        C::pure("rotation.combine", &[("first", V::Quat(Quat::IDENTITY)), ("then", V::Quat(Quat::IDENTITY))], &[("out", T::Quat)], |_, i, o| {
            o[0] = V::Quat((i[1].quat() * i[0].quat()).normalize())
        }),
        C::pure("rotation.apply", &[("rotation", V::Quat(Quat::IDENTITY)), ("v", V0)], &[("out", T::Vec3)], |_, i, o| o[0] = V::Vec3(i[0].quat() * i[1].vec3())),
        C::pure("rotation.look", &[("direction", V::Vec3(Vec3::NEG_Z))], &[("out", T::Quat)], |_, i, o| {
            o[0] = V::Quat(Transform::default().looking_at(i[0].vec3()).rotation)
        }),
        C::pure("entity.self", &[], &[("entity", T::Entity)], |c, _, o| o[0] = V::Entity(c.owner)),
        C::pure("entity.find", &[("name", S0)], &[("entity", T::Entity)], |c, i, o| {
            let n = c.world.str(i[0].str());
            o[0] = V::Entity(c.world.find(n).unwrap_or_default())
        }),
        C::pure("entity.exists", &[("entity", ENT)], &[("out", T::Bool)], |c, i, o| o[0] = V::Bool(c.world.contains(i[0].entity()))),
        C::action("entity.destroy", &[("entity", ENT)], &[], |c, i, _| {
            let e = target(c, i[0]);
            c.world.despawn_tree(e)
        }),
        C::action("entity.spawn", &[("scene", S0), ("position", V0)], &[("entity", T::Entity)], |c, i, o| {
            let (p, scene) = (i[1].vec3(), c.world.str(i[0].str()).to_string());
            o[0] = V::Entity(c.world.instantiate(&scene, Transform::at(p.x, p.y, p.z)))
        }),
        C::pure("input.key", &[("key", S0)], &[("held", T::Bool)], |c, i, o| {
            let k = Key::from_name(c.world.str(i[0].str()));
            o[0] = V::Bool(k.is_some_and(|k| c.world.input().key(k)))
        }),
        C::pure("input.movement", &[], &[("x", T::Float), ("y", T::Float)], |c, _, o| {
            let m = c.world.input().movement();
            (o[0], o[1]) = (V::Float(m.x), V::Float(m.y))
        }),
        C::pure("input.hand", &[("right", V::Bool(false))], &[("position", T::Vec3), ("rotation", T::Quat), ("select", T::Float), ("grab", T::Float)], |c, i, o| {
            let h = &c.world.input().xr.hands[i[0].bool() as usize];
            (o[0], o[1]) = (V::Vec3(h.grip.position), V::Quat(h.grip.rotation));
            (o[2], o[3]) = (V::Float(h.select), V::Float(h.grab))
        }),
        C::pure("time.elapsed", &[], &[("seconds", T::Float)], |c, _, o| o[0] = V::Float(c.world.time().elapsed as f32)),
        C::action("physics.force", &[("entity", ENT), ("force", V0)], &[], |c, i, _| {
            let e = target(c, i[0]);
            c.world.push(e, Push::Force(i[1].vec3()))
        }),
        C::action("physics.impulse", &[("entity", ENT), ("impulse", V0)], &[], |c, i, _| {
            let e = target(c, i[0]);
            c.world.push(e, Push::Impulse(i[1].vec3()))
        }),
        C::pure("physics.raycast", &[("origin", V0), ("ray", V::Vec3(Vec3::NEG_Y))], &[("hit", T::Bool), ("entity", T::Entity), ("point", T::Vec3), ("normal", T::Vec3)], |c, i, o| {
            if let Some(h) = c.world.raycast(i[0].vec3(), i[1].vec3()) {
                (o[0], o[1]) = (V::Bool(true), V::Entity(h.entity));
                (o[2], o[3]) = (V::Vec3(h.point), V::Vec3(h.normal))
            } else {
                (o[0], o[1], o[2], o[3]) = (V::Bool(false), ENT, V0, V0)
            }
        }),
        C::pure("text.join", &any2, &[("out", T::Str)], |c, i, o| {
            let s = i[0].show(c.world) + &i[1].show(c.world);
            o[0] = V::Str(c.world.intern(&s))
        }),
        C::pure("text.translate", &[("key", S0), ("value", V::Nil)], &[("out", T::Str)], |c, i, o| {
            let key = c.world.str(i[0].str()).to_string();
            // Numbers choose between singular and plural, anything else fills in {value}.
            let s = match i[1] {
                V::Nil => c.world.tr(&key).to_string(),
                V::Int(n) => c.world.tr_count(&key, n as i64),
                v => c.world.tr_with(&key, &[("value", &v.show(c.world))]),
            };
            o[0] = V::Str(c.world.intern(&s))
        }),
        C::pure("text.language", &[], &[("code", T::Str)], |c, _, o| {
            let l = c.world.language().to_string();
            o[0] = V::Str(c.world.intern(&l))
        }),
        C::action("text.set_language", &[("code", S0)], &[], |c, i, _| {
            let l = c.world.str(i[0].str()).to_string();
            c.world.set_language(&l)
        }),
        C::action("scene.change", &[("scene", S0)], &[], |c, i, _| {
            let s = c.world.str(i[0].str()).to_string();
            c.world.change_scene(&s)
        }),
        C::action("net.host", &[("port", V::Int(7777)), ("players", V::Int(16))], &[], |c, i, _| {
            c.world.host(HostConfig { port: i[0].int() as u16, max_players: i[1].int().max(0) as u32, ..Default::default() })
        }),
        C::action("net.join", &[("ticket", S0)], &[], |c, i, _| {
            let t = c.world.str(i[0].str()).to_string();
            c.world.join(&t)
        }),
        C::action("net.leave", &[], &[], |c, _, _| c.world.leave()),
        C::pure("net.status", &[], &[("online", T::Bool), ("host", T::Bool), ("me", T::Int), ("players", T::Int), ("ticket", T::Str), ("error", T::Str)], |c, _, o| {
            let n = c.world.net();
            let (online, me, players) = (matches!(n.status, NetStatus::Host | NetStatus::Client), n.me, n.peers.len());
            let (ticket, error) = (n.ticket.clone(), n.error.clone());
            (o[0], o[1]) = (V::Bool(online), V::Bool(c.world.is_host()));
            (o[2], o[3]) = (V::Int(me as i32), V::Int(players as i32 + 1));
            (o[4], o[5]) = (V::Str(c.world.intern(&ticket)), V::Str(c.world.intern(&error)));
        }),
        // -1 is everybody, 0 the host, other numbers are players.
        C::action("net.send", &[("name", S0), ("value", V::Nil), ("to", V::Int(-1))], &[], |c, i, _| {
            let (name, data) = (c.world.str(i[0].str()).to_string(), i[1].to_bytes(c.world));
            c.world.send(if i[2].int() < 0 { To::All } else { To::Peer(i[2].int() as u32) }, &name, &data)
        }),
        C::action("net.give", &[("entity", ENT), ("player", V::Int(0))], &[], |c, i, _| {
            let e = target(c, i[0]);
            c.world.set_owner(e, i[1].int().max(0) as u32)
        }),
        C::pure("net.mine", &[("entity", ENT)], &[("out", T::Bool)], |c, i, o| {
            let e = target(c, i[0]);
            o[0] = V::Bool(c.world.is_mine(e))
        }),
        C::action("debug.log", &[("value", V::Nil)], &[], |c, i, _| {
            let s = i[0].show(c.world);
            c.world.log(Level::Info, s)
        }),
        C::action("signal.send", &[("name", S0), ("to", ENT)], &[], |c, i, _| c.world.resource_or_default::<Signals>().0.push((i[1].entity(), i[0].str()))),
    ]);
    let unary: [(&str, fn(f32) -> f32); 7] = [
        ("math.abs", f32::abs),
        ("math.negate", |x| -x),
        ("math.floor", f32::floor),
        ("math.round", f32::round),
        ("math.sqrt", |x| x.max(0.0).sqrt()),
        ("math.sin", f32::sin),
        ("math.cos", f32::cos),
    ];
    v.extend(unary.map(|(n, f)| C::pure(n, &[("x", F0)], &[("out", T::Float)], move |_, i, o| o[0] = V::Float(f(i[0].float())))));
    v
}
