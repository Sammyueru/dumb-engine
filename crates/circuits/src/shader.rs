//! Shader circuits: the same graphs, but compiled to WGSL, which runs for every pixel or corner of a mesh.
//!
//! The result is a few functions that the renderer puts into its own shader, see `shader.wgsl` there.

use crate::{compile::*, graph::*, library::*};
use dumb_engine::{PinType as T, Value as V, *};
use std::{collections::{HashMap, HashSet}, fmt::Write, sync::Arc};

pub const OUTPUT: &str = "surface.output";

/// How a chip is written in WGSL. `$0` is its first input, `$T` the type that its `Any` pins have.
struct Code {
    id: &'static str,
    inputs: &'static [(&'static str, V)],
    outputs: &'static [(&'static str, T, &'static str)],
    /// Reads a texture, which only works for pixels.
    pixels: bool,
}

const F0: V = V::Float(0.0);
const F1: V = V::Float(1.0);
const V0: V = V::Vec3(Vec3::ZERO);
const NO: V = V::Bool(false);
const AB: &[(&str, V)] = &[("a", V::Nil), ("b", V::Nil)];
const X: &[(&str, V)] = &[("x", V::Nil)];
const VEC: &[(&str, V)] = &[("v", V0)];
const VECS: &[(&str, V)] = &[("a", V0), ("b", V0)];
const POINT: &[(&str, V)] = &[("point", V0), ("scale", F1)];

macro_rules! codes {
    () => { false };
    (pixels) => { true };
    ($($id:literal $inputs:expr => $($out:literal $ty:ident $code:literal),+ $(; $pixels:ident)?)*) => {
        &[$(Code { id: $id, inputs: $inputs, outputs: &[$(($out, T::$ty, $code)),+], pixels: codes!($($pixels)?) }),*]
    };
}

const CODES: &[Code] = codes! {
    "surface.position" &[] => "world" Vec3 "s.position", "local" Vec3 "s.local"
    "surface.normal" &[] => "normal" Vec3 "s.normal"
    "surface.uv" &[] => "uv" Vec3 "vec3f(s.uv, 0.0)", "u" Float "s.uv.x", "v" Float "s.uv.y"
    "surface.view" &[] => "direction" Vec3 "s.view", "distance" Float "distance(view.eye.xyz, s.position)"
    "surface.rim" &[("power", V::Float(3.0))] => "out" Float "pow(clamp(1.0 - dot(s.normal, s.view), 0.0, 1.0), max($0, 0.01))"
    "surface.color" &[] => "color" Color "s.color", "alpha" Float "s.color.a"; pixels
    "texture.sample" &[("uv", V0)] => "color" Color "textureSample(tex, samp, $0.xy)", "alpha" Float "textureSample(tex, samp, $0.xy).a"; pixels
    "time.elapsed" &[] => "seconds" Float "view.sky.w"
    "math.add" AB => "out" Any "$0 + $1"
    "math.subtract" AB => "out" Any "$0 - $1"
    "math.multiply" AB => "out" Any "$0 * $1"
    "math.divide" AB => "out" Any "select($0 / $1, $T(0.0), $1 == $T(0.0))"
    "math.modulo" AB => "out" Any "select($0 - abs($1) * floor($0 / abs($1)), $T(0.0), $1 == $T(0.0))"
    "math.min" AB => "out" Any "min($0, $1)"
    "math.max" AB => "out" Any "max($0, $1)"
    "math.lerp" &[("a", V::Nil), ("b", V::Nil), ("t", F0)] => "out" Any "mix($0, $1, $T($2))"
    "math.clamp" &[("x", V::Nil), ("min", F0), ("max", F1)] => "out" Any "max(min($0, $T($2)), $T($1))"
    "math.smoothstep" &[("x", F0), ("min", F0), ("max", F1)] => "out" Float "c_smooth($0, $1, $2)"
    "math.power" &[("x", F0), ("exponent", V::Float(2.0))] => "out" Float "pow(max($0, 0.000001), $1)"
    "math.fraction" X => "out" Any "fract($0)"
    "math.abs" X => "out" Any "abs($0)"
    "math.negate" X => "out" Any "-$0"
    "math.floor" X => "out" Any "floor($0)"
    "math.round" X => "out" Any "floor($0 + 0.5)"
    "math.sqrt" X => "out" Any "sqrt(max($0, $T(0.0)))"
    "math.sin" X => "out" Any "sin($0)"
    "math.cos" X => "out" Any "cos($0)"
    "logic.equal" AB => "out" Bool "all($0 == $1)"
    "logic.less" &[("a", F0), ("b", F0)] => "out" Bool "$0 < $1"
    "logic.greater" &[("a", F0), ("b", F0)] => "out" Bool "$0 > $1"
    "logic.and" &[("a", NO), ("b", NO)] => "out" Bool "$0 && $1"
    "logic.or" &[("a", NO), ("b", NO)] => "out" Bool "$0 || $1"
    "logic.not" &[("a", NO)] => "out" Bool "!$0"
    "logic.select" &[("condition", NO), ("true", V::Nil), ("false", V::Nil)] => "out" Any "select($2, $1, $0)"
    "vec.make" &[("x", F0), ("y", F0), ("z", F0)] => "out" Vec3 "vec3f($0, $1, $2)"
    "vec.split" VEC => "x" Float "$0.x", "y" Float "$0.y", "z" Float "$0.z"
    "vec.length" VEC => "out" Float "length($0)"
    "vec.normalize" VEC => "out" Vec3 "$0 / max(length($0), 0.000001)"
    "vec.distance" VECS => "out" Float "distance($0, $1)"
    "vec.dot" VECS => "out" Float "dot($0, $1)"
    "vec.cross" VECS => "out" Vec3 "cross($0, $1)"
    "color.make" &[("red", F0), ("green", F0), ("blue", F0), ("alpha", F1)] => "out" Color "vec4f($0, $1, $2, $3)"
    "color.split" &[("color", V::Color(Color::WHITE))] => "red" Float "$0.r", "green" Float "$0.g", "blue" Float "$0.b", "alpha" Float "$0.a"
    "color.hue" &[("hue", F0), ("saturation", F1), ("value", F1)] => "out" Color "vec4f(c_hue($0, $1, $2), 1.0)"
    "noise.smooth" POINT => "out" Float "c_noise($0 * $1)"
    "noise.clouds" POINT => "out" Float "c_clouds($0 * $1)"
    "noise.cells" POINT => "distance" Float "c_cells($0 * $1).x", "random" Float "c_cells($0 * $1).y"
};

