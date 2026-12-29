//! Draws user interfaces with what is there already: panels and widgets are vector shapes, and pictures and texts are
//! what they are elsewhere. Cutting off is done here, by drawing a smaller part of each.

use crate::*;

/// A rectangle in units of its canvas, y down.
#[derive(Clone, Copy)]
struct Area {
    min: Vec2,
    max: Vec2,
}
impl Area {
    fn size(&self) -> Vec2 {
        self.max - self.min
    }
    fn and(&self, o: Area) -> Area {
        Area { min: self.min.max(o.min), max: self.max.min(o.max) }
    }
    fn shrink(&self, by: Vec2) -> Area {
        Area { min: self.min + by, max: self.max - by }
    }
    fn around(center: Vec2, size: Vec2) -> Area {
        Area { min: center - size * 0.5, max: center + size * 0.5 }
    }
}

/// The outline of a rectangle with the soft corners of the editor. They begin further from the corner than a circle
/// would, and are squarer. Where there is no room for that, as in pills, they approach a circle.
fn squircle(a: Area, radius: f32, out: &mut Vec<[Vec2; 3]>) {
    const CURVES: usize = 4;
    let size = (radius * 1.55).min(a.size().min_element() * 0.5).max(0.0);
    let n = 2.0 + 1.1 * ((size / radius.max(0.1) - 1.0) / 0.55).clamp(0.0, 1.0);
    let corners = [(a.min, 1.0, 1.0), (vec2(a.max.x, a.min.y), -1.0, 1.0), (a.max, -1.0, -1.0), (vec2(a.min.x, a.max.y), 1.0, -1.0)];
    let first = out.len();
    let mut last: Option<Vec2> = None;
    for (i, (p, sx, sy)) in corners.into_iter().enumerate() {
        let at = |k: usize| {
            let k = if i % 2 == 0 { k } else { CURVES * 2 - k };
            let (s, c) = (k as f32 / (CURVES * 2) as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
            p + vec2(sx, sy) * size * (1.0 - vec2(c.max(0.0).powf(2.0 / n), s.powf(2.0 / n)))
        };
        if let Some(l) = last {
            out.push([l, l.lerp(at(0), 0.5), at(0)]);
        }
        if size > 0.0 {
            // Through the point in the middle of each piece.
            out.extend((0..CURVES).map(|k| [at(k * 2), at(k * 2 + 1) * 2.0 - (at(k * 2) + at(k * 2 + 2)) * 0.5, at(k * 2 + 2)]));
        }
        last = Some(at(CURVES * 2));
    }
    let (from, to) = (last.unwrap(), out[first][0]);
    out.push([from, from.lerp(to, 0.5), to]);
}

/// Mixes colors as people see them, which is what the numbers of a theme are for.
fn mix(a: Color, b: Color, t: f32) -> Color {
    Color(std::array::from_fn(|i| if i == 3 { a.0[3] } else { (a.0[i].max(0.0).powf(1.0 / 2.2) * (1.0 - t) + b.0[i].max(0.0).powf(1.0 / 2.2) * t).max(0.0).powf(2.2) }))
}
fn times(a: Color, b: Color) -> Color {
    Color(std::array::from_fn(|i| a.0[i] * b.0[i]))
}
fn fade(c: Color, by: f32) -> Color {
    Color([c.0[0], c.0[1], c.0[2], c.0[3] * by])
}

/// What a box shows as text, laid out for it: the placeholder while a field is empty, wrapped at the width of the box.
#[cfg(feature = "text")]
pub(crate) fn shown_text(w: &World, e: Entity, p: &UiPlace) -> Option<Text> {
    let mut t = *w.get::<Text>(e)?;
    if t.font.0 == Str::EMPTY {
        t.font = UiTheme::of(w, p).font;
    }
    t.width = p.size.x;
    if let Some(i) = w.get::<UiInput>(e) {
        t.width = 0.0;
        // What someone typed is not a key.
        (t.value, t.localized) = if t.value == Str::EMPTY && w.ui().focused != e { (i.placeholder, true) } else { (t.value, false) };
    }
    Some(t)
}

/// Where a canvas is drawn.
struct Canvas {
    /// From units around its middle, y up.
    base: Affine3A,
    size: Vec2,
    key: (bool, i32, f32),
}

struct Painter<'a> {
    vectors: &'a mut Vectors,
    out: &'a mut Vec<Flat>,
    canvas: &'a Canvas,
    order: u32,
    clip: Area,
}
impl Painter<'_> {
    /// Adds a picture over `area`, or what is left of it, with the piece `uv` of a texture or frame.
    fn quad(&mut self, area: Area, clip: Area, uv: Area, color: Color, texture: u32, frame: u32) {
        let seen = area.and(clip).and(self.clip);
        let s = seen.size();
        if !(s.x > 0.0 && s.y > 0.0 && color.0[3] > 0.0) {
            return; // also if something is not a number
        }
        let part = |p: Vec2| uv.min + uv.size() * (p - area.min) / area.size();
        let (lo, hi) = (part(seen.min), part(seen.max));
        let center = ((seen.min + seen.max - self.canvas.size) * 0.5 * vec2(1.0, -1.0)).extend(0.0);
        let a = self.canvas.base * Affine3A::from_scale_rotation_translation(s.extend(1.0), Quat::IDENTITY, center);
        let (screen, layer, depth) = self.canvas.key;
        self.out.push(Flat { screen, layer, depth, order: self.order, texture, frame, instance: Instance::new(&a, color, [lo.x, lo.y, hi.x, hi.y]) });
        self.order += 1;
    }
    /// A filled shape, or with `border` only a line inside of its edge.
    fn shape(&mut self, area: Area, clip: Area, radius: f32, border: Option<f32>, color: Color) {
        let size = area.size();
        if !(size.min_element() > 0.0 && size.is_finite() && radius.is_finite() && color.0[3] > 0.0) {
            return;
        }
        let mut curves = vec![];
        let whole = Area { min: Vec2::ZERO, max: size };
        squircle(whole, radius, &mut curves);
        if let Some(b) = border {
            let inner = whole.shrink(Vec2::splat(b));
            if inner.size().min_element() > 0.0 {
                squircle(inner, (radius - b).max(0.0), &mut curves);
            }
        }
        let frame = 1 + self.vectors.push(size, &[VectorShape { paint: Paint::Solid([1.0; 4]), even_odd: true, curves }]);
        self.quad(area, clip, Area { min: Vec2::ZERO, max: Vec2::ONE }, color, 0, frame);
    }
}

