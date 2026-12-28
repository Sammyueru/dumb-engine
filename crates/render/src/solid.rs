//! Turns the description of a model into triangles. See `dumb_engine::Solid`.

use crate::{MeshData, Skin, Vertex};
use dumb_engine::*;
use std::{
    collections::HashMap,
    f32::consts::{FRAC_PI_2, TAU},
};

/// More than this is a mistake, and would only fill the memory.
const MAX_VERTICES: usize = 4_000_000;
/// Cutting compares triangles with each other.
const MAX_CUT: usize = 20_000;
const MAX_BONES: usize = 4096;
/// Edges that turn by less than about 40 degrees look round.
const ROUND: f32 = 0.766;

#[derive(Clone, Copy)]
struct Point {
    pos: Vec3,
    normal: Vec3,
    uv: Vec2,
    color: [u8; 4],
    skin: Skin,
    /// The softness of joints, until the bones in the one it is in are known. Then it is spread over them.
    soft: f32,
    /// 0, or 1 + a texture.
    texture: u16,
}
fn point(pos: Vec3, normal: Vec3, uv: Vec2) -> Point {
    Point { pos, normal, uv, color: [255; 4], skin: stiff(0), soft: 0.0, texture: 0 }
}
/// Everything with one bone: 0 for the model itself, or 1 + its number.
fn stiff(bone: u16) -> Skin {
    [[bone, u16::MAX], [0; 2], [0; 2], [0; 2]]
}
/// The four that matter most, made to add up to one.
fn skin(parts: impl Iterator<Item = (u16, f32)>) -> Skin {
    let mut best = [(0, 0.0f32); 4];
    for p in parts {
        if let Some(i) = best.iter().position(|b| p.1 > b.1) {
            best[i..].rotate_right(1);
            best[i] = p;
        }
    }
    let total: f32 = best.iter().map(|b| b.1).sum();
    best.map(|(b, w)| if w > 0.0 { [b, (w / total * u16::MAX as f32).round() as u16] } else { [0; 2] })
}
/// Between two points, for the edges of cuts.
fn between(a: &Skin, b: &Skin, t: f32) -> Skin {
    if a == b {
        return *a;
    }
    let mut parts: Vec<(u16, f32)> = vec![];
    for ([bone, w], t) in a.iter().map(|p| (*p, 1.0 - t)).chain(b.iter().map(|p| (*p, t))) {
        let w = w as f32 * t;
        match parts.iter_mut().find(|p| p.0 == bone) {
            Some(p) => p.1 += w,
            None => parts.push((bone, w)),
        }
    }
    skin(parts.into_iter())
}

/// What parts inherit from what is around them.
#[derive(Clone, Copy)]
struct Style {
    color: Color,
    segments: Option<u32>,
    flat: bool,
    bone: u16,
    soft: f32,
    texture: u16,
}

#[derive(Default)]
struct Mesher {
    points: Vec<Point>,
    indices: Vec<u32>,
    /// Where each closed body begins in `indices`. They may overlap, so cutting takes them one by one.
    bodies: Vec<usize>,
    bones: Vec<BoneInfo>,
    textures: Vec<String>,
}

impl MeshData {
    pub fn from_solid(s: &Solid) -> Result<MeshData, String> {
        let mut m = Mesher::default();
        m.add(s, Style { color: Color::WHITE, segments: None, flat: false, bone: 0, soft: 0.0, texture: 0 })?;
        m.follow(0, 0);
        if m.points.iter().any(|p| !p.pos.is_finite()) {
            return Err("a part of the model is not at a finite place".into());
        }
        let p = &m.points;
        // Poles and hard edges leave triangles without a surface.
        let real = |t: &&[u32]| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| p[i as usize].pos);
            a != b && b != c && c != a
        };
        let (mut indices, mut parts) = (vec![], vec![]);
        if m.textures.is_empty() {
            indices.extend(m.indices.chunks_exact(3).filter(real).flatten());
        } else {
            for t in 0..=m.textures.len() {
                let from = indices.len();
                indices.extend(m.indices.chunks_exact(3).filter(real).filter(|i| p[i[0] as usize].texture as usize == t).flatten());
                if indices.len() > from {
                    let path = if t == 0 { String::new() } else { m.textures[t - 1].clone() };
                    parts.push((path, indices.len() as u32));
                }
            }
        }
        let vertex = |p: &Point| Vertex { color: p.color, ..Vertex::new(p.pos, p.normal, p.uv) };
        let skin = if m.bones.is_empty() { vec![] } else { p.iter().map(|p| p.skin).collect() };
        Ok(MeshData { vertices: p.iter().map(vertex).collect(), indices, texture: None, parts, skin, bones: m.bones })
    }
}

