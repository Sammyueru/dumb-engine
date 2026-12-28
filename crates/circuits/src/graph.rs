//! The circuit graph and its text format:
//!
//! ```text
//! dumbcircuit 1
//! var speed Float 2.5
//! chip 1 event.update 0,0
//! chip 2 math.multiply 200,0 b=2
//! wire 1.dt 2.a
//! ```

use dumb_engine::*;
use std::{collections::BTreeMap, fmt::Write};

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Chip id; see [`crate::Library::find`].
    pub chip: String,
    pub pos: [f32; 2],
    /// Values typed into unconnected inputs, as text.
    pub literals: BTreeMap<String, String>,
}

/// From an output pin to an input pin.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Wire {
    pub from: (u32, String),
    pub to: (u32, String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Var {
    pub name: String,
    pub ty: PinType,
    pub initial: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub vars: Vec<Var>,
    pub nodes: BTreeMap<u32, Node>,
    pub wires: Vec<Wire>,
}

const HEADER: &str = "dumbcircuit 1";

pub const VAR_TYPES: [(&str, PinType); 8] = [
    ("Bool", PinType::Bool),
    ("Int", PinType::Int),
    ("Float", PinType::Float),
    ("Vec3", PinType::Vec3),
    ("Color", PinType::Color),
    ("Quat", PinType::Quat),
    ("Str", PinType::Str),
    ("Entity", PinType::Entity),
];

/// Parses a literal for a pin.
pub fn parse_value(w: &mut World, ty: PinType, s: &str) -> Option<Value> {
    let floats = |s: &str| s.split(',').map(|p| p.trim().parse::<f32>().ok()).collect::<Option<Vec<_>>>();
    Some(match ty {
        PinType::Bool => Value::Bool(s.parse().ok()?),
        PinType::Int => Value::Int(s.parse().ok()?),
        PinType::Float => Value::Float(s.parse().ok()?),
        PinType::Str => Value::Str(w.intern(&unquote(s)?)),
        PinType::Vec3 => match floats(s)?[..] {
            [x, y, z] => Value::Vec3(vec3(x, y, z)),
            _ => return None,
        },
        PinType::Color => match floats(s)?[..] {
            [r, g, b, a] => Value::Color(Color([r, g, b, a])),
            _ => return None,
        },
        PinType::Quat => match floats(s)?[..] {
            [x, y, z, w] => Value::Quat(Quat::from_xyzw(x, y, z, w)),
            _ => return None,
        },
        // Untyped pins guess.
        PinType::Any => [PinType::Bool, PinType::Int, PinType::Float, PinType::Str, PinType::Vec3, PinType::Color]
            .into_iter()
            .find_map(|t| parse_value(w, t, s))?,
        PinType::Entity | PinType::Solid | PinType::Exec => return None,
    })
}

pub fn format_value(w: &World, v: Value) -> String {
    let f = |v: &[f32]| v.iter().map(|f| f.to_string()).collect::<Vec<_>>().join(",");
    match v {
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(x) => x.to_string(),
        Value::Vec3(v) => f(&v.to_array()),
        Value::Color(c) => f(&c.0),
        Value::Quat(q) => f(&q.to_array()),
        Value::Str(s) => quote(w.str(s)),
        Value::Nil | Value::Entity(_) | Value::Solid(_) => String::new(),
    }
}

impl Graph {
    pub fn to_text(&self) -> String {
        let mut o = format!("{HEADER}\n");
        for v in &self.vars {
            let ty = VAR_TYPES.iter().find(|t| t.1 == v.ty).map_or("Float", |t| t.0);
            let _ = writeln!(o, "var {} {ty} {}", v.name, v.initial);
        }
        for (id, n) in &self.nodes {
            let _ = write!(o, "chip {id} {} {},{}", n.chip, n.pos[0].round(), n.pos[1].round());
            for (k, v) in &n.literals {
                let _ = write!(o, " {k}={v}");
            }
            o.push('\n');
        }
        let mut wires: Vec<_> = self.wires.iter().collect();
        wires.sort();
        for w in wires {
            let _ = writeln!(o, "wire {}.{} {}.{}", w.from.0, w.from.1, w.to.0, w.to.1);
        }
        o
    }

    pub fn parse(text: &str) -> Result<Graph, String> {
        let mut lines = text.lines().enumerate();
        if lines.next().is_none_or(|(_, l)| l.trim() != HEADER) {
            return Err("not a circuit file (or a newer version)".into());
        }
        let mut g = Graph::default();
        for (n, l) in lines {
            let t = tokens(l);
            let bad = || format!("line {}: cannot parse {l:?}", n + 1);
            let end = |s: &str| s.split_once('.').and_then(|(i, p)| Some((i.parse().ok()?, p.to_string())));
            match t.as_slice() {
                [] => {}
                ["var", name, ty, rest @ ..] => {
                    let ty = VAR_TYPES.iter().find(|v| v.0 == *ty).ok_or_else(bad)?.1;
                    g.vars.push(Var { name: name.to_string(), ty, initial: rest.first().unwrap_or(&"").to_string() });
                }
                ["chip", id, chip, pos, lits @ ..] => {
                    let (x, y) = pos.split_once(',').ok_or_else(bad)?;
                    let pos = [x.parse().map_err(|_| bad())?, y.parse().map_err(|_| bad())?];
                    let lit = |s: &&str| s.split_once('=').map(|(k, v)| (k.to_string(), v.to_string()));
                    let literals = lits.iter().map(lit).collect::<Option<_>>().ok_or_else(bad)?;
                    g.nodes.insert(id.parse().map_err(|_| bad())?, Node { chip: chip.to_string(), pos, literals });
                }
                ["wire", a, b] => g.wires.push(Wire { from: end(a).ok_or_else(bad)?, to: end(b).ok_or_else(bad)? }),
                _ => return Err(bad()),
            }
        }
        Ok(g)
    }

    pub fn add(&mut self, chip: &str, pos: [f32; 2]) -> u32 {
        let id = self.nodes.keys().last().map_or(1, |k| k + 1);
        self.nodes.insert(id, Node { chip: chip.into(), pos, literals: BTreeMap::new() });
        id
    }
    pub fn remove(&mut self, id: u32) {
        self.nodes.remove(&id);
        self.wires.retain(|w| w.from.0 != id && w.to.0 != id);
    }
    /// Connects pins. A data input keeps only its newest wire, and so does an exec output's target.
    pub fn connect(&mut self, from: (u32, &str), to: (u32, &str), exec: bool) {
        let w = Wire { from: (from.0, from.1.into()), to: (to.0, to.1.into()) };
        if !exec {
            self.wires.retain(|o| o.to != w.to);
        }
        if !self.wires.contains(&w) {
            self.wires.push(w);
        }
    }
}
