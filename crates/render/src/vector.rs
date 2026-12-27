//! Vector images. Their curves go to the GPU as they are, and the fragment shader works out how much of
//! each pixel a shape covers. There are no pixels to choose in advance: edges are sharp at any size, from
//! any angle, and the memory needed does not depend on how large something is drawn.
//!
//! A shape is split into quadratic curves that only ever go one way in x and in y, so that a ray crosses
//! each at most once. They are sorted into horizontal and vertical bands: a pixel only looks at the few
//! curves in its row and its column.

use bytemuck::{Pod, Zeroable};
use dumb_engine::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    /// Linear RGBA.
    Solid([f32; 4]),
    /// Linear from (0,0) to (1,0), or radial from the centre of the unit circle, after `to_unit` (two
    /// rows of an affine matrix) was applied. Stops are positions and sRGB colours.
    Gradient { radial: bool, to_unit: [[f32; 3]; 2], stops: Vec<(f32, [f32; 4])> },
}

/// A filled outline of closed contours. Strokes are turned into these on import.
#[derive(Clone, Debug, PartialEq)]
pub struct VectorShape {
    pub paint: Paint,
    pub even_odd: bool,
    /// Start, control and end point of quadratic curves, y down.
    pub curves: Vec<[Vec2; 3]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VectorImage {
    pub size: Vec2,
    /// Frames of an animation, or just one.
    pub frames: Vec<Vec<VectorShape>>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GpuPath {
    bounds: [f32; 4],
    /// Colour, or the first row of the gradient's matrix.
    paint: [f32; 4],
    paint2: [f32; 4],
    size: [f32; 2],
    /// Start of the band table, and number of rows | columns << 8 | even-odd << 16 | paint << 17.
    bands: u32,
    flags: u32,
    stops: u32,
    stop_count: u32,
    /// Where the curves are, relative to the image. Letters of a text share theirs.
    offset: [f32; 2],
}

/// Shapes in the layout the shader reads.
#[derive(Default)]
pub(crate) struct Packed {
    pub paths: Vec<GpuPath>,
    pub data: Vec<u32>,
}

/// Splits a curve where it turns around in x or y.
fn monotone(c: [Vec2; 3], out: &mut Vec<[Vec2; 3]>) {
    let turn = |a: f32, b: f32, c: f32| {
        let t = (a - b) / (a - 2.0 * b + c);
        (t > 1e-4 && t < 1.0 - 1e-4).then_some(t)
    };
    let mut ts: Vec<f32> = [turn(c[0].x, c[1].x, c[2].x), turn(c[0].y, c[1].y, c[2].y)].into_iter().flatten().collect();
    ts.sort_by(f32::total_cmp);
    let (mut rest, mut done) = (c, 0.0);
    for t in ts {
        let t = (t - done) / (1.0 - done);
        let (a, b) = (rest[0].lerp(rest[1], t), rest[1].lerp(rest[2], t));
        let m = a.lerp(b, t);
        out.push([rest[0], a, m]);
        rest = [m, b, rest[2]];
        done += t * (1.0 - done);
    }
    out.push(rest);
    // Rounding may leave the control point slightly outside of the ends.
    for c in out.iter_mut() {
        c[1] = c[1].clamp(c[0].min(c[2]), c[0].max(c[2]));
    }
}

impl Packed {
    /// Adds a path that uses the curves of an earlier one, somewhere else in an image of size `size`.
    #[cfg(feature = "text")]
    pub fn place(&mut self, path: u32, at: Vec2, size: Vec2) {
        let mut p = self.paths[path as usize];
        for (b, o) in p.bounds.iter_mut().zip([at.x, at.y, at.x, at.y]) {
            *b += o;
        }
        (p.offset, p.size) = (at.to_array(), size.to_array());
        self.paths.push(p);
    }
    pub fn add(&mut self, shape: &VectorShape, size: Vec2) {
        let mut curves = vec![];
        for c in &shape.curves {
            let mut v = vec![];
            monotone(*c, &mut v);
            curves.extend(v);
        }
        let (lo, hi) = curves.iter().flatten().fold((Vec2::MAX, Vec2::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let mut path = GpuPath { size: size.to_array(), ..GpuPath::zeroed() };
        if curves.is_empty() || !lo.is_finite() || !hi.is_finite() {
            self.paths.push(path); // keeps shapes of different frames aligned
            return;
        }
        let first = self.data.len() as u32;
        self.data.extend(curves.iter().flatten().flat_map(|p| p.to_array()).map(f32::to_bits));
        let n = (curves.len() / 3).clamp(1, 64) as u32;
        path.bounds = [lo.x, lo.y, hi.x, hi.y];
        path.bands = self.data.len() as u32;
        path.flags = n | n << 8 | (shape.even_odd as u32) << 16;
        // Rows and then columns, each with where its list of curves starts and how long that is.
        let table = self.data.len();
        self.data.resize(table + n as usize * 4, 0);
        for axis in 0..2 {
            // The ray runs along the other axis; the curves reaching furthest come first, so that the
            // shader can stop at the first one that lies behind the pixel.
            let mut order: Vec<usize> = (0..curves.len()).collect();
            let reach = |i: usize| curves[i][0][axis].max(curves[i][2][axis]);
            order.sort_by(|a, b| reach(*b).total_cmp(&reach(*a)));
            let across = 1 - axis;
            let (from, step) = (lo[across], ((hi - lo)[across] / n as f32).max(1e-12));
            // Slightly wider than the shader's idea of a band, which may round differently.
            let slack = (hi - lo)[across] * 1e-4;
            for b in 0..n {
                let (b0, b1) = (from + step * b as f32 - slack, from + step * (b + 1) as f32 + slack);
                let start = self.data.len();
                self.data.extend(
                    order
                        .iter()
                        .filter(|&&i| {
                            let (p, q) = (curves[i][0][across], curves[i][2][across]);
                            // Curves running exactly along the ray are never crossed.
                            p != q && p.min(q) <= b1 && p.max(q) >= b0
                        })
                        .map(|&i| first + i as u32 * 6),
                );
                let at = table + (axis * n as usize + b as usize) * 2;
                self.data[at] = start as u32;
                self.data[at + 1] = (self.data.len() - start) as u32;
            }
        }
        match &shape.paint {
            Paint::Solid(c) => path.paint = *c,
            Paint::Gradient { radial, to_unit: [a, b], stops } => {
                path.flags |= (1 + *radial as u32) << 17;
                path.paint = [a[0], a[1], a[2], 0.0];
                path.paint2 = [b[0], b[1], b[2], 0.0];
                (path.stops, path.stop_count) = (self.data.len() as u32, stops.len() as u32);
                self.data.extend(stops.iter().flat_map(|(t, c)| [*t, c[0], c[1], c[2], c[3]]).map(f32::to_bits));
            }
        }
        self.paths.push(path);
    }
}

fn mix4(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

impl VectorImage {
    /// The picture between two frames. Shapes that match, with the same number of curves, change
    /// smoothly; others switch when `t` reaches 1.
    pub fn between(&self, a: usize, b: usize, t: f32) -> Vec<VectorShape> {
        let (a, b) = (&self.frames[a], &self.frames[b]);
        a.iter()
            .enumerate()
            .map(|(i, x)| match b.get(i).filter(|y| y.curves.len() == x.curves.len()) {
                Some(y) => VectorShape {
                    paint: match (&x.paint, &y.paint) {
                        (Paint::Solid(p), Paint::Solid(q)) => Paint::Solid(mix4(*p, *q, t)),
                        (Paint::Gradient { radial, to_unit: m, stops: p }, Paint::Gradient { radial: r2, to_unit: n, stops: q })
                            if radial == r2 && p.len() == q.len() =>
                        {
                            Paint::Gradient {
                                radial: *radial,
                                to_unit: std::array::from_fn(|r| std::array::from_fn(|c| m[r][c] + (n[r][c] - m[r][c]) * t)),
                                stops: p.iter().zip(q).map(|(p, q)| (p.0 + (q.0 - p.0) * t, mix4(p.1, q.1, t))).collect(),
                            }
                        }
                        (p, _) => p.clone(),
                    },
                    even_odd: x.even_odd,
                    curves: x.curves.iter().zip(&y.curves).map(|(p, q)| std::array::from_fn(|k| p[k].lerp(q[k], t))).collect(),
                },
                None => x.clone(),
            })
            .collect()
    }

    pub fn load(w: &World, path: &str) -> Result<(VectorImage, Vec<String>), String> {
        Self::decode(&w.read_asset(path).ok_or("cannot read file")?)
    }

    /// Whether an asset is drawn by this module rather than as pixels.
    pub fn is_vector(path: &str) -> bool {
        path.get(path.len().wrapping_sub(4)..).is_some_and(|e| e.eq_ignore_ascii_case(".svg"))
    }

    /// Decodes a baked image or SVG. Also returns what could not be imported.
    pub fn decode(b: &[u8]) -> Result<(VectorImage, Vec<String>), String> {
        if b.starts_with(MAGIC) {
            return Self::from_bytes(&b[MAGIC.len()..]).ok_or("damaged vector image".into()).map(|v| (v, vec![]));
        }
        #[cfg(feature = "svg")]
        return svg::import(b);
        #[cfg(not(feature = "svg"))]
        Err("this build only reads baked vector images".into())
    }

    // ---- baked format --------------------------------------------------------------------------

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = MAGIC.to_vec();
        let f = |o: &mut Vec<u8>, v: &[f32]| v.iter().for_each(|v| o.extend(v.to_le_bytes()));
        let n = |o: &mut Vec<u8>, v: usize| o.extend((v as u32).to_le_bytes());
        f(&mut o, &self.size.to_array());
        n(&mut o, self.frames.len());
        for frame in &self.frames {
            n(&mut o, frame.len());
            for s in frame {
                let (kind, stops) = match &s.paint {
                    Paint::Solid(_) => (0, 0),
                    Paint::Gradient { radial, stops, .. } => (1 + *radial as usize, stops.len()),
                };
                n(&mut o, s.even_odd as usize | kind << 1 | stops << 8);
                match &s.paint {
                    Paint::Solid(c) => f(&mut o, c),
                    Paint::Gradient { to_unit, stops, .. } => {
                        f(&mut o, to_unit.as_flattened());
                        stops.iter().for_each(|(t, c)| f(&mut o, &[*t, c[0], c[1], c[2], c[3]]));
                    }
                }
                n(&mut o, s.curves.len());
                // Curves mostly start where the last one ended.
                let mut last = Vec2::NAN;
                for c in &s.curves {
                    let joined = c[0] == last;
                    o.push(joined as u8);
                    c.iter().skip(joined as usize).for_each(|p| f(&mut o, &p.to_array()));
                    last = c[2];
                }
            }
        }
        o
    }

    fn from_bytes(b: &[u8]) -> Option<VectorImage> {
        struct R<'a>(&'a [u8]);
        impl R<'_> {
            fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
                let (a, b) = self.0.split_first_chunk::<N>()?;
                self.0 = b;
                Some(*a)
            }
            fn f<const N: usize>(&mut self) -> Option<[f32; N]> {
                let mut o = [0.0; N];
                for o in &mut o {
                    *o = f32::from_le_bytes(self.take()?);
                }
                Some(o)
            }
            fn n(&mut self) -> Option<usize> {
                Some(u32::from_le_bytes(self.take()?) as usize)
            }
        }
        let mut r = R(b);
        let mut v = VectorImage { size: r.f::<2>()?.into(), frames: vec![] };
        // Lengths are not trusted: vectors grow as data really arrives.
        for _ in 0..r.n()? {
            let mut frame = vec![];
            for _ in 0..r.n()? {
                let flags = r.n()?;
                let paint = match flags >> 1 & 3 {
                    0 => Paint::Solid(r.f()?),
                    k => {
                        let m = r.f::<6>()?;
                        let mut stops = vec![];
                        for _ in 0..flags >> 8 {
                            let s = r.f::<5>()?;
                            stops.push((s[0], [s[1], s[2], s[3], s[4]]));
                        }
                        Paint::Gradient { radial: k == 2, to_unit: [[m[0], m[1], m[2]], [m[3], m[4], m[5]]], stops }
                    }
                };
                let (mut curves, mut last) = (vec![], Vec2::ZERO);
                for _ in 0..r.n()? {
                    let a = if r.take::<1>()?[0] == 1 { last } else { r.f::<2>()?.into() };
                    let p = r.f::<4>()?;
                    last = vec2(p[2], p[3]);
                    curves.push([a, vec2(p[0], p[1]), last]);
                }
                frame.push(VectorShape { paint, even_odd: flags & 1 == 1, curves });
            }
            v.frames.push(frame);
        }
        Some(v)
    }
}
const MAGIC: &[u8; 8] = b"DVEC\0\0\0\x01";

/// Approximates a cubic with as many quadratics as the tolerance asks for.
#[cfg(any(feature = "svg", feature = "text"))]
pub(crate) fn cubic([a, b, c, d]: [Vec2; 4], tolerance: f32, out: &mut Vec<[Vec2; 3]>) {
    let err = (d - 3.0 * c + 3.0 * b - a).length() * 3f32.sqrt() / 36.0;
    let n = (err / tolerance).cbrt().ceil().clamp(1.0, 32.0) as usize;
    let at = |t: f32| {
        let u = 1.0 - t;
        a * (u * u * u) + b * (3.0 * u * u * t) + c * (3.0 * u * t * t) + d * (t * t * t)
    };
    let slope = |t: f32| {
        let u = 1.0 - t;
        (b - a) * (3.0 * u * u) + (c - b) * (6.0 * u * t) + (d - c) * (3.0 * t * t)
    };
    let mut p = a;
    for i in 0..n {
        let (t0, t1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        let q = if i + 1 == n { d } else { at(t1) };
        // The control point that keeps the middle of the piece where it is.
        let h = (t1 - t0) / 4.0;
        let ctrl = (p + slope(t0) * h * 2.0 + q - slope(t1) * h * 2.0) * 0.5;
        out.push([p, ctrl, q]);
        p = q;
    }
}

#[cfg(feature = "svg")]
mod svg {
    use super::*;
    use usvg::tiny_skia_path::{Path, PathSegment};

    /// How far curves may be off, relative to the size of the image.
    const TOLERANCE: f32 = 2e-5;

    pub fn import(b: &[u8]) -> Result<(VectorImage, Vec<String>), String> {
        let tree = usvg::Tree::from_data(b, &usvg::Options::default(), &usvg::Resolvers::default()).map_err(|e| e.to_string())?;
        let size = vec2(tree.size().width(), tree.size().height());
        let mut im = Import { tolerance: size.max_element() * TOLERANCE, out: vec![], missing: vec![] };
        if String::from_utf8_lossy(b).contains("<text") {
            im.miss("text (convert it to paths)");
        }
        // Top-level groups named frame1, frame2, ... are the frames of an animation.
        let is_frame = |n: &usvg::Node| matches!(n, usvg::Node::Group(_)) && n.id().to_lowercase().starts_with("frame");
        let mut top = tree.root();
        // The importer may wrap everything in one more group.
        while let [usvg::Node::Group(g)] = top.children()
            && !is_frame(&top.children()[0])
        {
            top = g;
        }
        let mut frames = vec![];
        if top.children().iter().any(is_frame) {
            // Anything else is background, shown in every frame.
            let split = |im: &mut Import, n: &usvg::Node| {
                im.node(n, top.opacity().get());
                std::mem::take(&mut im.out)
            };
            let (mut common, mut own): (Vec<VectorShape>, Vec<Vec<VectorShape>>) = Default::default();
            for n in top.children() {
                let s = split(&mut im, n);
                if is_frame(n) { own.push(s) } else { common.extend(s) }
            }
            frames.extend(own.into_iter().map(|f| [common.clone(), f].concat()));
        } else {
            im.group(tree.root(), 1.0);
            frames.push(im.out);
        }
        Ok((VectorImage { size, frames }, im.missing))
    }

    struct Import {
        tolerance: f32,
        out: Vec<VectorShape>,
        missing: Vec<String>,
    }
    impl Import {
        fn miss(&mut self, what: &str) {
            if !self.missing.iter().any(|m| m == what) {
                self.missing.push(what.into());
            }
        }
        fn group(&mut self, g: &usvg::Group, opacity: f32) {
            if g.clip_path().is_some() {
                self.miss("clip paths");
            }
            if g.mask().is_some() {
                self.miss("masks");
            }
            if !g.filters().is_empty() {
                self.miss("filters");
            }
            if g.blend_mode() != usvg::BlendMode::Normal {
                self.miss("blend modes");
            }
            g.children().iter().for_each(|n| self.node(n, opacity * g.opacity().get()));
        }
        fn node(&mut self, n: &usvg::Node, opacity: f32) {
            match n {
                usvg::Node::Group(g) => self.group(g, opacity),
                usvg::Node::Path(p) if p.is_visible() => self.path(p, opacity),
                usvg::Node::Image(_) => self.miss("embedded pictures"),
                _ => {}
            }
        }

        fn path(&mut self, p: &usvg::Path, opacity: f32) {
            let fill = |im: &mut Self| {
                if let Some(f) = p.fill()
                    && let Some(paint) = im.paint(f.paint(), f.opacity().get() * opacity, p.abs_transform())
                {
                    im.outline(p.data(), p.abs_transform(), paint, f.rule() == usvg::FillRule::EvenOdd);
                }
            };
            let stroke = |im: &mut Self| {
                if let Some(s) = p.stroke()
                    && let Some(paint) = im.paint(s.paint(), s.opacity().get() * opacity, p.abs_transform())
                {
                    let t = p.abs_transform();
                    let style = s.to_tiny_skia();
                    let dashed = style.dash.as_ref().and_then(|d| p.data().dash(d, 1.0));
                    // The accuracy of the outline follows from this scale.
                    let (sx, sy) = t.get_scale();
                    let scale = (0.1 / im.tolerance).clamp(1.0, 1000.0) * sx.max(sy).max(1e-3);
                    if let Some(o) = dashed.as_ref().unwrap_or(p.data()).stroke(&style, scale) {
                        im.outline(&o, t, paint, false);
                    }
                }
            };
            if p.paint_order() == usvg::PaintOrder::FillAndStroke {
                fill(self);
                stroke(self);
            } else {
                stroke(self);
                fill(self);
            }
        }

        fn paint(&mut self, p: &usvg::Paint, opacity: f32, to_image: usvg::Transform) -> Option<Paint> {
            let rgb = |c: usvg::Color, a: f32| [c.red as f32 / 255.0, c.green as f32 / 255.0, c.blue as f32 / 255.0, a * opacity];
            let (radial, g, m): (bool, &usvg::BaseGradient, Affine3A) = match p {
                usvg::Paint::Color(c) => {
                    let c = rgb(*c, 1.0);
                    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
                    return Some(Paint::Solid([lin(c[0]), lin(c[1]), lin(c[2]), c[3]]));
                }
                usvg::Paint::LinearGradient(g) => {
                    let (a, d) = (vec2(g.x1(), g.y1()), vec2(g.x2() - g.x1(), g.y2() - g.y1()));
                    let m = Mat3::from_cols(d.extend(0.0), vec3(-d.y, d.x, 0.0), Vec3::Z);
                    (false, g, Affine3A::from_mat3_translation(m, a.extend(0.0)))
                }
                usvg::Paint::RadialGradient(g) => {
                    if (g.fx() - g.cx()).abs() + (g.fy() - g.cy()).abs() > 1e-3 * g.r().get() {
                        self.miss("off-centre focal points of radial gradients");
                    }
                    let r = g.r().get();
                    (true, g, Affine3A::from_scale_rotation_translation(vec3(r, r, 1.0), Quat::IDENTITY, vec3(g.cx(), g.cy(), 0.0)))
                }
                usvg::Paint::Pattern(_) => {
                    self.miss("patterns");
                    return None;
                }
            };
            if g.spread_method() != usvg::SpreadMethod::Pad {
                self.miss("repeating gradients");
            }
            let affine = |t: usvg::Transform| {
                Affine3A::from_mat3_translation(Mat3::from_cols(vec3(t.sx, t.ky, 0.0), vec3(t.kx, t.sy, 0.0), Vec3::Z), vec3(t.tx, t.ty, 0.0))
            };
            let m = (affine(to_image) * affine(g.transform()) * m).inverse();
            let row = |r: usize| [m.x_axis[r], m.y_axis[r], m.translation[r]];
            let stops = g.stops().iter().map(|s| (s.offset().get(), rgb(s.color(), s.opacity().get()))).collect();
            Some(Paint::Gradient { radial, to_unit: [row(0), row(1)], stops })
        }

        fn outline(&mut self, p: &Path, t: usvg::Transform, paint: Paint, even_odd: bool) {
            let pt = |mut p: usvg::tiny_skia_path::Point| {
                t.map_point(&mut p);
                vec2(p.x, p.y)
            };
            let mut curves: Vec<[Vec2; 3]> = vec![];
            let line = |a: Vec2, b: Vec2| [a, a.lerp(b, 0.5), b];
            let (mut start, mut at) = (Vec2::ZERO, Vec2::ZERO);
            for s in p.segments() {
                match s {
                    PathSegment::MoveTo(p) => {
                        // Filling closes open contours.
                        if at != start {
                            curves.push(line(at, start));
                        }
                        start = pt(p);
                        at = start;
                    }
                    PathSegment::LineTo(p) => {
                        curves.push(line(at, pt(p)));
                        at = pt(p);
                    }
                    PathSegment::QuadTo(c, p) => {
                        curves.push([at, pt(c), pt(p)]);
                        at = pt(p);
                    }
                    PathSegment::CubicTo(b, c, p) => {
                        let (b, c, p) = (pt(b), pt(c), pt(p));
                        cubic([at, b, c, p], self.tolerance, &mut curves);
                        at = p;
                    }
                    PathSegment::Close => {
                        if at != start {
                            curves.push(line(at, start));
                        }
                        at = start;
                    }
                }
            }
            if at != start {
                curves.push(line(at, start));
            }
            if !curves.is_empty() {
                self.out.push(VectorShape { paint, even_odd, curves });
            }
        }
    }
}

#[cfg(all(test, feature = "svg"))]
mod tests {
    use super::*;

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
        <defs><linearGradient id="g"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#00f" stop-opacity=".5"/></linearGradient></defs>
        <circle cx="25" cy="25" r="20" fill="url(#g)"/><path d="M60 10h30v30h-30z" fill="none" stroke="#0f0" stroke-width="4"/></svg>"##;

    #[test]
    fn imports_and_bakes() {
        let (v, missing) = VectorImage::decode(SVG.as_bytes()).unwrap();
        assert!(missing.is_empty(), "{missing:?}");
        assert_eq!((v.size, v.frames.len(), v.frames[0].len()), (vec2(100.0, 50.0), 1, 2));
        for c in &v.frames[0][0].curves {
            for t in [0.0f32, 0.3, 0.5, 1.0] {
                let p = c[0].lerp(c[1], t).lerp(c[1].lerp(c[2], t), t);
                assert!((p.distance(vec2(25.0, 25.0)) - 20.0).abs() < 0.01, "{p}");
            }
        }
        let b = v.to_bytes();
        assert_eq!(VectorImage::decode(&b).unwrap().0, v);
        for n in 0..b.len() {
            assert!(n < 8 || VectorImage::decode(&b[..n]).is_err(), "cut off at {n}");
        }
    }

    #[test]
    fn frames_and_what_is_missing() {
        let s = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#fff"/>
            <g id="frame1"><path d="M0 0h2v2h-2z"/></g><g id="frame2"><path d="M4 4h2v2h-2z" fill="#f00"/></g><text>hi</text></svg>"##;
        let (v, missing) = VectorImage::decode(s.as_bytes()).unwrap();
        assert_eq!(v.frames.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
        assert_eq!(missing.len(), 1);
        let m = v.between(0, 1, 0.5);
        assert_eq!(m[1].curves[0][0], vec2(2.0, 2.0));
        assert_eq!(m[1].paint, Paint::Solid([0.5, 0.0, 0.0, 1.0]));
        assert!(VectorImage::decode(b"<svg").is_err());
    }
}