impl Mesher {
    fn add(&mut self, s: &Solid, style: Style) -> Result<(), String> {
        let (from, first, joints) = (self.points.len(), self.indices.len(), self.bones.len());
        let sides = |default: u32| style.segments.unwrap_or(default).clamp(3, 512);
        match s {
            Solid::Group(parts) => return parts.iter().try_for_each(|p| self.add(p, style)),
            Solid::Color(color, p) => return self.add(p, Style { color: *color, ..style }),
            Solid::Segments(n, p) => return self.add(p, Style { segments: Some(*n), ..style }),
            Solid::Flat(p) => return self.add(p, Style { flat: true, ..style }),
            Solid::Texture(path, p) => {
                let known = self.textures.iter().position(|t| t == path);
                let i = known.unwrap_or(self.textures.len());
                if known.is_none() {
                    self.textures.push(path.clone());
                }
                return self.add(p, Style { texture: u16::try_from(i + 1).map_err(|_| "too many textures")?, ..style });
            }
            Solid::Tile(size, p) => {
                self.add(p, style)?;
                self.tile(from, first, *size);
                return Ok(());
            }
            Solid::Uv([x, y, width, height], p) => {
                self.add(p, style)?;
                self.points[from..].iter_mut().for_each(|p| p.uv = vec2(*x, *y) + p.uv * vec2(*width, *height));
                return Ok(());
            }
            Solid::Skin(softness, p) => return self.add(p, Style { soft: softness.max(1e-6), ..style }),
            Solid::Bone(name, p) => {
                if self.bones.iter().any(|b| b.name == *name) {
                    return Err(format!("there are two bones called {name:?}"));
                }
                self.bones.push(BoneInfo { name: name.clone(), parent: style.bone as u32, rest: Vec3::ZERO });
                let bone = self.bones.len() as u16;
                if self.bones.len() > MAX_BONES {
                    return Err(format!("a model can have up to {MAX_BONES} bones"));
                }
                self.add(p, Style { bone, ..style })?;
                self.follow(from, bone);
                return Ok(());
            }
            Solid::Transform(a, p) => {
                self.add(p, style)?;
                self.bones[joints..].iter_mut().for_each(|b| b.rest = a.transform_point3(b.rest));
                let normals = a.matrix3.inverse().transpose();
                for p in &mut self.points[from..] {
                    p.pos = a.transform_point3(p.pos);
                    // Something squashed flat has no inverse.
                    p.normal = Vec3::from(normals * glam::Vec3A::from(p.normal)).normalize_or(p.normal);
                }
                if a.matrix3.determinant() < 0.0 {
                    self.indices[first..].chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
                }
                return Ok(());
            }
            Solid::Anchor(at, p) => {
                self.add(p, style)?;
                let (lo, hi) = self.bounds(from);
                self.shift(from, joints, -((lo + hi) / 2.0 + (hi - lo) / 2.0 * *at));
                return Ok(());
            }
            Solid::Stack { direction, spacing, parts } => {
                let mut end = 0.0;
                for p in parts {
                    let (part, joint) = (self.points.len(), self.bones.len());
                    self.add(p, style)?;
                    if self.points.len() == part {
                        continue;
                    }
                    let (lo, hi) = self.bounds(part);
                    let (a, b) = (lo.dot(*direction), hi.dot(*direction));
                    if part > from {
                        end += spacing;
                    }
                    self.shift(part, joint, *direction * (end - a.min(b)));
                    end += (b - a).abs();
                }
                self.shift(from, joints, *direction * (end / -2.0));
                return Ok(());
            }
            Solid::Cut(both, inside) => {
                self.add(&both[0], style)?;
                let middle = self.indices.len();
                self.add(&both[1], style)?;
                return self.cut(from, first, middle, *inside);
            }

            Solid::Cuboid { size, radius } => self.cuboid(size.abs(), radius.max(0.0), sides(32)),
            Solid::Plane(size) => self.quad(Vec3::ZERO, Vec3::X * size.x, Vec3::NEG_Z * size.y, Vec3::Y),
            Solid::Sphere(r) => self.lathe(&arc(r.abs(), 0.0, sides(32) as usize / 2, -1.0, 1.0), sides(32)),
            Solid::Capsule(r, height) => {
                let (r, n) = (r.abs(), (sides(32) as usize / 4).max(1));
                let y = (height.abs() / 2.0 - r).max(0.0);
                let mut p = arc(r, -y, n, -1.0, 0.0);
                p.extend(arc(r, y, n, 0.0, 1.0));
                self.lathe(&p, sides(32))
            }
            Solid::Lathe(points) => {
                // Counts positive where the line goes up with the inside to its left.
                let up: f32 = points.windows(2).map(|p| (p[1].y - p[0].y) * (p[0].x + p[1].x).powi(2)).sum();
                let mut points = points.clone();
                if up < 0.0 {
                    points.reverse();
                }
                self.lathe(&outline(&points, false), sides(32))
            }
            Solid::Torus(ring, tube) => {
                let (n, m) = (sides(32), (sides(32) / 2).max(3));
                self.grid(n, m, |c, r| {
                    let ((sin, cos), (y, x)) = (turn(c, n), turn(r, m));
                    let (out, uv) = (vec3(cos, 0.0, -sin), vec2(c as f32 / n as f32, 1.0 - r as f32 / m as f32));
                    point(out * (ring + tube * x) + Vec3::Y * tube * y, out * x + Vec3::Y * y, uv)
                })
            }
            Solid::Extrude { outline, depth } => self.extrude(outline, *depth),
            Solid::Tube { path, radius } => self.tube(path, *radius, sides(12)),
            Solid::Surface { columns, points } => {
                let (columns, rows) = (*columns, (points.len() / (*columns as usize + 1)).max(1) as u32 - 1);
                if rows > 0 && columns > 0 {
                    let at = |c, r| points[(r * (columns + 1) + c) as usize];
                    self.grid(columns, rows, |c, r| point(at(c, r), Vec3::ZERO, vec2(c as f32 / columns as f32, r as f32 / rows as f32)));
                    self.indices[first..].chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
                    self.smooth(from, first);
                }
            }
            Solid::Triangles { points, indices } => {
                if indices.len() % 3 != 0 || indices.iter().any(|i| *i as usize >= points.len()) {
                    return Err("Triangles needs three indices for each, below the number of points".into());
                }
                self.points.extend(points.iter().map(|p| point(*p, Vec3::ZERO, Vec2::ZERO)));
                self.indices.extend(indices.iter().map(|i| from as u32 + i));
                self.smooth(from, first);
            }
        }
        if style.flat {
            self.facet(from, first);
        }
        let color = style.color.0.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        for p in &mut self.points[from..] {
            *p = Point { color, skin: stiff(style.bone), soft: style.soft, texture: style.texture, ..*p };
        }
        self.bodies.push(first);
        if self.points.len() > MAX_VERTICES {
            return Err(format!("the model has more than {MAX_VERTICES} points"));
        }
        Ok(())
    }

    fn bounds(&self, from: usize) -> (Vec3, Vec3) {
        let all = &self.points[from..];
        let first = all.first().map_or(Vec3::ZERO, |p| p.pos);
        all.iter().fold((first, first), |(lo, hi), p| (lo.min(p.pos), hi.max(p.pos)))
    }
    fn shift(&mut self, from: usize, joints: usize, by: Vec3) {
        self.bones[joints..].iter_mut().for_each(|b| b.rest += by);
        self.points[from..].iter_mut().for_each(|p| p.pos += by);
    }

    // ---- pictures and bones --------------------------------------------------------------------

