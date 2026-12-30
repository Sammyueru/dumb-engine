//! Circuits: visual scripting in the spirit of Rec Room's, compiled to register bytecode.
//!
//! Attach a `Circuit` component pointing at a `.circuit` file. Circuits can read and write every
//! reflected component, including ones defined in Rust or Swift game code.

mod body;
mod compile;
mod graph;
mod library;
mod shader;

pub use compile::{Problem, Program, check, compatible, compile};
pub use graph::*;
pub use library::{Chip, Event, Library, Signals, Special};
pub use shader::{compile_shader, shader_text};

use compile::{NONE, Op, describe};
use dumb_engine::*;
use std::{collections::HashMap, sync::Arc};

/// Most operations one event may run. Prevents a wiring loop from freezing the game.
const BUDGET: u32 = 1_000_000;

/// For small keys that nobody can choose to be slow on purpose, unlike those the standard hash is made for.
#[derive(Default)]
struct Quick(u64);
impl std::hash::Hasher for Quick {
    fn finish(&self) -> u64 {
        // The map uses the lowest bits, and the highest ones are mixed best.
        self.0 ^ self.0 >> 32
    }
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|b| self.write_u32(*b as u32))
    }
    fn write_u32(&mut self, x: u32) {
        self.0 = (self.0.rotate_left(5) ^ x as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}
type QuickMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<Quick>>;

struct Instance {
    path: Str,
    /// `None` when the file is missing or broken; retried after a reload.
    prog: Option<Arc<Program>>,
    /// `CircuitRuntime::version` when `prog` was looked up.
    version: u32,
    regs: Vec<Value>,
    /// (time, address).
    delays: Vec<(f64, u32)>,
    started: bool,
}

/// All running circuits. Dropping it (when play mode stops) resets every circuit.
#[derive(Default)]
pub struct CircuitRuntime {
    programs: QuickMap<Str, Option<Arc<Program>>>,
    instances: QuickMap<Entity, Instance>,
    chips_version: u32,
    /// Goes up when programs have to be looked up again.
    version: u32,
}

pub fn install(app: &mut App) {
    app.world.insert_resource(Signals::default());
    app.world.insert_resource(ShaderCompiler(shader_text));
    app.add_system(Stage::Update, "circuits", update);
    app.schedule.add_always(Stage::PreUpdate, "circuit models", body::update);
}

/// Stops all circuits; they start fresh on the next update.
pub fn reset(w: &mut World) {
    w.insert_resource(CircuitRuntime::default());
    w.insert_resource(Signals::default());
}

/// Recompiles a circuit file in place. Running circuits keep the values of their variables.
pub fn reload(w: &mut World, path: &str) {
    let s = w.intern(path);
    let rt = w.resource_or_default::<CircuitRuntime>();
    rt.programs.remove(&s);
    rt.version += 1;
    body::reload(w, s);
}

/// Loads and compiles, logging problems.
fn load(w: &mut World, path: Str) -> Option<Arc<Program>> {
    let name = w.str(path).to_string();
    let r = w
        .read_asset(&name)
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or("cannot read file".to_string())
        .and_then(|t| Graph::parse(&t))
        .and_then(|g| {
            let lib = Library::new(w);
            compile(w, &lib, &g).map_err(|p| describe(&p))
        });
    match r {
        Ok(p) => Some(Arc::new(p)),
        Err(e) => {
            w.log(Level::Error, format!("{name}: {e}"));
            None
        }
    }
}

fn update(w: &mut World) {
    w.resource_or_default::<CircuitRuntime>();
    w.with_resource::<CircuitRuntime, _>(|w, rt| {
        let chips = w.resource::<ChipRegistry>().map_or(0, |r| r.version);
        if std::mem::replace(&mut rt.chips_version, chips) != chips {
            rt.programs.clear();
            rt.version += 1;
        }
        let mut active: Vec<(Entity, Str)> =
            w.query::<(Entity, &Circuit)>().iter().filter(|(_, c)| c.enabled && c.graph.0 != Str::EMPTY).map(|(e, c)| (e, c.graph.0)).collect();
        active.sort_unstable_by_key(|a| a.0);
        rt.instances.retain(|e, i| w.get::<Circuit>(*e).is_some_and(|c| c.graph.0 == i.path));

        let (now, dt) = (w.time().elapsed, w.dt());
        let hits: Vec<(Collision, bool)> = w.resource::<Collisions>().map_or(vec![], |c| {
            c.began.iter().map(|x| (*x, true)).chain(c.ended.iter().map(|x| (*x, false))).collect()
        });

        // Those that circuits send have a value in them; others are for code.
        let mut messages: Vec<(Str, Value, i32)> = vec![];
        for m in if active.is_empty() { vec![] } else { w.net().received.clone() } {
            if let Some(v) = Value::from_bytes(w, &m.data) {
                messages.push((w.intern(&m.name), v, m.from as i32));
            }
        }

        for &(e, path) in &active {
            let new = || Instance { path, prog: None, version: u32::MAX, regs: vec![], delays: vec![], started: false };
            let inst = rt.instances.entry(e).or_insert_with(new);
            if std::mem::replace(&mut inst.version, rt.version) != rt.version {
                let prog = rt.programs.entry(path).or_insert_with(|| load(w, path));
                if inst.prog.as_ref().map(Arc::as_ptr) != prog.as_ref().map(Arc::as_ptr) {
                    inst.adopt(prog.clone());
                }
            }
            // Taken out while it runs, which is cheaper than counting another reference.
            let Some(p) = inst.prog.take() else { continue };
            if !std::mem::replace(&mut inst.started, true) {
                inst.fire(w, e, &p, Event::Start, |_| Some(0), &[]);
            }
            let due: Vec<u32> = {
                let mut d: Vec<(f64, u32)> = inst.delays.extract_if(.., |d| d.0 <= now).collect();
                d.sort_by(|a, b| a.0.total_cmp(&b.0));
                d.into_iter().map(|d| d.1).collect()
            };
            due.into_iter().for_each(|pc| inst.run(w, e, &p, pc));
            // Finding out what happened takes longer than seeing that nobody asks for it.
            if p.has(Event::Collision) {
                for (c, began) in hits.iter().filter(|(c, _)| c.a == e || c.b == e) {
                    let other = if c.a == e { c.b } else { c.a };
                    inst.fire(w, e, &p, Event::Collision, |_| Some(!*began as usize), &[Value::Entity(other), Value::Bool(c.sensor)]);
                }
            }
            if p.has(Event::UiClick) && w.ui().clicked(e) {
                inst.fire(w, e, &p, Event::UiClick, |_| Some(0), &[]);
            }
            if p.has(Event::UiChange) && w.ui().changed(e) {
                let toggle = w.get::<UiToggle>(e).map(|t| Value::Bool(t.on));
                let value = toggle.or_else(|| w.get::<UiSlider>(e).map(|s| Value::Float(s.value))).or_else(|| w.get::<Text>(e).map(|t| Value::Str(t.value)));
                inst.fire(w, e, &p, Event::UiChange, |_| Some(0), &[value.unwrap_or_default()]);
            }
            if p.has(Event::Key) {
                let keys = w.input().keys;
                for (i, name) in Key::NAMES.iter().enumerate() {
                    for (on, out) in [(keys.pressed(i as u32), 0), (keys.released(i as u32), 1)] {
                        if on {
                            let name = w.intern(name);
                            inst.fire(w, e, &p, Event::Key, |n| (n == name).then_some(out), &[]);
                        }
                    }
                }
            }
            for (name, value, from) in &messages {
                inst.fire(w, e, &p, Event::Message, |n| (n == *name).then_some(0), &[*value, Value::Int(*from)]);
            }
            inst.fire(w, e, &p, Event::Update, |_| Some(0), &[Value::Float(dt)]);
            inst.prog = Some(p);
        }

        // Signals may send more signals; a bounded number of rounds keeps ping-pong finite.
        for _ in 0..16 {
            let sent = std::mem::take(&mut w.resource_or_default::<Signals>().0);
            if sent.is_empty() {
                break;
            }
            for (to, name) in sent {
                for &(e, _) in active.iter().filter(|a| to.is_none() || a.0 == to) {
                    if let Some(inst) = rt.instances.get_mut(&e)
                        && let Some(p) = inst.prog.take()
                    {
                        inst.fire(w, e, &p, Event::Signal, |n| (n == name).then_some(0), &[]);
                        inst.prog = Some(p);
                    }
                }
            }
        }
    });
}

impl Instance {
    fn adopt(&mut self, prog: Option<Arc<Program>>) {
        let old = self.prog.take();
        let regs = std::mem::replace(&mut self.regs, prog.as_ref().map_or(vec![], |p| p.regs.clone()));
        // Addresses belong to the old program.
        self.delays.clear();
        self.prog = prog;
        if let Some(o) = old {
            self.take_variables(&o, &regs);
        }
    }

    /// Continues with the values that another program left.
    fn take_variables(&mut self, old: &Program, from: &[Value]) {
        for (name, r) in self.prog.iter().flat_map(|p| &p.vars) {
            if let Some((_, or)) = old.vars.iter().find(|v| v.0 == *name) {
                let (v, r) = (from[*or as usize], &mut self.regs[*r as usize]);
                if v.pin_type() == r.pin_type() {
                    *r = v;
                }
            }
        }
    }

    /// Runs matching event chips; `pick` chooses the exec output from the event's name.
    fn fire(&mut self, w: &mut World, e: Entity, p: &Program, ev: Event, pick: impl Fn(Str) -> Option<usize>, data: &[Value]) {
        for x in p.entries.iter().filter(|x| x.event == ev) {
            if let Some(o) = pick(x.name)
                && x.pcs[o] != NONE
            {
                self.regs[x.out as usize..x.out as usize + data.len()].copy_from_slice(data);
                self.run(w, e, p, x.pcs[o]);
            }
        }
    }

    fn run(&mut self, w: &mut World, owner: Entity, p: &Program, mut pc: u32) {
        let r = &mut self.regs;
        let mut stack: Vec<u32> = vec![];
        let mut args = [Value::Nil; 16];
        for _ in 0..BUDGET {
            let op = p.ops[pc as usize];
            pc += 1;
            match op {
                Op::Call { f, n, outs, out, at } => {
                    let n = n as usize;
                    for (a, reg) in args.iter_mut().zip(&p.args[at as usize..at as usize + n]) {
                        *a = r[*reg as usize];
                    }
                    let mut ctx = ChipCtx { world: w, owner };
                    p.fns[f as usize](&mut ctx, &args[..n], &mut r[out as usize..out as usize + outs as usize]);
                }
                Op::Num { op, a, b, out } => r[out as usize] = op.apply(&r[a as usize], &r[b as usize]),
                Op::Copy { from, to } => r[to as usize] = r[from as usize],
                Op::JumpIfNot { cond, to } => {
                    if !r[cond as usize].bool() {
                        pc = to
                    }
                }
                Op::Jump(t) => pc = t,
                Op::Gosub(t) => {
                    if stack.len() == 1024 {
                        return w.log(Level::Error, format!("{}: circuit nested too deeply, stopped", w.name(owner)));
                    }
                    stack.push(pc);
                    pc = t
                }
                Op::Ret => match stack.pop() {
                    Some(t) => pc = t,
                    None => return,
                },
                Op::LoopStart { index } => r[index as usize] = Value::Int(0),
                Op::LoopTest { index, count, end } => {
                    if r[index as usize].int() >= r[count as usize].int() {
                        pc = end
                    }
                }
                Op::LoopNext { index, to } => {
                    r[index as usize] = Value::Int(r[index as usize].int() + 1);
                    pc = to
                }
                Op::Delay { secs, to } => {
                    let t = w.time().elapsed + r[secs as usize].float().max(0.0) as f64;
                    // A delay loop wired to an update event would otherwise grow forever.
                    if self.delays.len() < 10_000 {
                        self.delays.push((t, to))
                    }
                }
            }
        }
        w.log(Level::Error, format!("{}: circuit ran too long (endless loop?), stopped", w.name(owner)));
    }
}
