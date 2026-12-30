//! Graph to bytecode. Every exec chip becomes one block ending in `Ret` or a tail jump; pure chips
//! are inlined into the blocks that read them, so they are only evaluated when used.

use crate::{graph::*, library::*};
use dumb_engine::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    /// Calls `fns[f]` with registers `args[at..at + n]`, writing registers `out..out + outs`.
    Call { f: u16, n: u8, outs: u8, out: u16, at: u32 },
    Num { op: Num, a: u16, b: u16, out: u16 },
    Copy { from: u16, to: u16 },
    JumpIfNot { cond: u16, to: u32 },
    Jump(u32),
    Gosub(u32),
    Ret,
    LoopStart { index: u16 },
    /// Jumps to `end` once `index >= count`.
    LoopTest { index: u16, count: u16, end: u32 },
    LoopNext { index: u16, to: u32 },
    Delay { secs: u16, to: u32 },
}

pub(crate) struct Entry {
    pub event: Event,
    /// Code for each exec output, `NONE` if unconnected.
    pub pcs: [u32; 2],
    /// First register of the data outputs.
    pub out: u16,
    /// Key or signal name.
    pub name: Str,
}
pub(crate) const NONE: u32 = u32::MAX;

/// A compiled circuit, shared by all entities using it.
pub struct Program {
    pub(crate) ops: Vec<Op>,
    pub(crate) args: Vec<u16>,
    pub(crate) fns: Vec<ChipFn>,
    pub(crate) regs: Vec<Value>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) vars: Vec<(String, u16)>,
}
impl Program {
    pub(crate) fn has(&self, e: Event) -> bool {
        self.entries.iter().any(|x| x.event == e)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// 0 when not about one chip.
    pub chip: u32,
    pub message: String,
}

/// Whether a wire between these types makes sense. Numbers convert freely.
pub fn compatible(from: PinType, to: PinType) -> bool {
    use PinType::*;
    let numeric = |t| matches!(t, Bool | Int | Float | Vec3 | Color);
    if from == Exec || to == Exec {
        return from == to;
    }
    from == to || from == Any || to == Any || numeric(from) && numeric(to) || (from, to) == (Entity, Bool)
}

struct Compiler<'a> {
    g: &'a Graph,
    chips: HashMap<u32, Chip>,
    p: Program,
    /// First data output register of each chip.
    outs: HashMap<u32, u16>,
    /// Data inputs: which register feeds them.
    blocks: HashMap<u32, u32>,
    queue: Vec<u32>,
    problems: Vec<Problem>,
}

/// The chips of a graph, and problems with those that do not exist.
pub(crate) fn find_chips(w: &World, lib: &Library, g: &Graph) -> (HashMap<u32, Chip>, Vec<Problem>) {
    let (mut chips, mut problems) = (HashMap::new(), vec![]);
    for (id, n) in &g.nodes {
        match lib.find(w, g, &n.chip) {
            Some(ch) => drop(chips.insert(*id, ch)),
            None => problems.push(Problem { chip: *id, message: format!("unknown chip {}", n.chip) }),
        }
    }
    (chips, problems)
}

pub(crate) fn check_wires(g: &Graph, chips: &HashMap<u32, Chip>) -> Vec<Problem> {
    let mut problems = vec![];
    let mut seen = HashSet::new();
    for w in &g.wires {
        let (Some(a), Some(b)) = (chips.get(&w.from.0), chips.get(&w.to.0)) else {
            if !g.nodes.contains_key(&w.from.0) || !g.nodes.contains_key(&w.to.0) {
                problems.push(Problem { chip: w.to.0, message: "wire to a missing chip".into() });
            }
            continue;
        };
        let (o, i) = (a.def.outputs.iter().find(|p| p.name == w.from.1), b.def.inputs.iter().find(|p| p.name == w.to.1));
        let message = match (o, i) {
            (None, _) => format!("{} has no output {:?}", a.def.id, w.from.1),
            (_, None) => format!("{} has no input {:?}", b.def.id, w.to.1),
            (Some(o), Some(i)) if !compatible(o.ty, i.ty) => format!("cannot connect {:?} to {:?} ({})", o.ty, i.ty, i.name),
            (_, Some(i)) if i.ty != PinType::Exec && !seen.insert(&w.to) => format!("{} has two wires", i.name),
            _ => continue,
        };
        problems.push(Problem { chip: w.to.0, message });
    }
    problems
}