    /// Looks at every triangle from the side that it faces most. Points between two sides are needed twice.
    fn tile(&mut self, from: usize, first: usize, size: f32) {
        let mut known: HashMap<(u32, usize), u32> = HashMap::new();
        let old = self.points.split_off(from);
        for t in self.indices[first..].chunks_exact_mut(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| old[i as usize - from].pos);
            let n = (b - a).cross(c - a);
            let axis = n.abs().max_position();
            let side = axis * 2 + (n[axis] < 0.0) as usize;
            for i in t {
                *i = *known.entry((*i, side)).or_insert_with(|| {
                    let p = old[*i as usize - from];
                    let Vec3 { x, y, z } = p.pos;
                    let uv = [vec2(-z, -y), vec2(z, -y), vec2(x, z), vec2(x, -z), vec2(x, -y), vec2(-x, -y)][side] / size;
                    self.points.push(Point { uv, ..p });
                    self.points.len() as u32 - 1
                });
            }
        }
    }

    /// Spreads soft points of `root` over the bones in it. A point begins with all of itself at `root`, and passes it
    /// on to the next bones as far as it is behind their joints. Where bones fork, those close to it get it.
    fn follow(&mut self, from: usize, root: u16) {
        if !self.points[from..].iter().any(|p| p.soft > 0.0 && p.skin[0][0] == root) {
            return;
        }
        /// A bone from `root` on, which is the first.
        struct Limb {
            at: Vec3,
            /// Where it can end.
            ends: Vec<Vec3>,
            children: Vec<usize>,
            /// Which way it goes on at the joint.
            points: Vec3,
        }
        let first = root as usize;
        // Those outside of this one do not matter; `root` is the last that was closed, so all after it are in it.
        let rest = |b: usize| if b == 0 { Vec3::ZERO } else { self.bones[b - 1].rest };
        let parent = |b: usize| self.bones[b - 1].parent as usize;
        let mut limbs: Vec<Limb> = (first..=self.bones.len()).map(|b| Limb { at: rest(b), ends: vec![], children: vec![], points: Vec3::ZERO }).collect();
        for b in first + 1..=self.bones.len() {
            let p = parent(b) - first;
            limbs[p].children.push(b - first);
            limbs[p].ends.push(rest(b));
        }
        for (i, l) in limbs.iter_mut().enumerate() {
            let b = i + first;
            let into = if b == 0 { Vec3::ZERO } else { l.at - rest(parent(b)) };
            if l.ends.is_empty() {
                // The last bones go on as far as the way to them.
                l.ends.push(l.at + into);
            }
            let out = l.ends.iter().sum::<Vec3>() / l.ends.len() as f32 - l.at;
            l.points = (into.normalize_or_zero() + out.normalize_or_zero()).normalize_or(out.normalize_or_zero());
        }
        let smooth = |t: f32| {
            let t = t.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let distance = |p: Vec3, a: Vec3, b: Vec3| {
            let d = b - a;
            p.distance(a + d * ((p - a).dot(d) / d.length_squared().max(f32::MIN_POSITIVE)).clamp(0.0, 1.0))
        };
        // How far each bone is, how far it is with all bones in it, and how much of the point it gets.
        let (mut own, mut all, mut share) = (vec![0.0; limbs.len()], vec![0.0; limbs.len()], vec![0.0; limbs.len()]);
        for p in self.points[from..].iter_mut().filter(|p| p.soft > 0.0 && p.skin[0][0] == root) {
            let soft = std::mem::take(&mut p.soft);
            for (i, l) in limbs.iter().enumerate().rev() {
                own[i] = l.ends.iter().map(|e| distance(p.pos, l.at, *e)).fold(f32::MAX, f32::min);
                all[i] = l.children.iter().map(|c| all[*c]).fold(own[i], f32::min);
            }
            share.fill(0.0);
            share[0] = 1.0;
            for (i, l) in limbs.iter().enumerate() {
                if share[i] == 0.0 || l.children.is_empty() {
                    continue;
                }
                let closest = l.children.iter().map(|c| all[*c]).fold(f32::MAX, f32::min);
                let part = |c: usize| {
                    let near = 1.0 - smooth((all[c] - closest) / soft);
                    let behind = if limbs[c].points == Vec3::ZERO { 1.0 } else { smooth((p.pos - limbs[c].at).dot(limbs[c].points) / soft * 0.5 + 0.5) };
                    near * behind * (1.0 - smooth((all[c] - own[i]) / soft - 1.0))
                };
                let total: f32 = l.children.iter().map(|c| part(*c)).sum();
                let (whole, most) = (share[i], total.max(1.0));
                l.children.iter().for_each(|c| share[*c] = whole * part(*c) / most);
                share[i] = whole * (1.0 - total / most);
            }
            p.skin = skin(share.iter().enumerate().map(|(i, s)| ((i + first) as u16, *s)));
        }
    }

    // ---- shapes --------------------------------------------------------------------------------

    fn quad(&mut self, c: Vec3, u: Vec3, v: Vec3, n: Vec3) {
        let b = self.points.len() as u32;
        for (x, y) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
            self.points.push(point(c + u * x + v * y, n, vec2(x + 0.5, 0.5 - y)));
        }
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| b + i));
    }

    /// Squares between points. Seen from outside, columns go to the right and rows up.
    fn grid(&mut self, columns: u32, rows: u32, f: impl Fn(u32, u32) -> Point) {
        let b = self.points.len() as u32;
        self.points.extend((0..=rows).flat_map(|r| (0..=columns).map(move |c| (c, r))).map(|(c, r)| f(c, r)));
        for r in 0..rows {
            for c in 0..columns {
                let a = b + r * (columns + 1) + c;
                let up = a + columns + 1;
                self.indices.extend([a, a + 1, up + 1, a, up + 1, up]);
            }
        }
    }

    /// Turns a line of (point, normal) around Y, from the bottom to the top.
    fn lathe(&mut self, line: &[(Vec2, Vec2)], sides: u32) {
        if line.len() < 2 {
            return;
        }
        let rows = line.len() as u32 - 1;
        self.grid(sides, rows, |c, r| {
            let ((sin, cos), (p, n)) = (turn(c, sides), line[r as usize]);
            let uv = vec2(c as f32 / sides as f32, 1.0 - r as f32 / rows as f32);
            point(vec3(p.x * cos, p.y, -p.x * sin), vec3(n.x * cos, n.y, -n.x * sin), uv)
        });
    }

    fn cuboid(&mut self, size: Vec3, radius: f32, segments: u32) {
        let half = size / 2.0;
        let r = radius.min(half.min_element());
        if r <= size.max_element() * 1e-6 {
            for (n, u) in [(Vec3::X, Vec3::NEG_Z), (Vec3::NEG_X, Vec3::Z), (Vec3::Y, Vec3::X), (Vec3::NEG_Y, Vec3::X), (Vec3::Z, Vec3::X), (Vec3::NEG_Z, Vec3::NEG_X)] {
                self.quad(n * half, u * size, n.cross(u) * size, n);
            }
            return;
        }
        // A sphere, taken apart into eight corners. What is between them becomes the edges and sides.
        let (k, inner) = ((segments / 4).max(1), half - r);
        let corner = |c: u32, r: u32| {
            let c = c % (4 * (k + 1));
            let (right, top) = (matches!(c / (k + 1), 0 | 3), r / (k + 1) == 1);
            let sign = |b: bool| if b { 1.0 } else { -1.0 };
            let (sin, cos) = turn(c / (k + 1) * k + c % (k + 1), 4 * k);
            let (up, out) = turn(r % (k + 1) + if top { 0 } else { 3 * k }, 4 * k);
            (vec3(cos * out, up, -sin * out), vec3(sign(right), sign(top), sign(c / (k + 1) >= 2)))
        };
        let (columns, rows) = (4 * (k + 1), 2 * k + 1);
        // Pictures go around once, and are not stretched on the sides.
        let at = |c, y| {
            let (n, s) = corner(c, y);
            inner * s + n * r
        };
        let along = |n: u32, f: &dyn Fn(u32) -> Vec3| {
            let mut all = vec![0.0];
            (0..n).for_each(|i| all.push(all[i as usize] + f(i).distance(f(i + 1))));
            let end = all[n as usize].max(f32::MIN_POSITIVE);
            all.iter().map(|x| x / end).collect::<Vec<f32>>()
        };
        let (us, vs) = (along(columns, &|c| at(c, k)), along(rows, &|y| at(0, y)));
        self.grid(columns, rows, |c, y| point(at(c, y), corner(c, y).0, vec2(us[c as usize], 1.0 - vs[y as usize])));
        let flat = Vec3::Y * half.y;
        self.quad(flat, Vec3::X * inner.x * 2.0, Vec3::NEG_Z * inner.z * 2.0, Vec3::Y);
        self.quad(-flat, Vec3::X * inner.x * 2.0, Vec3::Z * inner.z * 2.0, Vec3::NEG_Y);
    }

    fn extrude(&mut self, points: &[Vec2], depth: f32) {
        let mut points = points.to_vec();
        points.dedup();
        while points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        if points.len() < 3 {
            return;
        }
        if area(&points) < 0.0 {
            points.reverse();
        }
        let half = depth.abs() / 2.0;
        let sides = outline(&points, true);
        let mut length = vec![0.0];
        sides.windows(2).for_each(|p| length.push(length.last().unwrap() + p[0].0.distance(p[1].0)));
        let end = length[length.len() - 1];
        self.grid(1, sides.len() as u32 - 1, |c, r| {
            let ((p, n), z) = (sides[r as usize], if c == 0 { half } else { -half });
            point(p.extend(z), n.extend(0.0), vec2(length[r as usize] / end, c as f32))
        });
        let (lo, hi) = points.iter().fold((points[0], points[0]), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let triangles = triangulate(&points);
        for z in [1.0, -1.0] {
            let b = self.points.len() as u32;
            self.points.extend(points.iter().map(|p| {
                let uv = (*p - lo) / (hi - lo);
                point(p.extend(half * z), Vec3::Z * z, vec2(if z > 0.0 { uv.x } else { 1.0 - uv.x }, 1.0 - uv.y))
            }));
            self.indices.extend(triangles.iter().flat_map(|t| if z > 0.0 { *t } else { [t[0], t[2], t[1]] }).map(|i| b + i));
        }
    }

    fn tube(&mut self, path: &[Vec3], radius: [f32; 2], sides: u32) {
        let mut path = path.to_vec();
        path.dedup();
        let n = path.len();
        if n < 2 {
            return;
        }
        let closed = n > 3 && path[0] == path[n - 1];
        let along = |i: usize| {
            let step = |i: usize| (path[i + 1] - path[i]).normalize_or_zero();
            let before = if i > 0 { step(i - 1) } else if closed { step(n - 2) } else { Vec3::ZERO };
            let after = if i < n - 1 { step(i) } else if closed { step(0) } else { Vec3::ZERO };
            (before + after).normalize_or(if i > 0 { before } else { after })
        };
        // Directions across, turned no more than the path does.
        let mut across = vec![along(0).any_orthonormal_vector()];
        for i in 1..n {
            let (t, last) = (along(i), across[i - 1]);
            across.push((last - t * last.dot(t)).normalize_or(t.any_orthonormal_vector()));
        }
        // A ring has to meet its beginning, so the difference is spread over all of it.
        let twist = if closed { across[n - 1].cross(across[0]).dot(along(0)).atan2(across[n - 1].dot(across[0])) } else { 0.0 };
        let mut length = vec![0.0];
        path.windows(2).for_each(|p| length.push(length.last().unwrap() + p[0].distance(p[1])));
        let end = length[n - 1];
        let ring = |c: u32, i: usize| {
            let at = length[i] / end;
            let (sin, cos) = turn(c, sides);
            let a = Quat::from_axis_angle(along(i), twist * at) * across[i];
            let out = a * cos + along(i).cross(a) * sin;
            (path[i] + out * (radius[0] + (radius[1] - radius[0]) * at), out)
        };
        self.grid(sides, n as u32 - 1, |c, r| {
            let (p, out) = ring(c, r as usize);
            point(p, out, vec2(c as f32 / sides as f32, length[r as usize]))
        });
        for (i, sign) in [(0, -1.0), (n - 1, 1.0)] {
            if closed || radius[(i > 0) as usize] == 0.0 {
                continue;
            }
            let (b, normal) = (self.points.len() as u32, along(i) * sign);
            self.points.extend((0..sides).map(|c| {
                let (sin, cos) = turn(c, sides);
                point(ring(c, i).0, normal, vec2(cos, sin) * 0.5 + 0.5)
            }));
            self.indices.extend((1..sides - 1).flat_map(|c| if sign > 0.0 { [b, b + c, b + c + 1] } else { [b, b + c + 1, b + c] }));
        }
    }

    // ---- normals -------------------------------------------------------------------------------

    /// Calculates normals from the triangles. Points at the same place get the same one, so seams do not show.
    fn smooth(&mut self, from: usize, first: usize) {
        for t in self.indices[first..].chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| self.points[i as usize].pos);
            let n = (b - a).cross(c - a);
            t.iter().for_each(|i| self.points[*i as usize].normal += n);
        }
        let (lo, hi) = self.bounds(from);
        let close = (hi - lo).max_element() * 1e-5;
        let points = &mut self.points[from..];
        // In order along a slanted direction, neighbours in a grid are far apart, and those in one place together.
        let slant = |p: &Point| p.pos.dot(vec3(0.6124, 0.3547, 0.7065));
        let mut order: Vec<u32> = (0..points.len() as u32).collect();
        order.sort_unstable_by(|a, b| slant(&points[*a as usize]).total_cmp(&slant(&points[*b as usize])));
        let own: Vec<Vec3> = points.iter().map(|p| p.normal).collect();
        for (k, &i) in order.iter().enumerate() {
            let p = points[i as usize];
            // Bounded, in case everything is in one place.
            for &j in order[k + 1..].iter().take(1024) {
                let q = points[j as usize];
                if slant(&q) - slant(&p) > close {
                    break;
                }
                if p.pos.distance(q.pos) <= close {
                    points[i as usize].normal += own[j as usize];
                    points[j as usize].normal += own[i as usize];
                }
            }
        }
        points.iter_mut().for_each(|p| p.normal = p.normal.normalize_or(Vec3::Y));
    }

    /// Gives every triangle its own points, with its own normal.
    fn facet(&mut self, from: usize, first: usize) {
        let mut all = vec![];
        for t in self.indices[first..].chunks_exact(3) {
            let t = [t[0], t[1], t[2]].map(|i| self.points[i as usize]);
            let n = (t[1].pos - t[0].pos).cross(t[2].pos - t[0].pos).normalize_or_zero();
            if n != Vec3::ZERO {
                all.extend(t.map(|p| Point { normal: n, ..p }));
            }
        }
        self.points.truncate(from);
        self.indices.truncate(first);
        self.indices.extend((0..all.len()).map(|i| (from + i) as u32));
        self.points.extend(all);
    }

    // ---- cutting -------------------------------------------------------------------------------

    /// Replaces what was added since `first` by what the bodies before `middle` have inside or outside of those
    /// behind it.
    fn cut(&mut self, from: usize, first: usize, middle: usize, inside: bool) -> Result<(), String> {
        let own = self.bodies.partition_point(|b| *b < first);
        let mut starts = self.bodies.split_off(own);
        starts.push(self.indices.len());
        let (mut left, mut right) = (vec![], vec![]);
        for w in starts.windows(2).filter(|w| w[0] < w[1]) {
            let triangles = self.indices[w[0]..w[1]].chunks_exact(3);
            let b = Body::new(triangles.filter_map(|t| Polygon::new([t[0], t[1], t[2]].map(|i| self.points[i as usize]).to_vec())).collect());
            if w[0] < middle { left.push(b) } else { right.push(b) }
        }
        self.points.truncate(from);
        self.indices.truncate(first);
        for a in left {
            if inside {
                for b in &right {
                    self.add_body(&a.cut(b, true)?);
                }
            } else {
                self.add_body(&right.iter().try_fold(a, |a, b| a.cut(b, false))?);
            }
        }
        Ok(())
    }

    fn add_body(&mut self, b: &Body) {
        self.bodies.push(self.indices.len());
        // Pieces share their corners again where they can.
        let mut known: HashMap<(Skin, [u32; 11]), u32> = HashMap::new();
        for p in &b.polygons {
            let corners: Vec<u32> = p
                .points
                .iter()
                .map(|p| {
                    let (a, n) = (p.pos.to_array().map(|x| (x + 0.0).to_bits()), p.normal.to_array().map(f32::to_bits));
                    let key = (p.skin, [a[0], a[1], a[2], n[0], n[1], n[2], p.uv.x.to_bits(), p.uv.y.to_bits(), u32::from_ne_bytes(p.color), p.soft.to_bits(), p.texture as u32]);
                    *known.entry(key).or_insert_with(|| {
                        self.points.push(*p);
                        self.points.len() as u32 - 1
                    })
                })
                .collect();
            self.indices.extend((1..corners.len() - 1).flat_map(|i| [corners[0], corners[i], corners[i + 1]]));
        }
    }
}

