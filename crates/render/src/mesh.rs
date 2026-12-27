//! Mesh data: built-in primitives, glTF import and the baked `.dmesh` format.

use dumb_engine::*;

/// 24 bytes: quantised normal, half-float UV, 8-bit colour.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [i8; 4],
    pub uv: [u16; 2],
    /// Linear, so dark values band slightly; fine for tints.
    pub color: [u8; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Encoded PNG/JPEG from the model file, used when the renderer component sets no texture.
    pub texture: Option<Vec<u8>>,
}

pub fn f32_to_f16(v: f32) -> u16 {
    let b = v.to_bits();
    let sign = (b >> 16 & 0x8000) as u16;
    let e = (b >> 23 & 0xff) as i32 - 112;
    let m = b & 0x7f_ffff;
    match e {
        ..-10 => sign,
        -10..=0 => {
            let m = m | 0x80_0000;
            let shift = 14 - e;
            sign | ((m + (1 << (shift - 1))) >> shift) as u16
        }
        1..=30 => sign | (((e as u32) << 10 | m >> 13) + (m >> 12 & 1)).min(0x7bff) as u16,
        // Clamp instead of producing infinity.
        _ => sign | 0x7bff,
    }
}

impl Vertex {
    pub fn new(p: Vec3, n: Vec3, uv: Vec2) -> Self {
        let n = n.normalize_or(Vec3::Y) * 127.0;
        Vertex {
            pos: p.to_array(),
            normal: [n.x.round() as i8, n.y.round() as i8, n.z.round() as i8, 0],
            uv: [f32_to_f16(uv.x), f32_to_f16(uv.y)],
            color: [255; 4],
        }
    }
}

pub const BUILTIN: [&str; 5] = ["builtin:cube", "builtin:sphere", "builtin:plane", "builtin:cylinder", "builtin:capsule"];

impl MeshData {
    /// All built-ins fit a unit cube, except the capsule which is two units tall.
    pub fn builtin(name: &str) -> Option<MeshData> {
        let mut m = MeshData::default();
        match name {
            "builtin:cube" => {
                for (n, u) in [(Vec3::X, Vec3::NEG_Z), (Vec3::NEG_X, Vec3::Z), (Vec3::Y, Vec3::X), (Vec3::NEG_Y, Vec3::X), (Vec3::Z, Vec3::X), (Vec3::NEG_Z, Vec3::NEG_X)] {
                    m.quad(n * 0.5, u, n.cross(u), n);
                }
            }
            "builtin:plane" => m.quad(Vec3::ZERO, Vec3::X, Vec3::NEG_Z, Vec3::Y),
            "builtin:sphere" => m.lathe(&arc(0.5, 0.0, 16, -1.0, 1.0), 32),
            "builtin:capsule" => {
                let mut p = arc(0.5, -0.5, 8, -1.0, 0.0);
                p.extend(arc(0.5, 0.5, 8, 0.0, 1.0));
                m.lathe(&p, 32)
            }
            "builtin:cylinder" => {
                let (a, b) = (vec2(0.5, -0.5), vec2(0.5, 0.5));
                m.lathe(&[(vec2(0.0, -0.5), Vec2::NEG_Y), (a, Vec2::NEG_Y), (a, Vec2::X), (b, Vec2::X), (b, Vec2::Y), (vec2(0.0, 0.5), Vec2::Y)], 32)
            }
            _ => return None,
        }
        Some(m)
    }