pub(crate) fn describe(p: &[Problem]) -> String {
    p.iter().map(|p| format!("chip {}: {}", p.chip, p.message)).collect::<Vec<_>>().join("; ")
}

/// What is wrong with a graph, for the editor.
pub fn check(w: &mut World, lib: &Library, g: &Graph) -> Vec<Problem> {
    if lib.shader { crate::compile_shader(w, g).err() } else { compile(w, lib, g).err() }.unwrap_or_default()
}

pub fn compile(w: &mut World, lib: &Library, g: &Graph) -> Result<Program, Vec<Problem>> {
    let (chips, mut problems) = find_chips(w, lib, g);
    problems.extend(check_wires(g, &chips));
    let mut c = Compiler {
        g,
        chips,
        p: Program { ops: vec![], args: vec![], fns: vec![], regs: vec![], entries: vec![], vars: vec![] },
        outs: HashMap::new(),
        blocks: HashMap::new(),
        queue: vec![],
        problems,
    };
    for v in &g.vars {
        let val = if v.initial.is_empty() { Value::zero(v.ty) } else { parse_value(w, v.ty, &v.initial).unwrap_or(Value::zero(v.ty)) };
        let r = c.reg(val);
        c.p.vars.push((v.name.clone(), r));
    }
    // Registers for all outputs and constants for unconnected inputs.
    let mut consts: HashMap<(u32, usize), u16> = HashMap::new();
    for (id, n) in &g.nodes {
        let Some(ch) = c.chips.get(id).cloned() else { continue };
        if let Special::GetVar = ch.special {
            let name = n.chip.split_once(':').unwrap().1;
            let r = c.p.vars.iter().find(|v| v.0 == name).unwrap().1;
            c.outs.insert(*id, r);
        } else {
            let first = c.p.regs.len() as u16;
            for o in ch.def.outputs.iter().filter(|o| o.ty != PinType::Exec) {
                c.reg(Value::zero(o.ty));
            }
            c.outs.insert(*id, first);
        }
        for (i, pin) in ch.def.inputs.iter().enumerate().filter(|(_, p)| p.ty != PinType::Exec) {
            if c.source(*id, &pin.name).is_none() {
                let v = match n.literals.get(&pin.name) {
                    Some(l) => parse_value(w, pin.ty, l).unwrap_or_else(|| {
                        c.problem(*id, format!("{}: cannot read {l:?} as {:?}", pin.name, pin.ty));
                        pin.default
                    }),
                    None => pin.default,
                };
                let r = c.reg(v);
                consts.insert((*id, i), r);
            }
        }
    }
    if c.p.regs.len() > u16::MAX as usize - 256 {
        c.problem(0, "circuit is too large".into());
    }
    if !c.problems.is_empty() {
        return Err(c.problems);
    }

    let events: Vec<u32> = g.nodes.keys().copied().filter(|id| matches!(c.chips[id].special, Special::Event(_))).collect();
    let mut entry_nodes = vec![];
    for id in events {
        let Special::Event(event) = c.chips[&id].special else { unreachable!() };
        let mut name = consts.get(&(id, 0)).map_or(Str::EMPTY, |r| c.p.regs[*r as usize].str());
        if c.chips[&id].def.inputs.len() == 1 && !consts.contains_key(&(id, 0)) {
            c.problem(id, "event names must be typed in, not wired".into());
        }
        if event == Event::Key {
            // Normalised once so events compare by handle.
            match Key::from_name(w.str(name)) {
                Some(k) => name = w.intern(Key::NAMES[k as usize]),
                None => c.problem(id, format!("unknown key {:?}", w.str(name))),
            }
        }
        // Entry stubs: one per exec output.
        let mut pcs = [NONE; 2];
        let execs: Vec<String> = c.chips[&id].def.outputs.iter().filter(|o| o.ty == PinType::Exec).map(|o| o.name.clone()).collect();
        for (i, pin) in execs.iter().enumerate() {
            if !c.targets(id, pin).is_empty() {
                pcs[i] = c.p.ops.len() as u32;
                c.exec_out(id, pin, true);
            }
        }
        entry_nodes.push(id);
        let out = c.outs[&id];
        c.p.entries.push(Entry { event, pcs, out, name });
    }
    while let Some(id) = c.queue.pop() {
        c.block(id, &consts);
    }
    // Jumps were emitted with chip ids; now every block has an address.
    let blocks = &c.blocks;
    for op in &mut c.p.ops {
        if let Op::Jump(t) | Op::Gosub(t) = op
            && *t & CHIP != 0
        {
            *t = blocks[&(*t & !CHIP)];
        }
    }
    let bodies: Vec<u32> = c.chips.iter().filter(|x| x.1.special == Special::Event(Event::Body)).map(|x| *x.0).collect();
    for id in c.reached(bodies) {
        let ch = &c.chips[&id];
        let runs = ch.def.inputs.iter().any(|p| p.ty == PinType::Exec);
        let fine = matches!(ch.special, Special::If | Special::For | Special::Sequence | Special::Collect | Special::SetVar) || ch.def.id == "model.add";
        if runs && !fine {
            let m = format!("{} cannot run in event.body, which only describes a model", ch.def.id);
            c.problem(id, m);
        }
    }
    if c.problems.is_empty() { Ok(c.p) } else { Err(c.problems) }
}