/// Sine and cosine of a part of a full turn, exact at the quarters, and the same at the end as at the start.
fn turn(i: u32, of: u32) -> (f32, f32) {
    let i = i % of;
    let quarter = i * 4 / of;
    let (sin, cos) = ((i * 4 - quarter * of) as f32 / (of * 4) as f32 * TAU).sin_cos();
    [(sin, cos), (cos, -sin), (-sin, -cos), (-cos, sin)][quarter as usize]
}

/// Part of a circle on the right side, as (point, normal), with angles in quarters.
fn arc(r: f32, y: f32, n: usize, from: f32, to: f32) -> Vec<(Vec2, Vec2)> {
    (0..=n)
        .map(|i| {
            let a = from + (to - from) * i as f32 / n as f32;
            // Exactly zero at the poles, where all corners must be in one place.
            let d = if a.abs() == 1.0 { vec2(0.0, a) } else { Vec2::from_angle(a * FRAC_PI_2) };
            (d * r + vec2(0.0, y), d)
        })
        .collect()
}

/// Finds the normals to the right of a line. Corners that are not round are there twice, with one for each side.
fn outline(points: &[Vec2], closed: bool) -> Vec<(Vec2, Vec2)> {
    let mut points = points.to_vec();
    points.dedup();
    let n = points.len();
    if n < 2 {
        return vec![];
    }
    let count = if closed { n + 1 } else { n };
    let side = |i: usize| {
        let d = points[(i + 1) % n] - points[i % n];
        vec2(d.y, -d.x).normalize_or_zero()
    };
    let mut out = vec![];
    for i in 0..count {
        let p = points[i % n];
        // On the axis of a lathe the line goes on as its own mirror image.
        let mirror = |s: Vec2| (!closed && p.x == 0.0).then_some(vec2(-s.x, s.y));
        let after = (i + 1 < count || closed).then(|| side(i));
        let before = if i > 0 || closed { Some(side(i + n - 1)) } else { after.and_then(mirror) };
        let after = after.or_else(|| before.and_then(mirror));
        match (before, after) {
            (Some(a), Some(b)) if a.dot(b) > ROUND => out.push((p, (a + b).normalize())),
            _ => {
                out.extend(before.filter(|_| i > 0).map(|s| (p, s)));
                out.extend(after.filter(|_| i + 1 < count).map(|s| (p, s)));
            }
        }
    }
    out
}