impl Renderer {
    /// Adds everything on canvases. With `screen`, those that are a `Hud` go over the picture, else into the scene.
    pub(crate) fn draw_ui(&mut self, w: &World, screen: bool, eye: Vec3, fwd: Vec3, out: &mut Vec<Flat>) {
        let mut canvases: HashMap<Entity, Canvas> = HashMap::new();
        for (e, c, p) in w.query::<(Entity, &UiCanvas, &UiPlace)>() {
            let over = screen && c.space == UiSpace::Hud;
            let base = if over { Affine3A::from_scale((2.0 / p.size).extend(0.0)) } else { p.affine(w) };
            let depth = -(Vec3::from(base.translation) - eye).dot(fwd);
            canvases.insert(e, Canvas { base, size: p.size, key: (over, c.layer, if over { 0.0 } else { depth }) });
        }
        if canvases.is_empty() {
            return;
        }
        let ui = w.ui();
        const ALL: Area = Area { min: Vec2::splat(-1e9), max: Vec2::splat(1e9) };
        for (e, p) in w.query::<(Entity, &UiPlace)>() {
            let Some(canvas) = canvases.get(&p.canvas) else { continue };
            let area = Area { min: p.min, max: p.max() };
            // Room for the parts of a box, which lie on top of each other.
            let clip = Area { min: p.clip_min, max: p.clip_max };
            let mut paint = Painter { vectors: &mut self.vectors, out, canvas, order: p.order * 16, clip };
            let theme = UiTheme::of(w, p);
            let alpha = if ui_disabled(w, e) { 0.4 } else { 1.0 };
            let state = if ui.pressed == e { theme.press } else if ui.hovered == e && ui.pressed == Entity::NONE { theme.hover } else { 0.0 };
            let color = |fill: UiFill, own: Color| fade(times(theme.fill(fill), own), alpha);
            let lively = |c: Color| if state > 0.0 { mix(c, theme.text, state) } else { c };

            if let Some(b) = w.get::<UiPanel>(e) {
                let surface = b.fill == UiFill::Surface;
                let radius = if b.radius >= 0.0 { b.radius } else if surface { theme.radius } else { theme.control_radius };
                let border = if b.border >= 0.0 { b.border } else if surface { theme.border } else { 0.0 };
                paint.shape(area, ALL, radius, None, lively(color(b.fill, b.color)));
                if border > 0.0 {
                    let line = if b.fill == UiFill::Custom { b.border_color } else { times(theme.line, b.border_color) };
                    paint.shape(area, ALL, radius, Some(border), fade(line, alpha));
                }
            }
            let (size, middle) = (area.size(), (area.min + area.max) * 0.5);
            if let Some(b) = w.get::<UiBar>(e) {
                paint.shape(area, ALL, size.y * 0.5, None, color(UiFill::Control, Color::WHITE));
                let to = vec2(area.min.x + size.x * b.value.clamp(0.0, 1.0), area.max.y);
                paint.shape(area, Area { max: to, ..area }, size.y * 0.5, None, color(b.fill, b.color));
            }
            if let Some(t) = w.get::<UiToggle>(e) {
                paint.shape(area, ALL, size.y * 0.5, None, lively(color(if t.on { UiFill::Accent } else { UiFill::Control }, Color::WHITE)));
                let d = size.min_element() * 0.76;
                let x = (size.x - size.y).max(0.0) * 0.5;
                paint.shape(Area::around(middle + vec2(if t.on { x } else { -x }, 0.0), Vec2::splat(d)), ALL, d, None, fade(theme.accent_text, alpha));
            }
            if let Some(s) = w.get::<UiSlider>(e) {
                let d = size.min_element();
                let t = ((s.value - s.min) / (s.max - s.min).max(1e-9)).clamp(0.0, 1.0);
                let x = area.min.x + d * 0.5 + (size.x - d) * t;
                let track = Area::around(middle, vec2(size.x, d * 0.36));
                paint.shape(track, ALL, d, None, color(UiFill::Control, Color::WHITE));
                paint.shape(track, Area { max: vec2(x, area.max.y), ..area }, d, None, color(UiFill::Accent, Color::WHITE));
                let knob = Area::around(vec2(x, middle.y), Vec2::splat(d));
                paint.shape(knob, ALL, d, None, lively(fade(theme.accent_text, alpha)));
                // It may be as white as what is behind it.
                paint.shape(knob, ALL, d, Some(theme.border), fade(theme.line, alpha));
            }
            if let Some(s) = w.get::<Sprite>(e)
                && let Some((min, max, frame)) = paint.vectors.frame(w, e, s)
            {
                paint.quad(area, ALL, Area { min, max }, fade(s.color, alpha), s.texture.0.0, frame);
            }
            if ui.focused == e {
                paint.shape(area, ALL, theme.control_radius, Some(2.0), theme.accent);
            }
            #[cfg(feature = "text")]
            if let Some(t) = shown_text(w, e, p) {
                let input = w.get::<UiInput>(e);
                let inner = if input.is_some() { area.shrink(vec2(UI_INPUT_PADDING, 0.0)) } else { ALL };
                let laid = self.fonts.get(w, &t).filter(|l| !l.glyphs.is_empty());
                let s = laid.map_or(Vec2::ZERO, |l| l.size * t.size);
                let mut place = Area::around(middle, s);
                if input.is_some() {
                    // The end stays visible while typing.
                    let x = match t.align {
                        _ if s.x > inner.size().x => inner.max.x - s.x,
                        TextAlign::Left => inner.min.x,
                        TextAlign::Right => inner.max.x - s.x,
                        _ => place.min.x,
                    };
                    (place.min.x, place.max.x) = (x, x + s.x);
                }
                let own = w.get::<Text>(e).map_or(Str::EMPTY, |t| t.value);
                let faint = if input.is_some() && own == Str::EMPTY { 0.5 } else { 1.0 };
                let ink = fade(times(theme.text_on(p.on), t.color), alpha * faint);
                if let Some(l) = laid {
                    let frame = paint.vectors.place(l);
                    paint.quad(place, inner, Area { min: Vec2::ZERO, max: Vec2::ONE }, ink, 0, frame);
                }
                if ui.focused == e && (w.time().elapsed * 1.6).fract() < 0.6 {
                    let caret = vec2(place.max.x + 2.0, middle.y);
                    paint.shape(Area::around(caret, vec2(2.0, t.size * 1.1)), area, 0.0, None, theme.accent);
                }
            }
        }
        // Shows where a hand points.
        if let Some((e, at)) = ui.pointer.filter(|_| w.input().xr.active)
            && let Some(canvas) = canvases.get(&e)
        {
            let mut paint = Painter { vectors: &mut self.vectors, out, canvas, order: u32::MAX - 1, clip: ALL };
            paint.shape(Area::around(at, Vec2::splat(12.0)), ALL, 12.0, None, Color([1.0, 1.0, 1.0, 0.8]));
        }
    }
}