/// What chips call. The hash is Dave Hoskins' "hash without sine", which is the same on every graphics card.
const HELPERS: &str = "
fn c_smooth(x: f32, lo: f32, hi: f32) -> f32 {
    let t = clamp((x - lo) / select(hi - lo, 0.000001, hi == lo), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
fn c_hue(h: f32, s: f32, v: f32) -> vec3f {
    let k = clamp(abs(fract(vec3f(h, h + 0.6666667, h + 0.3333333)) * 6.0 - 3.0) - 1.0, vec3f(0.0), vec3f(1.0));
    return v * mix(vec3f(1.0), k, s);
}
fn c_hash(p: vec3f) -> vec3f {
    var q = fract(p * vec3f(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.xxy + q.yxx) * q.zyx);
}
fn c_noise(p: vec3f) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let e = vec2f(0.0, 1.0);
    let a = mix(c_hash(i + e.xxx).x, c_hash(i + e.yxx).x, u.x);
    let b = mix(c_hash(i + e.xyx).x, c_hash(i + e.yyx).x, u.x);
    let c = mix(c_hash(i + e.xxy).x, c_hash(i + e.yxy).x, u.x);
    let d = mix(c_hash(i + e.xyy).x, c_hash(i + e.yyy).x, u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}
fn c_clouds(p: vec3f) -> f32 {
    return (c_noise(p) * 8.0 + c_noise(p * 2.03 + 17.0) * 4.0 + c_noise(p * 4.01 + 31.0) * 2.0 + c_noise(p * 8.05 + 47.0)) / 15.0;
}
fn c_cells(p: vec3f) -> vec2f {
    let i = floor(p);
    var best = vec2f(9.0, 0.0);
    for (var k = 0; k < 27; k++) {
        let c = i + vec3f(f32(k % 3), f32(k / 3 % 3), f32(k / 9)) - 1.0;
        let h = c_hash(c);
        let d = distance(p, c + h);
        if (d < best.x) { best = vec2f(d, h.x); }
    }
    return best;
}
";

/// Inputs of the output chip that are left alone keep what the MeshRenderer says.
const OUTPUTS: [(&str, T, &str); 6] = [
    ("color", T::Color, "s.color"),
    ("alpha", T::Float, "s.color.a"),
    ("metallic", T::Float, "s.params.x"),
    ("roughness", T::Float, "s.params.y"),
    ("emissive", T::Color, "vec4f(s.color.rgb * s.params.z, 1.0)"),
    ("offset", T::Vec3, "vec3f(0.0)"),
];

pub(crate) fn chips() -> Vec<Chip> {
    let pin = |name: &str, ty, default| Pin { name: name.into(), ty, default };
    let chip = |id: &str, inputs, outputs| Chip { def: ChipDef { id: id.into(), inputs, outputs, run: Arc::new(|_, _, _| {}) }, special: Special::None };
    let mut v = vec![chip(OUTPUT, OUTPUTS.iter().map(|o| pin(o.0, o.1, V::Nil)).collect(), vec![])];
    v.extend(CODES.iter().map(|c| {
        let inputs = c.inputs.iter().map(|(n, v)| pin(n, v.pin_type(), *v)).collect();
        chip(c.id, inputs, c.outputs.iter().map(|(n, t, _)| pin(n, *t, V::zero(*t))).collect())
    }));
    v
}

fn name(t: T) -> &'static str {
    match t {
        T::Bool => "bool",
        T::Vec3 => "vec3f",
        T::Color => "vec4f",
        _ => "f32",
    }
}

/// The type for calculating with several, as `num` does it for normal circuits.
fn widest(t: impl Iterator<Item = T>) -> T {
    let rank = |t: &T| match t {
        T::Vec3 => 2,
        T::Color => 1,
        _ => 0,
    };
    t.max_by_key(rank).filter(|t| rank(t) > 0).unwrap_or(T::Float)
}

/// `spread` puts a number into all four parts of a colour, for calculating. As a colour it is opaque grey.
fn convert(e: &str, from: T, to: T, spread: bool) -> String {
    match (from, to) {
        _ if name(from) == name(to) => e.into(),
        (T::Vec3 | T::Color, T::Bool) => format!("any({e} != {}(0.0))", name(from)),
        (_, T::Bool) => format!("({e} != 0.0)"),
        (T::Bool, _) => convert(&format!("select(0.0, 1.0, {e})"), T::Float, to, spread),
        (T::Vec3, T::Color) => format!("vec4f({e}, 1.0)"),
        (T::Vec3 | T::Color, T::Float) => format!("{e}.x"),
        (T::Color, _) => format!("{e}.rgb"),
        (_, T::Color) if !spread => format!("vec4f(vec3f({e}), 1.0)"),
        (_, t) => format!("{}({e})", name(t)),
    }
}

struct Writer<'a> {
    g: &'a Graph,
    problems: Vec<Problem>,
    /// For the pixels, or for moving the mesh.
    pixels: bool,
    code: String,
    /// The type of `Any` pins of the chips that are written already.
    done: HashMap<u32, T>,
    open: HashSet<u32>,
}