/// Positive if the outline goes around counterclockwise.
fn area(p: &[Vec2]) -> f32 {
    (0..p.len()).map(|i| p[i].perp_dot(p[(i + 1) % p.len()])).sum()
}

/// Cuts ears off a counterclockwise outline until nothing is left.
fn triangulate(p: &[Vec2]) -> Vec<[u32; 3]> {
    let mut left: Vec<u32> = (0..p.len() as u32).collect();
    let mut out = vec![];
    let (mut i, mut tried) = (0, 0);
    while left.len() > 3 {
        let n = left.len();
        let t = [left[(i + n - 1) % n], left[i % n], left[(i + 1) % n]];
        let [a, b, c] = t.map(|i| p[i as usize]);
        let turn = (b - a).perp_dot(c - b);
        let within = |q: Vec2| (b - a).perp_dot(q - a) >= 0.0 && (c - b).perp_dot(q - b) >= 0.0 && (a - c).perp_dot(q - c) >= 0.0;
        let ear = turn > 0.0 && !left.iter().any(|j| !t.contains(j) && ![a, b, c].contains(&p[*j as usize]) && within(p[*j as usize]));
        // Points on a straight line can go. If there is no ear, the outline crosses itself; then any will do.
        if ear || turn == 0.0 || tried >= n {
            if turn != 0.0 {
                out.push(t);
            }
            left.remove(i % n);
            tried = 0;
        } else {
            (i, tried) = (i + 1, tried + 1);
        }
        i %= left.len();
    }
    out.extend(<[u32; 3]>::try_from(left).ok());
    out
}

#[derive(Clone)]
struct Polygon {
    points: Vec<Point>,
    normal: Vec3,
    distance: f32,
}
impl Polygon {
    fn bounds(&self) -> (Vec3, Vec3) {
        self.points.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p.pos), hi.max(p.pos)))
    }

    fn new(points: Vec<Point>) -> Option<Self> {
        let normal = (points[1].pos - points[0].pos).cross(points[2].pos - points[0].pos).try_normalize()?;
        Some(Polygon { distance: normal.dot(points[0].pos), normal, points })
    }

    /// The parts in front of and behind a plane. If it lies in the plane, it comes back as an error.
    fn split(self, normal: Vec3, distance: f32, close: f32) -> Result<[Option<Polygon>; 2], Polygon> {
        let d = self.points.iter().map(|p| normal.dot(p.pos) - distance);
        match d.clone().fold((false, false), |(front, back), d| (front || d > close, back || d < -close)) {
            (false, false) => return Err(self),
            (true, false) => return Ok([Some(self), None]),
            (false, true) => return Ok([None, Some(self)]),
            _ => {}
        }
        let d: Vec<f32> = d.collect();
        let (mut front, mut back) = (vec![], vec![]);
        for i in 0..d.len() {
            let j = (i + 1) % d.len();
            let (p, q) = (self.points[i], self.points[j]);
            if d[i] >= -close {
                front.push(p);
            }
            if d[i] <= close {
                back.push(p);
            }
            if d[i] > close && d[j] < -close || d[i] < -close && d[j] > close {
                let t = d[i] / (d[i] - d[j]);
                let color = std::array::from_fn(|k| (p.color[k] as f32 + (q.color[k] as f32 - p.color[k] as f32) * t).round() as u8);
                let new = Point { pos: p.pos.lerp(q.pos, t), normal: p.normal.lerp(q.normal, t).normalize_or(p.normal), uv: p.uv.lerp(q.uv, t), color, skin: between(&p.skin, &q.skin, t), ..p };
                front.push(new);
                back.push(new);
            }
        }
        Ok([front, back].map(|points| (points.len() > 2).then_some(Polygon { points, ..self })))
    }
}