    fn quad(&mut self, c: Vec3, u: Vec3, v: Vec3, n: Vec3) {
        let b = self.vertices.len() as u32;
        for (x, y) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
            self.vertices.push(Vertex::new(c + u * x + v * y, n, vec2(x + 0.5, 0.5 - y)));
        }
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| b + i));
    }

    /// Revolves a bottom-to-top profile of (point, normal) around Y.
    fn lathe(&mut self, profile: &[(Vec2, Vec2)], sides: u32) {
        for (i, (p, n)) in profile.iter().enumerate() {
            for s in 0..=sides {
                let t = s as f32 / sides as f32;
                let (sin, cos) = (t * std::f32::consts::TAU).sin_cos();
                let uv = vec2(t, 1.0 - i as f32 / (profile.len() - 1) as f32);
                self.vertices.push(Vertex::new(vec3(p.x * cos, p.y, -p.x * sin), vec3(n.x * cos, n.y, -n.x * sin), uv));
            }
        }
        for i in 0..profile.len() as u32 - 1 {
            // Hard edges repeat a point with another normal; there is no surface between them.
            if profile[i as usize].0 == profile[i as usize + 1].0 {
                continue;
            }
            for s in 0..sides {
                let a = i * (sides + 1) + s;
                let b = a + sides + 1;
                if profile[i as usize].0.x > 0.0 {
                    self.indices.extend([a, a + 1, b + 1]);
                }
                if profile[i as usize + 1].0.x > 0.0 {
                    self.indices.extend([a, b + 1, b]);
                }
            }
        }
    }

    pub fn positions(&self) -> Vec<Vec3> {
        self.vertices.iter().map(|v| v.pos.into()).collect()
    }

    /// Centre and radius of a bounding sphere.
    pub fn bounds(&self) -> (Vec3, f32) {
        let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for v in &self.vertices {
            lo = lo.min(v.pos.into());
            hi = hi.max(v.pos.into());
        }
        if self.vertices.is_empty() {
            return (Vec3::ZERO, 0.0);
        }
        let c = (lo + hi) / 2.0;
        (c, self.vertices.iter().map(|v| c.distance(v.pos.into())).fold(0.0, f32::max))
    }

    /// Distance along `dir` to the first triangle hit, in mesh space.
    pub fn raycast(&self, o: Vec3, dir: Vec3) -> Option<f32> {
        let p = |i: u32| Vec3::from(self.vertices[i as usize].pos);
        self.indices
            .chunks_exact(3)
            .filter_map(|t| {
                let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
                let (e1, e2) = (b - a, c - a);
                let h = dir.cross(e2);
                let det = e1.dot(h);
                if det.abs() < 1e-12 {
                    return None;
                }
                let s = (o - a) / det;
                let u = s.dot(h);
                let q = s.cross(e1);
                let v = dir.dot(q);
                let t = e2.dot(q);
                (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some(t)
            })
            .min_by(f32::total_cmp)
    }

    // ---- .dmesh --------------------------------------------------------------------------------

    const MAGIC: &[u8; 8] = b"DMESH\0\0\x01";

    /// Little-endian: magic, three counts, vertices, indices (u16 when they fit), texture bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let tex = self.texture.as_deref().unwrap_or(&[]);
        let mut o = Self::MAGIC.to_vec();
        for n in [self.vertices.len(), self.indices.len(), tex.len()] {
            o.extend((n as u32).to_le_bytes());
        }
        o.extend(bytemuck::cast_slice::<_, u8>(&self.vertices));
        if self.vertices.len() <= 65536 {
            self.indices.iter().for_each(|i| o.extend((*i as u16).to_le_bytes()));
        } else {
            self.indices.iter().for_each(|i| o.extend(i.to_le_bytes()));
        }
        o.extend(tex);
        o
    }

    fn from_bytes(b: &[u8]) -> Option<MeshData> {
        let b = b.strip_prefix(Self::MAGIC)?;
        let n = |i: usize| Some(u32::from_le_bytes(b.get(i * 4..i * 4 + 4)?.try_into().ok()?) as usize);
        let (vn, inn, tn) = (n(0)?, n(1)?, n(2)?);
        let isz = if vn <= 65536 { 2 } else { 4 };
        let vb = b.get(12..12 + vn.checked_mul(24)?)?;
        let ib = b.get(12 + vb.len()..12 + vb.len() + inn.checked_mul(isz)?)?;
        let tb = b.get(12 + vb.len() + ib.len()..)?.get(..tn)?;
        let mut vertices = vec![bytemuck::Zeroable::zeroed(); vn];
        bytemuck::cast_slice_mut(&mut vertices).copy_from_slice(vb);
        let indices: Vec<u32> = if isz == 2 {
            ib.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]) as u32).collect()
        } else {
            ib.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
        };
        indices.iter().all(|i| (*i as usize) < vn).then(|| MeshData { vertices, indices, texture: (tn > 0).then(|| tb.to_vec()) })
    }

    /// Loads a mesh by asset path: built-in, baked, or (with the `gltf` feature) a glTF file.
    pub fn load(w: &World, path: &str) -> Result<MeshData, String> {
        if path.starts_with("builtin:") {
            return Self::builtin(path).ok_or_else(|| format!("no built-in mesh {path:?}"));
        }
        let b = w.read_asset(path).ok_or("cannot read file")?;
        Self::decode(&b, &|uri| {
            let dir = path.rsplit_once('/').map_or(String::new(), |d| format!("{}/", d.0));
            w.read_asset(&format!("{dir}{uri}"))
        })
    }

    /// Decodes baked or glTF bytes. `read` resolves files next to a `.gltf`.
    pub fn decode(b: &[u8], read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<MeshData, String> {
        if b.starts_with(&Self::MAGIC[..5]) {
            return Self::from_bytes(b).ok_or("damaged mesh".into());
        }
        #[cfg(feature = "gltf")]
        return import_gltf(b, read);
        #[cfg(not(feature = "gltf"))]
        {
            let _ = read;
            Err("not a baked mesh, and this build cannot import glTF".into())
        }
    }
}