impl Writer<'_> {
    fn problem(&mut self, chip: u32, message: impl Into<String>) {
        self.problems.push(Problem { chip, message: message.into() });
    }

    /// A number as WGSL, and its type.
    fn constant(&mut self, chip: u32, v: V) -> (String, T) {
        let mut f = |f: f32| {
            if !f.is_finite() {
                self.problems.push(Problem { chip, message: "numbers in shaders cannot be infinite".into() });
            }
            format!("{f:?}f")
        };
        match v {
            V::Bool(b) => (b.to_string(), T::Bool),
            V::Vec3(v) => (format!("vec3f({}, {}, {})", f(v.x), f(v.y), f(v.z)), T::Vec3),
            V::Color(Color([r, g, b, a])) => (format!("vec4f({}, {}, {}, {})", f(r), f(g), f(b), f(a)), T::Color),
            V::Nil | V::Int(_) | V::Float(_) => (f(v.float()), T::Float),
            V::Quat(_) | V::Str(_) | V::Entity(_) | V::Solid(_) => {
                self.problem(chip, "shaders only know numbers, vectors, colours and yes or no");
                ("0.0f".into(), T::Float)
            }
        }
    }

    fn wire(&self, id: u32, pin: &str) -> Option<(u32, String)> {
        self.g.wires.iter().find(|w| w.to == (id, pin.to_string())).map(|w| w.from.clone())
    }

    /// What an input gets, and its type. `None` if nothing was connected or typed in.
    fn input(&mut self, w: &mut World, id: u32, pin: &str, ty: T) -> Option<(String, T)> {
        if let Some((from, out)) = self.wire(id, pin) {
            return Some(self.output(w, from, &out));
        }
        let text = self.g.nodes[&id].literals.get(pin)?;
        let Some(v) = parse_value(w, ty, text) else {
            self.problem(id, format!("{pin}: cannot read {text:?} as {ty:?}"));
            return None;
        };
        Some(self.constant(id, v))
    }

    /// The name of an output, after writing the chip and all that it needs.
    fn output(&mut self, w: &mut World, id: u32, pin: &str) -> (String, T) {
        let g = self.g;
        let chip = &g.nodes[&id].chip;
        if let Some(var) = chip.strip_prefix("var.get:") {
            // Values that never change, so that a number used in several places has one place.
            let v = g.vars.iter().find(|v| v.name == var).expect("found by the library");
            let value = if v.initial.is_empty() { None } else { parse_value(w, v.ty, &v.initial) };
            return self.constant(id, value.unwrap_or(V::zero(v.ty)));
        }
        let c = CODES.iter().find(|c| c.id == chip).expect("found by the library");
        let i = c.outputs.iter().position(|o| o.0 == pin).expect("wires are checked");
        if !self.done.contains_key(&id) {
            if !self.open.insert(id) {
                self.problem(id, "this chip depends on its own output");
                return ("0.0f".into(), T::Float);
            }
            self.write(w, id, c);
            self.open.remove(&id);
        }
        let ty = c.outputs[i].1;
        (format!("c{id}_{i}"), if ty == T::Any { self.done[&id] } else { ty })
    }

    fn write(&mut self, w: &mut World, id: u32, c: &Code) {
        if c.pixels && !self.pixels {
            self.problem(id, "this chip works for the look of the surface, but not for its offset");
        }
        let mut inputs = vec![];
        for (pin, default) in c.inputs {
            let v = self.input(w, id, pin, default.pin_type());
            inputs.push(v.unwrap_or_else(|| self.constant(id, *default)));
        }
        let any = widest(inputs.iter().zip(c.inputs).filter(|(_, p)| p.1 == V::Nil).map(|(i, _)| i.1));
        self.done.insert(id, any);
        // Names for the inputs: constant calculations that go wrong, such as 1 / 0, would be errors.
        for (k, ((e, from), (_, default))) in inputs.iter().zip(c.inputs).enumerate() {
            let is_any = *default == V::Nil;
            let to = if is_any { any } else { default.pin_type() };
            let _ = writeln!(self.code, "    let i{id}_{k}: {} = {};", name(to), convert(e, *from, to, is_any));
        }
        for (k, (_, ty, code)) in c.outputs.iter().enumerate() {
            let mut code = code.replace("$T", name(any));
            (0..inputs.len()).for_each(|n| code = code.replace(&format!("${n}"), &format!("i{id}_{n}")));
            let ty = if *ty == T::Any { any } else { *ty };
            let _ = writeln!(self.code, "    let c{id}_{k}: {} = {code};", name(ty));
        }
    }
}