/// A closed surface.
#[derive(Clone)]
struct Body {
    polygons: Vec<Polygon>,
    lo: Vec3,
    hi: Vec3,
}
impl Body {
    fn new(polygons: Vec<Polygon>) -> Self {
        let (lo, hi) = polygons.iter().map(Polygon::bounds).fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |a, b| (a.0.min(b.0), a.1.max(b.1)));
        Body { polygons, lo, hi }
    }

    /// Keeps what is inside or outside of `b`, and closes it with the surface of `b` that is inside of this.
    fn cut(&self, b: &Body, inside: bool) -> Result<Body, String> {
        if self.lo.cmpgt(b.hi).any() || b.lo.cmpgt(self.hi).any() {
            return Ok(if inside { Body::new(vec![]) } else { self.clone() });
        }
        if self.polygons.len().max(b.polygons.len()) > MAX_CUT {
            return Err(format!("cutting takes at most {MAX_CUT} triangles on each side; use fewer segments"));
        }
        let close = (self.hi - self.lo).max_element().max((b.hi - b.lo).max_element()) * 1e-5;
        let (in_a, in_b) = (Tree::new(self, close), Tree::new(b, close));
        let mut out = vec![];
        self.polygons.iter().for_each(|p| in_b.keep(p, inside, true, &mut out));
        let own = out.len();
        b.polygons.iter().for_each(|p| in_a.keep(p, true, false, &mut out));
        if !inside {
            for p in &mut out[own..] {
                (p.normal, p.distance) = (-p.normal, -p.distance);
                p.points.reverse();
                p.points.iter_mut().for_each(|p| p.normal = -p.normal);
            }
        }
        Ok(Body::new(out))
    }
}

/// Divides space by planes until every cell is either inside or outside of a closed surface.
///
/// The last plane above a cell is always one of the surface, and that part of the surface is at the cell's edge.
/// So its side tells which of the two the cell is.
struct Tree {
    nodes: Vec<Node>,
    lo: Vec3,
    hi: Vec3,
    close: f32,
}
struct Node {
    normal: Vec3,
    distance: f32,
    /// In front and behind; 0 if there is nothing more, since the root is nobody's child.
    next: [usize; 2],
}
impl Tree {
    /// Around something round, planes of the surface alone would make a tree as deep as there are triangles. So
    /// lists longer than this are halved along an axis first.
    const FEW: usize = 12;

    fn new(b: &Body, close: f32) -> Self {
        let mut t = Tree { nodes: vec![], lo: b.lo - close, hi: b.hi + close, close };
        let mut todo = vec![(None, b.polygons.clone())];
        while let Some((parent, mut list)) = todo.pop() {
            if list.is_empty() {
                continue;
            }
            let half = (list.len() > Self::FEW).then(|| t.halve(&list)).flatten();
            let (normal, distance, sides) = half.unwrap_or_else(|| {
                // One from the middle, because neighbours in the list are often neighbours in space too.
                let p = list.swap_remove(list.len() / 2);
                let mut sides = [vec![], vec![]];
                for [front, back] in list.into_iter().filter_map(|q| q.split(p.normal, p.distance, close).ok()) {
                    sides[0].extend(front);
                    sides[1].extend(back);
                }
                (p.normal, p.distance, sides)
            });
            let i = t.nodes.len();
            t.nodes.push(Node { normal, distance, next: [0; 2] });
            if let Some((p, side)) = parent {
                let p: &mut Node = &mut t.nodes[p];
                p.next[side] = i;
            }
            todo.extend(sides.into_iter().enumerate().map(|(side, list)| (Some((i, side)), list)));
        }
        t
    }

