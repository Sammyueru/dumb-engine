//! Bytes in and out. Everything read here may come from an attacker: reading never panics, never
//! allocates more than what was received, and refuses values that would break something later (such as
//! NaN in physics).

use dumb_engine::*;

#[derive(Debug, PartialEq)]
pub struct Bad;
pub type Read<T> = Result<T, Bad>;

#[derive(Clone, Copy)]
pub struct Reader<'a>(pub &'a [u8]);
impl<'a> Reader<'a> {
    pub fn take(&mut self, n: usize) -> Read<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n).ok_or(Bad)?;
        self.0 = b;
        Ok(a)
    }
    fn array<const N: usize>(&mut self) -> Read<[u8; N]> {
        Ok(self.take(N)?.try_into().unwrap())
    }
    pub fn u8(&mut self) -> Read<u8> {
        Ok(self.array::<1>()?[0])
    }
    pub fn u16(&mut self) -> Read<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    pub fn u32(&mut self) -> Read<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    pub fn u64(&mut self) -> Read<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    pub fn f32(&mut self) -> Read<f32> {
        Some(f32::from_le_bytes(self.array()?)).filter(|f| f.is_finite()).ok_or(Bad)
    }
    /// Small numbers take one byte.
    pub fn var(&mut self) -> Read<u32> {
        let mut v = 0u32;
        for i in 0..5 {
            let b = self.u8()?;
            if i == 4 && b > 15 {
                return Err(Bad);
            }
            v |= ((b & 127) as u32) << (7 * i);
            if b < 128 {
                return Ok(v);
            }
        }
        Err(Bad)
    }
    pub fn bytes(&mut self, max: usize) -> Read<&'a [u8]> {
        let n = self.var()? as usize;
        if n > max { Err(Bad) } else { self.take(n) }
    }
    pub fn str(&mut self, max: usize) -> Read<&'a str> {
        std::str::from_utf8(self.bytes(max)?).map_err(|_| Bad)
    }
}

pub trait Write {
    fn var(&mut self, v: u32);
    fn u32(&mut self, v: u32);
    fn bytes(&mut self, b: &[u8]);
}
impl Write for Vec<u8> {
    fn var(&mut self, mut v: u32) {
        while v > 127 {
            self.push(v as u8 | 128);
            v >>= 7;
        }
        self.push(v as u8);
    }
    fn u32(&mut self, v: u32) {
        self.extend(v.to_le_bytes())
    }
    fn bytes(&mut self, b: &[u8]) {
        self.var(b.len() as u32);
        self.extend(b)
    }
}

/// The longest text in a component.
const MAX_TEXT: usize = 2048;

/// Identifies the fields of a component, so that different versions of a game do not misread each other.
pub fn schema(i: &ComponentInfo) -> u32 {
    let mut s = String::new();
    for f in i.fields {
        s += f.name;
        s += &format!("{:?};", f.kind);
    }
    hash_name(&s) as u32
}

/// Writes the fields that differ from their defaults, preceded by a bit per field.
pub fn encode(w: &World, info: &ComponentInfo, raw: &[u8], entity: &dyn Fn(Entity) -> u32) -> Vec<u8> {
    let mut out = vec![0; info.fields.len().div_ceil(8)];
    for (i, f) in info.fields.iter().enumerate() {
        let r = f.offset..f.offset + f.kind.size();
        let b = &raw[r.clone()];
        if *b == info.default[r] {
            continue;
        }
        out[i / 8] |= 1 << (i % 8);
        let u = |i: usize| u32::from_ne_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        match f.kind {
            FieldKind::Bool => out.push(b[0]),
            FieldKind::I32 => out.var(((u(0) << 1) as i32 ^ (u(0) as i32 >> 31)) as u32),
            FieldKind::U32 | FieldKind::Enum(_) => out.var(u(0)),
            FieldKind::Str | FieldKind::Asset => {
                let s = w.str(Str(u(0)));
                out.bytes(&s.as_bytes()[..s.floor_char_boundary(MAX_TEXT)]);
            }
            FieldKind::Entity => out.var(entity(read_entity(b))),
            FieldKind::Quat => put_quat(&mut out, Quat::from_array(std::array::from_fn(|i| f32::from_bits(u(i))))),
            FieldKind::F32 | FieldKind::Vec2 | FieldKind::Vec3 | FieldKind::Vec4 | FieldKind::Color => {
                for i in 0..b.len() / 4 {
                    let v = f32::from_bits(u(i));
                    out.extend((if v.is_finite() { v } else { 0.0 }).to_le_bytes());
                }
            }
        }
    }
    out
}

