//! Text from font outlines, drawn as vector shapes: sharp at any size without a glyph atlas. A glyph's
//! curves are stored once; a text only adds a small header per letter.

use crate::vector::{Packed, Paint, VectorShape, cubic};
use dumb_engine::*;
use std::collections::HashMap;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// What a layout depends on: value, font, width, alignment, translated, version of the translations.
type Key = (u32, u32, u32, u32, bool, u32);

pub(crate) struct Laid {
    /// Glyphs as (path in the static part, position).
    pub glyphs: Vec<(u32, Vec2)>,
    /// In multiples of the font size.
    pub size: Vec2,
    used: bool,
}

#[derive(Default)]
pub(crate) struct Fonts {
    /// By asset id. `None` could not be read.
    fonts: HashMap<u32, Option<Vec<u8>>>,
    /// All fonts of the project, for letters that the chosen one lacks.
    project: Option<Vec<u32>>,
    /// Path of a glyph, by font and glyph id. `None` is blank.
    glyphs: HashMap<(u32, u16), Option<u32>>,
    laid: HashMap<Key, Laid>,
}

fn key(w: &World, t: &Text) -> Key {
    let v = if t.localized { w.resource::<Locales>().map_or(0, |l| l.version) } else { 0 };
    (t.value.0, t.font.0.0, t.width.to_bits(), t.align.0, t.localized, v)
}

/// Collects an outline in ems, y down.
struct Outline {
    scale: f32,
    start: Vec2,
    at: Vec2,
    curves: Vec<[Vec2; 3]>,
}
impl Outline {
    fn p(&self, x: f32, y: f32) -> Vec2 {
        vec2(x, -y) * self.scale
    }
    fn to(&mut self, p: Vec2) {
        if p != self.at {
            self.curves.push([self.at, self.at.lerp(p, 0.5), p]);
            self.at = p;
        }
    }
}
impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.to(self.start);
        self.start = self.p(x, y);
        self.at = self.start;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.to(self.p(x, y))
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let e = self.p(x, y);
        self.curves.push([self.at, self.p(x1, y1), e]);
        self.at = e;
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let e = self.p(x, y);
        cubic([self.at, self.p(x1, y1), self.p(x2, y2), e], 5e-5, &mut self.curves);
        self.at = e;
    }
    fn close(&mut self) {
        self.to(self.start)
    }
}

/// Lines may break after these without a space.
fn breaks_anywhere(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF | 0xF1900..=0xF19FF)
}

impl Fonts {
    pub fn is_font(path: &str) -> bool {
        let p = path.to_lowercase();
        [".ttf", ".otf", ".ttc"].iter().any(|e| p.ends_with(e))
    }

    pub fn get(&self, w: &World, t: &Text) -> Option<&Laid> {
        self.laid.get(&key(w, t))
    }

    /// Lays out every text that is new, and forgets those no longer there. Returns whether glyphs were
    /// added to `packed`.
    pub fn update(&mut self, w: &mut World, texts: Vec<Text>, packed: &mut Packed, failed: &mut Vec<String>) -> bool {
        let todo: Vec<(Key, Text)> = texts.into_iter().filter(|t| t.value != Str::EMPTY).map(|t| (key(w, &t), t)).collect();
        if todo.is_empty() && self.laid.is_empty() {
            return false;
        }
        let before = packed.paths.len();
        self.laid.values_mut().for_each(|l| l.used = false);
        for (k, t) in todo {
            if let Some(l) = self.laid.get_mut(&k) {
                l.used = true;
                continue;
            }
            if self.project.is_none() {
                let all: Vec<String> = w.list_assets("").into_iter().filter(|p| Self::is_font(p)).collect();
                if all.is_empty() {
                    failed.push("text needs a font: put a .ttf or .otf file into assets/".into());
                }
                self.project = Some(all.iter().map(|p| w.asset(p).0.0).collect());
            }
            let l = self.lay_out(w, &t, packed, failed);
            self.laid.insert(k, l);
        }
        self.laid.retain(|_, l| l.used);
        packed.paths.len() != before
    }

