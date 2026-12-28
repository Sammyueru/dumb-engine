//! The chip API of circuits. The compiler and VM live in `dumb_circuits`; this part is what game
//! code needs to add its own chips.

use crate::*;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum PinType {
    /// Execution order, not data.
    Exec,
    Bool,
    Int,
    Float,
    Vec3,
    Color,
    Quat,
    Str,
    Entity,
    /// A part of a model. Only inside of `event.body`.
    Solid,
    /// Accepts anything.
    Any,
}

/// A value on a wire. 20 bytes, `Copy`, no heap.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Value {
    #[default]
    Nil,
    Bool(bool),
    Int(i32),
    Float(f32),
    Vec3(Vec3),
    Color(Color),
    Quat(Quat),
    Str(Str),
    Entity(Entity),
    /// Its number while a body runs. `NO_SOLID` is nothing.
    Solid(u32),
}
pub const NO_SOLID: u32 = u32::MAX;
impl Value {
    pub fn zero(t: PinType) -> Value {
        match t {
            PinType::Exec | PinType::Any => Value::Nil,
            PinType::Bool => Value::Bool(false),
            PinType::Int => Value::Int(0),
            PinType::Float => Value::Float(0.0),
            PinType::Vec3 => Value::Vec3(Vec3::ZERO),
            PinType::Color => Value::Color(Color::WHITE),
            PinType::Quat => Value::Quat(Quat::IDENTITY),
            PinType::Str => Value::Str(Str::EMPTY),
            PinType::Entity => Value::Entity(Entity::NONE),
            PinType::Solid => Value::Solid(NO_SOLID),
        }
    }
    pub fn bool(self) -> bool {
        match self {
            Value::Bool(b) => b,
            Value::Int(i) => i != 0,
            Value::Float(f) => f != 0.0,
            Value::Entity(e) => !e.is_none(),
            _ => false,
        }
    }
    pub fn float(self) -> f32 {
        match self {
            Value::Float(f) => f,
            Value::Int(i) => i as f32,
            Value::Bool(b) => b as i32 as f32,
            _ => 0.0,
        }
    }
    pub fn int(self) -> i32 {
        match self {
            Value::Int(i) => i,
            v => v.float() as i32,
        }
    }
    /// Numbers splat to all three axes.
    pub fn vec3(self) -> Vec3 {
        match self {
            Value::Vec3(v) => v,
            Value::Color(Color([r, g, b, _])) => vec3(r, g, b),
            v => Vec3::splat(v.float()),
        }
    }
    pub fn quat(self) -> Quat {
        if let Value::Quat(q) = self { q } else { Quat::IDENTITY }
    }
    pub fn color(self) -> Color {
        match self {
            Value::Color(c) => c,
            v => {
                let v = v.vec3();
                Color::rgb(v.x, v.y, v.z)
            }
        }
    }
    pub fn entity(self) -> Entity {
        if let Value::Entity(e) = self { e } else { Entity::NONE }
    }
    pub fn str(self) -> Str {
        if let Value::Str(s) = self { s } else { Str::EMPTY }
    }
    pub fn show(self, w: &World) -> String {
        match self {
            Value::Nil => "nil".into(),
            Value::Bool(b) => b.to_string(),
            Value::Int(i) => i.to_string(),
            Value::Float(f) => f.to_string(),
            Value::Vec3(v) => format!("({}, {}, {})", v.x, v.y, v.z),
            Value::Color(c) => format!("{:?}", c.0),
            Value::Quat(q) => format!("{q}"),
            Value::Str(s) => w.str(s).into(),
            Value::Entity(e) => match w.name(e) {
                "" => format!("{e:?}"),
                n => n.into(),
            },
            Value::Solid(_) => "part of a model".into(),
        }
    }
    /// Reads a component field.
    pub fn from_field(kind: FieldKind, b: &[u8]) -> Value {
        let f = |i: usize| f32::from_ne_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        let u = |i: usize| u32::from_ne_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        match kind {
            FieldKind::F32 => Value::Float(f(0)),
            FieldKind::I32 | FieldKind::U32 | FieldKind::Enum(_) => Value::Int(u(0) as i32),
            FieldKind::Bool => Value::Bool(b[0] != 0),
            FieldKind::Vec2 => Value::Vec3(vec3(f(0), f(1), 0.0)),
            FieldKind::Vec3 => Value::Vec3(vec3(f(0), f(1), f(2))),
            FieldKind::Vec4 | FieldKind::Color => Value::Color(Color([f(0), f(1), f(2), f(3)])),
            FieldKind::Quat => Value::Quat(Quat::from_xyzw(f(0), f(1), f(2), f(3))),
            FieldKind::Str | FieldKind::Asset => Value::Str(Str(u(0))),
            FieldKind::Entity => Value::Entity(Entity { index: u(0), generation: u(1) }),
        }
    }
    /// Writes a component field, converting to its kind.
    pub fn to_field(self, kind: FieldKind, b: &mut [u8]) {
        let mut put = |v: &[f32]| b.chunks_exact_mut(4).zip(v).for_each(|(o, f)| o.copy_from_slice(&f.to_ne_bytes()));
        match kind {
            FieldKind::F32 => put(&[self.float()]),
            FieldKind::Vec2 => put(&self.vec3().to_array()[..2]),
            FieldKind::Vec3 => put(&self.vec3().to_array()),
            FieldKind::Vec4 | FieldKind::Color => put(&self.color().0),
            FieldKind::Quat => put(&self.quat().to_array()),
            FieldKind::I32 | FieldKind::U32 => b.copy_from_slice(&self.int().to_ne_bytes()),
            FieldKind::Enum(n) => b.copy_from_slice(&self.int().clamp(0, n.len() as i32 - 1).to_ne_bytes()),
            FieldKind::Bool => b[0] = self.bool() as u8,
            FieldKind::Str | FieldKind::Asset => b.copy_from_slice(&self.str().0.to_ne_bytes()),
            FieldKind::Entity => {
                b[..4].copy_from_slice(&self.entity().index.to_ne_bytes());
                b[4..].copy_from_slice(&self.entity().generation.to_ne_bytes());
            }
        }
    }
    pub fn type_of_field(kind: FieldKind) -> PinType {
        match kind {
            FieldKind::F32 => PinType::Float,
            FieldKind::I32 | FieldKind::U32 | FieldKind::Enum(_) => PinType::Int,
            FieldKind::Bool => PinType::Bool,
            FieldKind::Vec2 | FieldKind::Vec3 => PinType::Vec3,
            FieldKind::Vec4 | FieldKind::Color => PinType::Color,
            FieldKind::Quat => PinType::Quat,
            FieldKind::Str | FieldKind::Asset => PinType::Str,
            FieldKind::Entity => PinType::Entity,
        }
    }
}