/// Compiles a shader circuit to WGSL.
pub fn compile_shader(w: &mut World, g: &Graph) -> Result<String, Vec<Problem>> {
    let (chips, mut problems) = find_chips(w, &Library::shaders(), g);
    problems.extend(check_wires(g, &chips));
    let mut ends = g.nodes.iter().filter(|n| n.1.chip == OUTPUT).map(|n| *n.0);
    let end = ends.next();
    problems.extend(ends.map(|chip| Problem { chip, message: format!("there can only be one {OUTPUT}") }));
    let Some(end) = end else {
        problems.push(Problem { chip: 0, message: format!("a shader needs the chip {OUTPUT}") });
        return Err(problems);
    };
    if !problems.is_empty() {
        return Err(problems);
    }

    let mut out = String::new();
    for pixels in [true, false] {
        let mut wr = Writer { g, problems: vec![], pixels, code: String::new(), done: HashMap::new(), open: HashSet::new() };
        let mut value = |i: usize| {
            let (pin, ty, default) = OUTPUTS[i];
            wr.input(w, end, pin, ty).map(|(e, from)| convert(&e, from, ty, false)).unwrap_or(default.into())
        };
        if pixels {
            let v: [String; 5] = std::array::from_fn(&mut value);
            let _ = write!(
                out,
                "{HELPERS}const TRANSPARENT = {};\nfn custom_look(s: Surf) -> Look {{\n{}    return Look(vec4f({}.rgb, {}), {}, {}, {}.rgb);\n}}\n",
                v[1] != OUTPUTS[1].2, wr.code, v[0], v[1], v[2], v[3], v[4]
            );
        } else {
            let v = value(5);
            let _ = write!(out, "const DISPLACES = {};\nfn custom_offset(s: Surf) -> vec3f {{\n{}    return {v};\n}}\n", v != OUTPUTS[5].2, wr.code);
        }
        problems.append(&mut wr.problems);
    }
    problems.dedup();
    if problems.is_empty() { Ok(out) } else { Err(problems) }
}

/// Compiles the text of a `.shader` file.
pub fn shader_text(w: &mut World, text: &str) -> Result<String, String> {
    compile_shader(w, &Graph::parse(text)?).map_err(|p| describe(&p))
}