    /// A plane across the longest axis with something on both sides, if that makes the lists much shorter.
    fn halve(&self, list: &[Polygon]) -> Option<(Vec3, f32, [Vec<Polygon>; 2])> {
        let mut middles: Vec<Vec3> = list.iter().map(|p| p.bounds()).map(|(lo, hi)| (lo + hi) / 2.0).collect();
        let (lo, hi) = middles.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), m| (lo.min(*m), hi.max(*m)));
        let axis = (hi - lo).max_position();
        let n = middles.len() / 2;
        let distance = middles.select_nth_unstable_by(n, |a, b| a[axis].total_cmp(&b[axis])).1[axis];
        let normal = Vec3::AXES[axis];
        let mut sides = [vec![], vec![]];
        for p in list {
            match p.clone().split(normal, distance, self.close) {
                Ok([front, back]) => {
                    sides[0].extend(front);
                    sides[1].extend(back);
                }
                // It is at the edge of both cells.
                Err(p) => {
                    sides[0].push(p.clone());
                    sides[1].push(p);
                }
            }
        }
        let good = |s: &Vec<Polygon>| !s.is_empty() && s.len() < list.len() * 3 / 4;
        sides.iter().all(good).then_some((normal, distance, sides))
    }

    /// Adds what of `p` is inside (or outside) to `out`. Where it lies in the surface and faces the same way, it
    /// counts as inside if `touching`, and otherwise as outside.
    fn keep(&self, p: &Polygon, inside: bool, touching: bool, out: &mut Vec<Polygon>) {
        let (lo, hi) = p.bounds();
        if self.nodes.is_empty() || lo.cmpgt(self.hi).any() || hi.cmplt(self.lo).any() {
            return if !inside { out.push(p.clone()) };
        }
        let (from, mut lost) = (out.len(), false);
        let mut todo = vec![(0, p.clone())];
        while let Some((i, p)) = todo.pop() {
            let n = &self.nodes[i];
            let behind = touching && p.normal.dot(n.normal) > 0.0;
            let sides = p.split(n.normal, n.distance, self.close).unwrap_or_else(|p| if behind { [None, Some(p)] } else { [Some(p), None] });
            for (side, p) in sides.into_iter().enumerate() {
                let Some(p) = p else { continue };
                match n.next[side] {
                    0 if (side == 1) == inside => out.push(p),
                    0 => lost = true,
                    next => todo.push((next, p)),
                }
            }
        }
        // Planes may have cut it into pieces for nothing.
        if !lost {
            out.truncate(from);
            out.push(p.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    /// Volume, after checking that the surface faces outwards and has no holes.
    fn volume(s: Solid) -> f32 {
        let m = MeshData::from_solid(&s).unwrap();
        let (mut v, mut open) = (0.0, Vec3::ZERO);
        for t in m.indices.chunks_exact(3) {
            let t = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize]);
            let [a, b, c] = t.map(|v| Vec3::from(v.pos));
            let n = (b - a).cross(c - a);
            v += a.dot(b.cross(c)) / 6.0;
            // Of a closed surface, the areas in all directions cancel out.
            open += n;
            if n.length() > 1e-6 {
                let shown: Vec3 = t.iter().map(|v| vec3(v.normal[0] as f32, v.normal[1] as f32, v.normal[2] as f32)).sum();
                assert!(shown.dot(n) > 0.0, "inside out at {a}: {n} {shown}\n{s:?}");
            }
        }
        assert!(open.length() < 1e-3, "open: {open} in {s:?}");
        v
    }
    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < b.abs() * 0.02 + 1e-4, "{a} should be about {b}");
    }

    #[test]
    fn shapes_are_closed_and_face_outwards() {
        close(volume(Cuboid(1.0, 2.0, 3.0)), 6.0);
        close(volume(RoundedCuboid(1.0, 2.0, 3.0, 0.01)), 6.0);
        close(volume(RoundedCuboid(2.0, 2.0, 2.0, 9.0).segments(64)), 4.0 / 3.0 * PI);
        close(volume(Sphere(1.0).segments(64)), 4.0 / 3.0 * PI);
        close(volume(Cylinder(1.0, 2.0).segments(64)), PI * 2.0);
        close(volume(Cylinder(1.0, 1.0).segments(6).flat()), 3.0 * 3f32.sqrt() / 2.0);
        close(volume(Cone(1.0, 0.0, 3.0).segments(64)), PI);
        close(volume(Capsule(0.5, 3.0).segments(64)), PI * 0.5 + PI / 6.0);
        close(volume(Torus(2.0, 0.5).segments(96)), 2.0 * PI * PI * 2.0 * 0.25);
        close(volume(Tube([Vec3::ZERO, Vec3::Y, Vec3::Y * 4.0], 1.0, 1.0).segments(64)), PI * 4.0);
        close(volume(Tube([Vec3::ZERO, Vec3::X * 3.0], 1.0, 0.0).segments(64)), PI);
        let ring = (0..=64).map(|i| turn(i, 64)).map(|(s, c)| vec3(c * 2.0, s * 0.6, s * 1.9));
        close(volume(Tube(ring, 0.5, 0.5).segments(64)), 2.0 * PI * PI * 2.0 * 0.25);
        // The same thing, drawn up and down.
        let tube = [vec2(1.0, 0.0), vec2(2.0, 0.0), vec2(2.0, 1.0), vec2(1.0, 1.0), vec2(1.0, 0.0)];
        close(volume(Lathe(tube).segments(128)), PI * 3.0);
        close(volume(Lathe(tube.into_iter().rev()).segments(128)), PI * 3.0);
        let l = [vec2(0.0, 0.0), vec2(3.0, 0.0), vec2(3.0, 1.0), vec2(1.5, 1.0), vec2(1.0, 1.0), vec2(1.0, 3.0), vec2(0.0, 3.0)];
        close(volume(Extrude(l, 2.0)), 10.0);
        close(volume(Extrude(l.into_iter().rev(), 2.0).stretch(-1.0, 1.0, 1.0)), 10.0);
        let star = (0..20).map(|i| Vec2::from_angle(i as f32 / 20.0 * TAU) * if i % 2 == 0 { 2.0 } else { 0.7 });
        close(volume(Extrude(star, 1.0)), 20.0 * 0.5 * 2.0 * 0.7 * (TAU / 20.0).sin());
        let ball = Surface(64, 32, |u, v| Quat::from_rotation_y(u * TAU) * Quat::from_rotation_x(v * PI) * Vec3::Y);
        close(volume(ball), 4.0 / 3.0 * PI);
    }

    #[test]
    fn cuts() {
        let cube = |s: f32| Cuboid(s, s, s);
        close(volume(cube(2.0).subtracting(cube(1.0))), 7.0);
        close(volume(cube(2.0).intersecting(cube(1.0))), 1.0);
        close(volume(cube(2.0).subtracting(cube(1.0).offset(5.0, 0.0, 0.0))), 8.0);
        close(volume(cube(2.0).subtracting(cube(2.0).offset(1.0, 1.0, 0.0))), 6.0);
        // A window as deep as the wall, and one that only touches it.
        close(volume(Cuboid(4.0, 3.0, 0.2).subtracting(Cuboid(1.0, 1.0, 0.2))), 2.2);
        close(volume(Cuboid(4.0, 3.0, 0.2).subtracting(Cuboid(1.0, 1.0, 0.2).offset(0.0, 0.0, 0.2))), 2.4);
        close(volume(cube(2.0).subtracting(Cylinder(0.5, 3.0).segments(64))), 8.0 - PI * 0.5);
        // A sphere of 7.238 without six caps of 0.142, and a hole of 2.37 x 0.283 through the middle.
        close(volume(cube(2.0).intersecting(Sphere(1.2).segments(48)).subtracting(Cylinder(0.3, 9.0).rotate_x(1.0))), 5.71);
        close(volume(cube(1.0).subtracting(cube(1.0))), 0.0);
        // Parts may overlap, on either side.
        let two = |a: Solid, b: Solid| Solid::Group(vec![a, b]);
        let cross = || two(Cuboid(1.0, 1.0, 3.0), Cuboid(1.0, 3.0, 1.0));
        close(volume(cube(2.0).subtracting(cross())), 5.0);
        close(volume(Cuboid(2.0, 2.0, 0.2).subtracting(two(Cuboid(0.5, 1.0, 1.0), Cylinder(0.25, 1.0).segments(64).rotate_x(FRAC_PI_2).offset(0.0, 0.5, 0.0)))), 0.8 - 0.1 - PI * 0.0625 * 0.1);
        close(volume(cross().subtracting(cube(1.0))), 4.0);
        close(volume(cube(2.0).intersecting(two(cube(1.0), cube(1.0).offset(4.0, 0.0, 0.0)))), 1.0);
        let m = MeshData::from_solid(&Cuboid(4.0, 3.0, 0.2).subtracting(Cuboid(1.0, 1.0, 1.0))).unwrap();
        assert!(m.indices.len() / 3 < 60, "{} triangles", m.indices.len() / 3);
        let balls = Sphere(1.0).segments(64).subtracting(Sphere(0.6).segments(64).offset(0.7, 0.1, 0.0));
        // Minus the lens in which they overlap.
        let (r, q, d) = (1.0f32, 0.6f32, 0.5f32.sqrt());
        close(volume(balls), 4.0 / 3.0 * PI - PI * (r + q - d).powi(2) * (d * d + 2.0 * d * (r + q) - 3.0 * (r - q).powi(2)) / (12.0 * d));
        assert!(MeshData::from_solid(&Sphere(1.0).segments(512).subtracting(cube(1.0))).is_err());
    }

    #[test]
    fn layout_and_inheritance() {
        let bounds = |s: Solid| {
            let m = MeshData::from_solid(&s).unwrap();
            m.vertices.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), v| (lo.min(v.pos.into()), hi.max(v.pos.into())))
        };
        let row = |f: fn(f32, Parts) -> Solid| {
            let mut p = Parts::default();
            p.add(Cuboid(1.0, 1.0, 1.0));
            p.add(());
            p.add(Cuboid(3.0, 3.0, 3.0).offset(9.0, 9.0, 9.0));
            f(0.5, p)
        };
        assert_eq!(bounds(row(HStack)), (vec3(-2.25, -0.5, -0.5), vec3(2.25, 10.5, 10.5)));
        assert_eq!(bounds(row(VStack)), (vec3(-0.5, -2.25, -0.5), vec3(10.5, 2.25, 10.5)));
        assert_eq!(bounds(Cuboid(1.0, 2.0, 3.0).offset(7.0, 7.0, 7.0).anchor(0.0, -1.0, 1.0)), (vec3(-0.5, 0.0, -3.0), vec3(0.5, 2.0, 0.0)));

        let red = Color::rgb(1.0, 0.0, 0.0);
        let mut p = Parts::default();
        p.add(Sphere(1.0).segments(4).color(red));
        p.add(Sphere(1.0));
        let m = MeshData::from_solid(&Group(p).segments(8).color(Color::BLACK)).unwrap();
        assert_eq!((m.vertices[0].color, m.vertices.last().unwrap().color), ([255, 0, 0, 255], [0, 0, 0, 255]));
        assert_eq!(m.vertices.len(), 5 * 3 + 9 * 5);
    }

    #[test]
    fn pictures() {
        let two = || Solid::Group(vec![Cuboid(1.0, 1.0, 1.0).texture("a.png"), Sphere(1.0), Cuboid(2.0, 2.0, 2.0).texture("a.png")]);
        let m = MeshData::from_solid(&two()).unwrap();
        assert_eq!(m.parts.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["", "a.png"]);
        assert_eq!(m.parts[1].1 - m.parts[0].1, 24 * 3);
        assert_eq!(MeshData::from_solid(&two().texture("b.png")).unwrap().parts[0].0, "b.png");
        assert_eq!(MeshData::decode(&m.to_bytes(), &|_| None).unwrap(), m);
        // Two metres show a picture of half a metre four times, on every side.
        let m = MeshData::from_solid(&Cuboid(2.0, 2.0, 2.0).tile(0.5).uv(2.0, 2.0, 0.125, 0.125)).unwrap();
        assert_eq!(m.vertices.len(), 24);
        let corners = [crate::f32_to_f16(1.75), crate::f32_to_f16(2.25)];
        assert!(m.vertices.iter().all(|v| v.uv.iter().all(|x| corners.contains(x))));
    }

    #[test]
    fn bones() {
        // An arm along X: one skin around two bones, and a stiff hand.
        let arm = |soft: f32| solid! {
            Bone("Upper") {
                Tube((0..=20).map(|i| Vec3::X * i as f32 * 0.1), 0.1, 0.1).skin(soft)
                Bone("Lower") {
                    Bone("Hand") { Sphere(0.2) }.offset(1.0, 0.0, 0.0)
                }
                .offset(1.0, 0.0, 0.0)
            }
            .offset(0.0, 5.0, 0.0)
        };
        let m = MeshData::from_solid(&arm(0.2)).unwrap();
        let bones: Vec<_> = m.bones.iter().map(|b| (b.name.as_str(), b.parent, b.rest)).collect();
        assert_eq!(bones, [("Upper", 0, vec3(0.0, 5.0, 0.0)), ("Lower", 1, vec3(1.0, 5.0, 0.0)), ("Hand", 2, vec3(2.0, 5.0, 0.0))]);
        // How much of each point goes to the lower arm or the hand.
        let lower = |s: &Skin| s.iter().filter(|s| s[0] > 1).map(|s| s[1] as f32 / 65535.0).sum::<f32>();
        let tube = m.vertices.iter().zip(&m.skin).filter(|(v, _)| Vec3::from(v.pos).distance(vec3(v.pos[0], 5.0, 0.0)) < 0.101);
        for (v, s) in tube {
            let x = v.pos[0];
            let expected = ((x - 0.8) / 0.4).clamp(0.0, 1.0);
            assert!((lower(s) - expected).abs() < 0.11, "{x}: {v:?}");
        }
        assert!(m.skin.iter().rev().take(100).all(|s| *s == stiff(3)), "the hand is stiff");
        assert_eq!(MeshData::decode(&m.to_bytes(), &|_| None).unwrap(), m);
        assert!(MeshData::from_solid(&solid! { Bone("A") { } Bone("A") { } }).unwrap_err().contains("two bones"));
        assert!(MeshData::from_solid(&solid! { for i in 0..=MAX_BONES { Bone(format!("{i}")) { } } }).is_err());
    }

    #[test]
    fn forks() {
        // Hips with a spine and two legs, and one skin that begins at the hips.
        let m = MeshData::from_solid(&solid! {
            Bone("Hips") {
                Sphere(1.0).stretch(0.5, 1.2, 0.2).skin(0.1)
                Bone("Spine") { }.offset(0.0, 0.3, 0.0)
                for (name, x) in [("Left", -0.2), ("Right", 0.2)] {
                    Bone(name) { Bone(format!("{name} foot")) { }.offset(0.0, -0.8, 0.0) }.offset(x, -0.1, 0.0)
                }
            }
            .offset(0.0, 1.0, 0.0)
        })
        .unwrap();
        let weight = |s: &Skin, name: &str| s.iter().filter(|s| s[0] > 0 && m.bones[s[0] as usize - 1].name.starts_with(name)).map(|s| s[1] as f32 / 65535.0).sum::<f32>();
        let mut both = 0;
        for (v, s) in m.vertices.iter().zip(&m.skin) {
            let [x, y, _] = v.pos;
            assert!((weight(s, "") - 1.0).abs() < 0.001, "all of it goes to bones: {s:?}");
            if y > 1.5 {
                assert!(weight(s, "Spine") > 0.99, "{v:?} {s:?}");
            }
            if y < 0.6 && x.abs() > 0.1 {
                assert!(weight(s, if x < 0.0 { "Left" } else { "Right" }) > 0.99, "{v:?} {s:?}");
            }
            both += (weight(s, "Left") > 0.2 && weight(s, "Right") > 0.2) as u32;
        }
        assert!(both > 0, "it is one piece between the legs");
        // Neighbours are never far apart, or the skin would tear.
        for t in m.indices.chunks_exact(3) {
            let [a, b] = [t[0], t[1]].map(|i| weight(&m.skin[i as usize], "Left"));
            let far = Vec3::from(m.vertices[t[0] as usize].pos).distance(m.vertices[t[1] as usize].pos.into());
            assert!((a - b).abs() <= far * 20.0 + 0.001, "{a} next to {b}, {far} apart");
        }
        // Cut edges get something in between.
        assert_eq!(between(&stiff(1), &stiff(2), 0.25), [[1, 49151], [2, 16384], [0; 2], [0; 2]]);
    }

    #[test]
    fn nonsense_does_no_harm() {
        let nan = f32::NAN;
        let solids = [
            Sphere(nan), Cuboid(1.0, nan, 1.0), RoundedCuboid(1.0, 1.0, 1.0, nan), RoundedCuboid(0.0, 0.0, 0.0, 1.0), Sphere(0.0), Sphere(-1.0), Capsule(1.0, 0.0),
            Lathe([]), Lathe([Vec2::X]), Extrude([], 1.0), Extrude([Vec2::X; 9], 1.0), Extrude([Vec2::ZERO, Vec2::X, Vec2::X * 2.0, Vec2::X * 3.0], 1.0),
            Extrude([vec2(0.0, 0.0), vec2(1.0, 1.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(nan, 3.0)], 1.0),
            Tube([], 1.0, 1.0), Tube([Vec3::X; 5], 1.0, 1.0), Tube([Vec3::X, Vec3::ZERO, Vec3::X], 1.0, 1.0), Tube([Vec3::ZERO, Vec3::splat(nan), Vec3::ONE], 1.0, 1.0),
            Surface(0, 0, |_, _| Vec3::ZERO), Surface(20, 20, |_, _| Vec3::ZERO), Triangles([Vec3::ZERO], [0, 0, 0]), Triangles([Vec3::ZERO], [0, 1, 2]), Triangles([Vec3::ZERO], [0]),
            Solid::Surface { columns: u32::MAX, points: vec![] }, Cuboid(1.0, 1.0, 1.0).stretch(1.0, 0.0, 1.0), Cuboid(1.0, 1.0, 1.0).segments(0), Solid::Group(vec![]).anchor(1.0, 1.0, 1.0),
            Plane(1.0, 1.0), Torus(0.0, 0.0), Sphere(1.0).tile(0.0), Sphere(1.0).skin(nan), solid! { Bone("A") { Bone("B") { Sphere(1.0).skin(1.0) } } },
        ];
        for a in &solids {
            if let Ok(m) = MeshData::from_solid(a) {
                assert!(m.vertices.iter().all(|v| v.pos.iter().all(|x| x.is_finite())), "{a:?}");
            }
            for b in &solids {
                let _ = MeshData::from_solid(&a.clone().subtracting(b.clone()).flat());
            }
        }
    }
}