/// The opposite of [`encode`]. `refs` receives fields that refer to entities, as (offset, number).
pub fn decode(w: &mut World, info: &ComponentInfo, r: &mut Reader, refs: &mut Vec<(usize, u32)>) -> Read<Box<[u8]>> {
    let mut raw = info.default.clone();
    let mask = r.take(info.fields.len().div_ceil(8))?;
    for (i, f) in info.fields.iter().enumerate() {
        if mask[i / 8] & 1 << (i % 8) == 0 {
            continue;
        }
        let b = &mut raw[f.offset..f.offset + f.kind.size()];
        match f.kind {
            FieldKind::Bool => b[0] = (r.u8()? != 0) as u8,
            FieldKind::I32 => {
                let v = r.var()?;
                b.copy_from_slice(&((v >> 1) as i32 ^ -((v & 1) as i32)).to_ne_bytes())
            }
            FieldKind::U32 => b.copy_from_slice(&r.var()?.to_ne_bytes()),
            FieldKind::Enum(names) => {
                let v = r.var()?;
                if v as usize >= names.len() {
                    return Err(Bad);
                }
                b.copy_from_slice(&v.to_ne_bytes())
            }
            FieldKind::Str | FieldKind::Asset => {
                let s = r.str(MAX_TEXT)?;
                b.copy_from_slice(&w.intern(s).0.to_ne_bytes())
            }
            FieldKind::Entity => {
                write_entity(b, Entity::NONE);
                refs.push((f.offset, r.var()?));
            }
            FieldKind::Quat => {
                let q = get_quat(r)?.to_array();
                b.chunks_exact_mut(4).zip(q).for_each(|(b, f)| b.copy_from_slice(&f.to_ne_bytes()))
            }
            FieldKind::F32 | FieldKind::Vec2 | FieldKind::Vec3 | FieldKind::Vec4 | FieldKind::Color => {
                for b in b.chunks_exact_mut(4) {
                    b.copy_from_slice(&r.f32()?.to_ne_bytes())
                }
            }
        }
    }
    Ok(raw)
}

/// The largest of the four numbers follows from the others, which are all below sqrt(1/2). 7 bytes, exact
/// to about 0.002 degrees.
fn put_quat(out: &mut Vec<u8>, q: Quat) {
    let q = if q.is_finite() && q.length_squared() > 1e-12 { q.normalize().to_array() } else { [0.0, 0.0, 0.0, 1.0] };
    let big = (0..4).max_by(|a, b| q[*a].abs().total_cmp(&q[*b].abs())).unwrap();
    out.push(big as u8);
    for (i, v) in q.iter().enumerate().filter(|(i, _)| *i != big) {
        let _ = i;
        let v = v * q[big].signum() * std::f32::consts::SQRT_2;
        out.extend(((v * 32767.0).round().clamp(-32767.0, 32767.0) as i16).to_le_bytes());
    }
}
fn get_quat(r: &mut Reader) -> Read<Quat> {
    let big = r.u8()? as usize;
    if big > 3 {
        return Err(Bad);
    }
    let mut q = [0.0; 4];
    for (_, v) in q.iter_mut().enumerate().filter(|(i, _)| *i != big) {
        *v = r.u16()? as i16 as f32 / 32767.0 / std::f32::consts::SQRT_2;
    }
    q[big] = (1.0 - q.iter().map(|v| v * v).sum::<f32>()).max(0.0).sqrt();
    let q = Quat::from_array(q);
    if q.length_squared() < 0.5 { Err(Bad) } else { Ok(q.normalize()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    component! {
        struct All {
            a: f32 = 1.0, b: i32 = 0, c: u32 = 7, d: bool = false, e: Vec2 = Vec2::ZERO, f: Vec3 = Vec3::ONE, g: Quat = Quat::IDENTITY,
            h: Color = Color::WHITE, i: Str = Str::EMPTY, j: Asset = Asset(Str::EMPTY), k: Entity = Entity::NONE, l: LightKind = LightKind(0),
        }
    }

    #[test]
    fn values_survive() {
        let mut w = World::new();
        let info = All::info();
        let raw = |v: All| unsafe { std::slice::from_raw_parts(&v as *const All as *const u8, size_of::<All>()) }.to_vec();
        assert_eq!(encode(&w, &info, &info.default, &|_| 0), [0, 0], "defaults take no space");
        let (i, j) = (w.intern("\u{e9}t\u{e9}"), w.asset("a.png"));
        let e = w.spawn(());
        let v = All { a: -2.5, b: -70000, c: u32::MAX, d: true, e: vec2(1.0, 2.0), f: vec3(1.0, 5.0, -3.0), g: Quat::from_rotation_y(2.5), h: Color::BLACK, i, j, k: e, l: LightKind(1) };
        let bytes = encode(&w, &info, &raw(v), &|x| if x == e { 9 } else { 0 });
        let mut refs = vec![];
        let mut r = Reader(&bytes);
        let mut back = decode(&mut w, &info, &mut r, &mut refs).unwrap();
        assert!(r.0.is_empty());
        assert_eq!(refs, [(std::mem::offset_of!(All, k), 9)]);
        write_entity(&mut back[refs[0].0..], e);
        let back: All = unsafe { std::ptr::read_unaligned(back.as_ptr() as *const All) };
        assert!(back.g.angle_between(v.g) < 1e-3, "{} {}", back.g, v.g);
        assert_eq!(All { g: v.g, ..back }, v);
        // Cut off anywhere, it is refused.
        for n in 0..bytes.len() {
            assert_eq!(decode(&mut w, &info, &mut Reader(&bytes[..n]), &mut vec![]), Err(Bad));
        }
    }

    #[test]
    fn rotations_and_numbers() {
        let mut x = 1u32;
        let mut rnd = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        for _ in 0..1000 {
            let q = Quat::from_xyzw(rnd(), rnd(), rnd(), rnd()).normalize();
            let mut b = vec![];
            put_quat(&mut b, q);
            assert!(get_quat(&mut Reader(&b)).unwrap().angle_between(q) < 2e-3);
        }
        for v in [0, 1, 127, 128, 16383, 16384, u32::MAX] {
            let mut b = vec![];
            b.var(v);
            assert_eq!(Reader(&b).var(), Ok(v));
        }
        assert_eq!(Reader(&[255; 9]).var(), Err(Bad));
        assert_eq!(Reader(&f32::NAN.to_le_bytes()).f32(), Err(Bad));
        assert_eq!(Reader(&[200, 1, 2]).bytes(1000), Err(Bad), "lengths are checked before anything is allocated");
    }
}