/// Marks a jump target that is still a chip id.
const CHIP: u32 = 1 << 31;

impl Compiler<'_> {
    fn problem(&mut self, chip: u32, message: String) {
        self.problems.push(Problem { chip, message });
    }
    fn reg(&mut self, v: Value) -> u16 {
        self.p.regs.push(v);
        (self.p.regs.len() - 1) as u16
    }
    fn source(&self, id: u32, pin: &str) -> Option<&(u32, String)> {
        self.g.wires.iter().find(|w| w.to.0 == id && w.to.1 == pin).map(|w| &w.from)
    }
    /// All chips that run because of these, which are not in it.
    fn reached(&self, from: Vec<u32>) -> Vec<u32> {
        let (mut out, mut todo) = (vec![], from);
        while let Some(id) = todo.pop() {
            for w in self.g.wires.iter().filter(|w| w.from.0 == id) {
                let exec = self.chips[&id].def.outputs.iter().any(|p| p.name == w.from.1 && p.ty == PinType::Exec);
                if exec && !out.contains(&w.to.0) {
                    out.push(w.to.0);
                    todo.push(w.to.0);
                }
            }
        }
        out
    }
    /// Chips run by an exec output, top to bottom as drawn.
    fn targets(&self, id: u32, pin: &str) -> Vec<u32> {
        let mut v: Vec<u32> = self.g.wires.iter().filter(|w| w.from.0 == id && w.from.1 == pin).map(|w| w.to.0).collect();
        v.sort_by(|a, b| self.g.nodes[a].pos[1].total_cmp(&self.g.nodes[b].pos[1]).then(a.cmp(b)));
        v
    }

    /// Runs everything connected to an exec output. With `tail`, control does not come back.
    fn exec_out(&mut self, id: u32, pin: &str, tail: bool) {
        let t = self.targets(id, pin);
        for (i, &n) in t.iter().enumerate() {
            let last = tail && i + 1 == t.len();
            self.p.ops.push(if last { Op::Jump(CHIP | n) } else { Op::Gosub(CHIP | n) });
            self.queue.push(n);
        }
        if tail && t.is_empty() {
            self.p.ops.push(Op::Ret);
        }
    }

    /// The register holding a data input, after emitting the pure chips it depends on.
    fn input(&mut self, id: u32, i: usize, consts: &HashMap<(u32, usize), u16>, done: &mut HashSet<u32>, stack: &mut Vec<u32>) -> u16 {
        if let Some(r) = consts.get(&(id, i)) {
            return *r;
        }
        let name = self.chips[&id].def.inputs[i].name.clone();
        let (src, pin) = self.source(id, &name).unwrap().clone();
        let ch = self.chips[&src].clone();
        let data: Vec<_> = ch.def.outputs.iter().filter(|o| o.ty != PinType::Exec).collect();
        let reg = self.outs[&src] + data.iter().position(|o| o.name == pin).unwrap() as u16;
        let pure = ch.special == Special::None && ch.def.inputs.iter().chain(&ch.def.outputs).all(|p| p.ty != PinType::Exec);
        if !pure || done.contains(&src) {
            return reg;
        }
        if stack.contains(&src) {
            self.problem(src, "this chip depends on its own output".into());
            return reg;
        }
        stack.push(src);
        self.call(src, consts, done, stack);
        stack.pop();
        done.insert(src);
        reg
    }

    fn call(&mut self, id: u32, consts: &HashMap<(u32, usize), u16>, done: &mut HashSet<u32>, stack: &mut Vec<u32>) {
        let ch = self.chips[&id].clone();
        let regs: Vec<u16> = (0..ch.def.inputs.len())
            .filter(|&i| ch.def.inputs[i].ty != PinType::Exec)
            .map(|i| self.input(id, i, consts, done, stack))
            .collect();
        if let Some(op) = Num::of(&ch.def.id) {
            return self.p.ops.push(Op::Num { op, a: regs[0], b: regs[1], out: self.outs[&id] });
        }
        let at = self.p.args.len() as u32;
        self.p.args.extend(&regs);
        self.p.fns.push(ch.def.run.clone());
        let outs = ch.def.outputs.iter().filter(|o| o.ty != PinType::Exec).count() as u8;
        self.p.ops.push(Op::Call { f: (self.p.fns.len() - 1) as u16, n: regs.len() as u8, outs, out: self.outs[&id], at });
    }

    fn block(&mut self, id: u32, consts: &HashMap<(u32, usize), u16>) {
        if self.blocks.contains_key(&id) {
            return;
        }
        self.blocks.insert(id, self.p.ops.len() as u32);
        let ch = self.chips[&id].clone();
        let (mut done, mut stack) = (HashSet::new(), vec![]);
        match ch.special {
            Special::If => {
                let cond = self.input(id, 1, consts, &mut done, &mut stack);
                let at = self.p.ops.len();
                self.p.ops.push(Op::Ret);
                self.exec_out(id, "then", true);
                self.p.ops[at] = Op::JumpIfNot { cond, to: self.p.ops.len() as u32 };
                self.exec_out(id, "else", true);
            }
            Special::For => {
                let src = self.input(id, 1, consts, &mut done, &mut stack);
                // The count is latched: the body may change what it was computed from.
                let (count, index) = (self.reg(Value::Int(0)), self.outs[&id]);
                self.p.ops.push(Op::Copy { from: src, to: count });
                self.p.ops.push(Op::LoopStart { index });
                let test = self.p.ops.len();
                self.p.ops.push(Op::Ret);
                self.exec_out(id, "body", false);
                self.p.ops.push(Op::LoopNext { index, to: test as u32 });
                self.p.ops[test] = Op::LoopTest { index, count, end: self.p.ops.len() as u32 };
                self.exec_out(id, "done", true);
            }
            Special::Sequence => {
                self.exec_out(id, "first", false);
                self.exec_out(id, "second", false);
                self.exec_out(id, "third", true);
            }
            Special::Collect => {
                self.p.fns.push(crate::body::begin());
                self.p.ops.push(Op::Call { f: (self.p.fns.len() - 1) as u16, n: 0, outs: 0, out: 0, at: 0 });
                self.exec_out(id, "body", false);
                self.call(id, consts, &mut done, &mut stack);
                self.exec_out(id, "then", true);
            }
            Special::Delay => {
                let secs = self.input(id, 1, consts, &mut done, &mut stack);
                self.p.ops.push(Op::Delay { secs, to: self.p.ops.len() as u32 + 2 });
                self.p.ops.push(Op::Ret);
                self.exec_out(id, "then", true);
            }
            Special::SetVar => {
                let from = self.input(id, 1, consts, &mut done, &mut stack);
                let name = self.g.nodes[&id].chip.split_once(':').unwrap().1;
                let to = self.p.vars.iter().find(|v| v.0 == name).unwrap().1;
                self.p.ops.push(Op::Copy { from, to });
                self.exec_out(id, "then", true);
            }
            Special::None => {
                self.call(id, consts, &mut done, &mut stack);
                self.exec_out(id, "then", true);
            }
            Special::GetVar | Special::Event(_) => unreachable!("not runnable"),
        }
    }
}