    fn lay_out(&mut self, w: &World, t: &Text, packed: &mut Packed, failed: &mut Vec<String>) -> Laid {
        let raw = w.str(t.value);
        let text = if t.localized { w.tr(raw) } else { raw };
        let mut order: Vec<u32> = [t.font.0.0].into_iter().filter(|i| *i != 0).collect();
        order.extend(self.project.iter().flatten().filter(|i| **i != t.font.0.0));
        for &id in &order {
            let path = w.str(Str(id));
            self.fonts.entry(id).or_insert_with(|| {
                let b = w.read_asset(path).filter(|b| Face::parse(b, 0).is_ok());
                if b.is_none() {
                    failed.push(format!("{path}: not a readable font"));
                }
                b
            });
        }
        let faces: Vec<(u32, Face)> = order.iter().filter_map(|i| Some((*i, Face::parse(self.fonts[i].as_ref()?, 0).ok()?))).collect();
        let mut out = Laid { glyphs: vec![], size: Vec2::ZERO, used: true };
        let Some((_, main)) = faces.first() else { return out };
        let em = |f: &Face, v: i16| v as f32 / f.units_per_em() as f32;
        let (ascent, descent) = (em(main, main.ascender()), em(main, main.descender()));
        let line_height = ascent - descent + em(main, main.line_gap());
        let wrap = if t.width > 0.0 { t.width / t.size.max(1e-6) } else { f32::INFINITY };

        // Lines of (path, x), and where each ends.
        let mut lines: Vec<(Vec<(u32, f32)>, f32)> = vec![(vec![], 0.0)];
        let mut x = 0.0;
        // Where the line can be broken: number of glyphs, x of the break and of what follows.
        let mut spot: Option<(usize, f32, f32)> = None;
        let mut last: Option<(u32, GlyphId)> = None;
        for c in text.chars() {
            if c == '\n' {
                lines.push((vec![], 0.0));
                (x, spot, last) = (0.0, None, None);
                continue;
            }
            let (font, face, g) = faces.iter().find_map(|(i, f)| Some((*i, f, f.glyph_index(c)?))).unwrap_or((faces[0].0, main, GlyphId(0)));
            if let Some((_, l)) = last.filter(|l| l.0 == font)
                && let Some(kern) = face.tables().kern
            {
                x += kern.subtables.into_iter().filter(|s| s.horizontal && !s.variable).find_map(|s| s.glyphs_kerning(l, g)).map_or(0.0, |k| em(face, k));
            }
            last = Some((font, g));
            let advance = face.glyph_hor_advance(g).map_or(0.5, |a| a as f32 / face.units_per_em() as f32);
            if breaks_anywhere(c) && x > 0.0 {
                spot = Some((lines.last().unwrap().0.len(), x, x));
            }
            if x + advance > wrap && c != ' '
                && let Some((n, end, from)) = spot.take()
            {
                let line = lines.last_mut().unwrap();
                let rest: Vec<(u32, f32)> = line.0.split_off(n).into_iter().map(|(g, gx)| (g, gx - from)).collect();
                line.1 = end;
                lines.push((rest, 0.0));
                x -= from;
            }
            let path = *self.glyphs.entry((font, g.0)).or_insert_with(|| {
                let mut o = Outline { scale: 1.0 / face.units_per_em() as f32, start: Vec2::ZERO, at: Vec2::ZERO, curves: vec![] };
                face.outline_glyph(g, &mut o)?;
                (!o.curves.is_empty()).then(|| {
                    packed.add(&VectorShape { paint: Paint::Solid([1.0; 4]), even_odd: false, curves: o.curves }, Vec2::ONE);
                    packed.paths.len() as u32 - 1
                })
            });
            let line = lines.last_mut().unwrap();
            if let Some(p) = path {
                line.0.push((p, x));
            }
            if c == ' ' {
                spot = Some((line.0.len(), x, x + advance));
            }
            x += advance;
            line.1 = x;
        }
        let widest = lines.iter().map(|l| l.1).fold(0.0, f32::max);
        let width = if wrap.is_finite() { wrap } else { widest };
        out.size = vec2(width.max(1e-3), line_height * (lines.len() - 1) as f32 + ascent - descent);
        for (i, (glyphs, w)) in lines.into_iter().enumerate() {
            let shift = (width - w)
                * match t.align {
                    TextAlign::Left => 0.0,
                    TextAlign::Right => 1.0,
                    _ => 0.5,
                };
            let y = ascent + line_height * i as f32;
            out.glyphs.extend(glyphs.into_iter().map(|(g, x)| (g, vec2(x + shift, y))));
        }
        out
    }
}

/// Maps a unit quad onto a text of the given size (in ems).
pub(crate) fn text_quad(t: &Text, size: Vec2) -> Affine3A {
    let s = size * t.size;
    // Without a fixed width the position is where the text starts, its middle or its end.
    let x = match t.align {
        _ if t.width > 0.0 => 0.0,
        TextAlign::Left => s.x * 0.5,
        TextAlign::Right => s.x * -0.5,
        _ => 0.0,
    };
    Affine3A::from_scale_rotation_translation(s.extend(1.0), Quat::IDENTITY, vec3(x, 0.0, 0.0))
}