/// What a chip sees when it runs.
pub struct ChipCtx<'a> {
    pub world: &'a mut World,
    /// The entity whose circuit is running.
    pub owner: Entity,
}

/// Runs a chip: inputs in, outputs out, both without the exec pins.
pub type ChipFn = Arc<dyn Fn(&mut ChipCtx, &[Value], &mut [Value]) + Send + Sync>;

#[derive(Clone)]
pub struct Pin {
    pub name: String,
    pub ty: PinType,
    pub default: Value,
}

/// A chip type. Chips without exec pins are pure: they are evaluated when something needs them.
#[derive(Clone)]
pub struct ChipDef {
    /// Unique, `category.name`.
    pub id: String,
    pub inputs: Vec<Pin>,
    pub outputs: Vec<Pin>,
    pub run: ChipFn,
}
impl ChipDef {
    fn new(id: &str, exec: bool, inputs: &[(&str, Value)], outputs: &[(&str, PinType)], f: ChipFn) -> Self {
        assert!(inputs.len() <= 16 && outputs.len() <= 16, "{id}: a chip has at most 16 inputs and outputs");
        let pin = |name: &str, ty, default| Pin { name: name.into(), ty, default };
        let mut i: Vec<Pin> = inputs.iter().map(|(n, v)| pin(n, v.pin_type(), *v)).collect();
        let mut o: Vec<Pin> = outputs.iter().map(|(n, t)| pin(n, *t, Value::zero(*t))).collect();
        if exec {
            i.insert(0, pin("run", PinType::Exec, Value::Nil));
            o.insert(0, pin("then", PinType::Exec, Value::Nil));
        }
        ChipDef { id: id.into(), inputs: i, outputs: o, run: f }
    }
    /// A chip computing outputs from inputs, with no side effects. An input defaulting to
    /// [`Value::Nil`] accepts any type.
    pub fn pure(id: &str, inputs: &[(&str, Value)], outputs: &[(&str, PinType)], f: impl Fn(&mut ChipCtx, &[Value], &mut [Value]) + Send + Sync + 'static) -> Self {
        Self::new(id, false, inputs, outputs, Arc::new(f))
    }
    /// A chip that does something when its `run` pin fires.
    pub fn action(id: &str, inputs: &[(&str, Value)], outputs: &[(&str, PinType)], f: impl Fn(&mut ChipCtx, &[Value], &mut [Value]) + Send + Sync + 'static) -> Self {
        Self::new(id, true, inputs, outputs, Arc::new(f))
    }
}
impl Value {
    pub fn pin_type(self) -> PinType {
        match self {
            Value::Nil => PinType::Any,
            Value::Bool(_) => PinType::Bool,
            Value::Int(_) => PinType::Int,
            Value::Float(_) => PinType::Float,
            Value::Vec3(_) => PinType::Vec3,
            Value::Color(_) => PinType::Color,
            Value::Quat(_) => PinType::Quat,
            Value::Str(_) => PinType::Str,
            Value::Entity(_) => PinType::Entity,
            Value::Solid(_) => PinType::Solid,
        }
    }
}

/// Turns the text of a `.shader` file into WGSL. The renderer does not depend on circuits, so it gets this
/// from the runtime. Exported games do without, since their files are WGSL already.
pub struct ShaderCompiler(pub fn(&mut World, &str) -> Result<String, String>);

/// Chips added by game code, on top of the built-in ones.
#[derive(Default)]
pub struct ChipRegistry {
    pub chips: Vec<ChipDef>,
    /// Bumped on change so circuits recompile.
    pub version: u32,
}
impl ChipRegistry {
    pub fn add(&mut self, c: ChipDef) {
        self.chips.retain(|o| o.id != c.id);
        self.chips.push(c);
        self.version += 1;
    }
}