fn arc(r: f32, y: f32, n: usize, from: f32, to: f32) -> Vec<(Vec2, Vec2)> {
    (0..=n)
        .map(|i| {
            let a = (from + (to - from) * i as f32 / n as f32) * std::f32::consts::FRAC_PI_2;
            // Exactly zero at the poles, so lathe() drops the degenerate triangles there.
            let x = if a.abs() > 1.5707 { 0.0 } else { a.cos() };
            let d = vec2(x, a.sin());
            (d * r + vec2(0.0, y), d)
        })
        .collect()
}

/// Flattens the default scene into one mesh. Base colours become vertex colours; the first base
/// colour texture is kept. Skins, animations and further textures are not imported.
#[cfg(feature = "gltf")]
fn import_gltf(b: &[u8], read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<MeshData, String> {
    let g = gltf::Gltf::from_slice(b).map_err(|e| format!("glTF: {e}"))?;
    let uri = |u: &str| match u.strip_prefix("data:") {
        Some(d) => base64(d.split_once("base64,")?.1),
        None => read(u),
    };
    let mut buffers = vec![];
    for buf in g.buffers() {
        buffers.push(match buf.source() {
            gltf::buffer::Source::Bin => g.blob.clone().ok_or("glTF: missing binary chunk")?,
            gltf::buffer::Source::Uri(u) => uri(u).ok_or_else(|| format!("glTF: cannot read {u}"))?,
        });
    }
    let mut out = MeshData::default();
    let scene = g.default_scene().or_else(|| g.scenes().next()).ok_or("glTF: no scene")?;
    let mut stack: Vec<(gltf::Node, Mat4)> = scene.nodes().map(|n| (n, Mat4::IDENTITY)).collect();
    while let Some((node, parent)) = stack.pop() {
        let m = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        stack.extend(node.children().map(|c| (c, m)));
        let nm = Mat3::from_mat4(m).inverse().transpose();
        let flip = m.determinant() < 0.0;
        for p in node.mesh().iter().flat_map(|x| x.primitives()) {
            if p.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let r = p.reader(|b| buffers.get(b.index()).map(|v| &v[..]));
            let pos: Vec<Vec3> = r.read_positions().ok_or("glTF: primitive without positions")?.map(|p| m.transform_point3(p.into())).collect();
            let idx: Vec<u32> = r.read_indices().map_or_else(|| (0..pos.len() as u32).collect(), |i| i.into_u32().collect());
            if idx.iter().any(|i| *i as usize >= pos.len()) {
                return Err("glTF: index out of range".into());
            }
            let normals: Vec<Vec3> = match r.read_normals() {
                Some(n) => n.map(|n| nm * Vec3::from(n)).collect(),
                None => {
                    let mut n = vec![Vec3::ZERO; pos.len()];
                    for t in idx.chunks_exact(3) {
                        let [a, b, c] = [t[0], t[1], t[2]].map(|i| pos[i as usize]);
                        let f = (b - a).cross(c - a) * if flip { -1.0 } else { 1.0 };
                        t.iter().for_each(|i| n[*i as usize] += f);
                    }
                    n
                }
            };
            let mut uvs = r.read_tex_coords(0).map(|t| t.into_f32());
            let pbr = p.material().pbr_metallic_roughness();
            let color = pbr.base_color_factor().map(|c| (c * 255.0).round() as u8);
            if let (None, Some(t)) = (&out.texture, pbr.base_color_texture()) {
                out.texture = match t.texture().source().source() {
                    gltf::image::Source::View { view, .. } => {
                        buffers.get(view.buffer().index()).and_then(|b| b.get(view.offset()..view.offset() + view.length())).map(<[u8]>::to_vec)
                    }
                    gltf::image::Source::Uri { uri: u, .. } => uri(u),
                };
            }
            let base = out.vertices.len() as u32;
            for (p, n) in pos.iter().zip(&normals) {
                let uv = uvs.as_mut().and_then(|u| u.next()).unwrap_or_default();
                out.vertices.push(Vertex { color, ..Vertex::new(*p, *n, uv.into()) });
            }
            for t in idx.chunks_exact(3) {
                out.indices.extend(if flip { [t[0], t[2], t[1]] } else { [t[0], t[1], t[2]] }.map(|i| base + i));
            }
        }
    }
    if out.vertices.is_empty() { Err("glTF: no triangles".into()) } else { Ok(out) }
}

#[cfg(feature = "gltf")]
fn base64(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut bits) = (vec![], 0u32, 0);
    for c in s.bytes().filter(|c| *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_face_outwards_and_roundtrip() {
        for n in BUILTIN {
            let m = MeshData::builtin(n).unwrap();
            for t in m.indices.chunks_exact(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from(m.vertices[i as usize].pos));
                let v = m.vertices[t[0] as usize].normal;
                let f = (b - a).cross(c - a);
                assert!(f.length() > 1e-7, "{n}: degenerate triangle");
                assert!(f.dot(vec3(v[0] as f32, v[1] as f32, v[2] as f32)) > 0.0, "{n}: inside out");
            }
            assert_eq!(MeshData::decode(&m.to_bytes(), &|_| None).unwrap(), m);
        }
        let mut b = MeshData::builtin("builtin:cube").unwrap().to_bytes();
        b.truncate(100);
        assert!(MeshData::decode(&b, &|_| None).is_err());
    }

    #[test]
    fn half_floats() {
        for (f, h) in [(0.0, 0), (1.0, 0x3c00), (-2.0, 0xc000), (0.5, 0x3800), (65504.0, 0x7bff), (1e9, 0x7bff), (5.960_464_5e-8, 1), (0.333_251_95, 0x3555)] {
            assert_eq!(f32_to_f16(f), h, "{f}");
        }
    }

    #[test]
    fn raycast_hits_front() {
        let m = MeshData::builtin("builtin:sphere").unwrap();
        assert!((m.raycast(vec3(0.0, 0.0, 3.0), Vec3::NEG_Z).unwrap() - 2.5).abs() < 0.01);
        assert!(m.raycast(vec3(2.0, 0.0, 3.0), Vec3::NEG_Z).is_none());
    }
}
