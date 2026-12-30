//! Colours, fonts, icons and the squircle look.

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextStyle, Vec2, Visuals,
    epaint::{ClippedShape, PathShape, PathStroke, RectShape},
    pos2, vec2,
};

#[derive(Clone, Copy)]
pub struct Palette {
    /// Behind everything.
    pub window: Color32,
    /// Navigator, inspector and debug area.
    pub panel: Color32,
    /// Text editor and canvas background.
    pub canvas: Color32,
    /// Cards inside panels.
    pub card: Color32,
    pub field: Color32,
    pub hover: Color32,
    pub press: Color32,
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub select: Color32,
    pub red: Color32,
    pub yellow: Color32,
    pub green: Color32,
    pub code: Code,
}
#[derive(Clone, Copy)]
pub struct Code {
    pub keyword: Color32,
    pub ty: Color32,
    pub function: Color32,
    pub property: Color32,
    pub string: Color32,
    pub number: Color32,
    pub comment: Color32,
    pub attribute: Color32,
}

const fn c(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Neutral greys with a trace of blue, in clear steps: the deeper something is, the darker.
pub const DARK: Palette = Palette {
    window: c(0x0E0F12),
    panel: c(0x191A1F),
    canvas: c(0x131418),
    card: c(0x212329),
    field: c(0x2A2C34),
    hover: c(0x33363F),
    press: c(0x3E424D),
    line: c(0x2B2D35),
    text: c(0xE6E7EB),
    dim: c(0x9A9DA8),
    faint: c(0x62656F),
    accent: c(0x3D9BFF),
    select: c(0x1F4E85),
    red: c(0xFF6259),
    yellow: c(0xFFC94A),
    green: c(0x4CD07D),
    code: Code {
        keyword: c(0xFF7AB2),
        ty: c(0x6BDFFF),
        function: c(0x78C2B3),
        property: c(0xB281EB),
        string: c(0xFF8170),
        number: c(0xD9C97C),
        comment: c(0x7F8C98),
        attribute: c(0xFFA14F),
    },
};
pub const LIGHT: Palette = Palette {
    window: c(0xE4E5EA),
    panel: c(0xF6F6F9),
    canvas: c(0xFFFFFF),
    card: c(0xFFFFFF),
    field: c(0xE9EAEF),
    hover: c(0xDEE0E7),
    press: c(0xD0D3DC),
    line: c(0xDCDEE5),
    text: c(0x1D1E22),
    dim: c(0x666974),
    faint: c(0xA0A3AD),
    accent: c(0x0A6FE8),
    select: c(0xB9D8FF),
    red: c(0xD93A30),
    yellow: c(0xB37B00),
    green: c(0x1E9E50),
    code: Code {
        keyword: c(0xAD3DA4),
        ty: c(0x23718C),
        function: c(0x326D74),
        property: c(0x6C36A9),
        string: c(0xD12F1B),
        number: c(0x272AD8),
        comment: c(0x707F8C),
        attribute: c(0x947100),
    },
};

pub fn palette(ctx: &egui::Context) -> Palette {
    if ctx.global_style().visuals.dark_mode { DARK } else { LIGHT }
}

impl Code {
    pub fn color(&self, k: dumb_syntax::Kind, plain: Color32) -> Color32 {
        use dumb_syntax::Kind::*;
        match k {
            Plain => plain,
            Keyword => self.keyword,
            Type => self.ty,
            Function => self.function,
            Property => self.property,
            String => self.string,
            Number => self.number,
            Comment => self.comment,
            Attribute => self.attribute,
        }
    }
}

/// Sets up fonts and both styles.
pub fn install(ctx: &egui::Context, dark: bool) {
    install_fonts(ctx);
    for (theme, p) in [(egui::Theme::Dark, DARK), (egui::Theme::Light, LIGHT)] {
        ctx.style_mut_of(theme, |s| {
            let mut v = if theme == egui::Theme::Dark { Visuals::dark() } else { Visuals::light() };
            v.panel_fill = p.panel;
            v.window_fill = p.panel;
            v.window_stroke = Stroke::new(1.0, p.line);
            v.window_corner_radius = CornerRadius::same(14);
            v.menu_corner_radius = CornerRadius::same(12);
            v.extreme_bg_color = p.field;
            v.text_edit_bg_color = Some(p.field);
            v.faint_bg_color = p.card;
            v.override_text_color = Some(p.text);
            v.weak_text_color = Some(p.dim);
            v.hyperlink_color = p.accent;
            v.selection.bg_fill = p.select;
            v.selection.stroke = Stroke::new(1.0, p.accent);
            v.error_fg_color = p.red;
            v.warn_fg_color = p.yellow;
            v.popup_shadow.color = Color32::from_black_alpha(90);
            v.window_shadow.color = Color32::from_black_alpha(110);
            v.slider_trailing_fill = true;
            let w = &mut v.widgets;
            for (w, fill) in [(&mut w.noninteractive, p.panel), (&mut w.inactive, p.field), (&mut w.hovered, p.hover), (&mut w.active, p.press), (&mut w.open, p.hover)] {
                w.bg_fill = fill;
                w.weak_bg_fill = fill;
                w.bg_stroke = Stroke::NONE;
                w.fg_stroke = Stroke::new(1.2, p.text);
                w.corner_radius = CornerRadius::same(8);
                w.expansion = 0.0;
            }
            w.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
            s.visuals = v;
            s.spacing.item_spacing = vec2(6.0, 5.0);
            s.spacing.button_padding = vec2(9.0, 4.0);
            s.spacing.interact_size = vec2(32.0, 24.0);
            s.spacing.menu_margin = egui::Margin::same(6);
            s.spacing.scroll = egui::style::ScrollStyle::floating();
            s.spacing.icon_width = 16.0;
            s.text_styles = [
                (TextStyle::Small, FontId::proportional(10.5)),
                (TextStyle::Body, FontId::proportional(12.5)),
                (TextStyle::Button, FontId::proportional(12.5)),
                (TextStyle::Heading, FontId::proportional(16.0)),
                (TextStyle::Monospace, FontId::monospace(12.5)),
            ]
            .into();
        });
    }
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
}

/// Uses the platform's interface and code fonts if they are where they usually are. The fonts built
/// into egui are the fallback, so only the one for Sitelen Pona has to be shipped.
fn install_fonts(ctx: &egui::Context) {
    let home = std::env::home_dir().unwrap_or_default().join(".local/share/fonts");
    let user = |n: &str| home.join(n).to_string_lossy().into_owned();
    let ui = [
        "/System/Library/Fonts/SFNS.ttf".to_string(),
        "/usr/share/fonts/inter/InterVariable.ttf".into(),
        "/usr/share/fonts/truetype/inter/Inter-Regular.ttf".into(),
        "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf".into(),
        "/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf".into(),
        user("Inter-Regular.ttf"),
        "C:/Windows/Fonts/segoeui.ttf".into(),
        "/system/fonts/Roboto-Regular.ttf".into(),
    ];
    let mono = [
        "/System/Library/Fonts/SFNSMono.ttf".to_string(),
        "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf".into(),
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFontMono-Regular.ttf".into(),
        "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf".into(),
        "/usr/share/fonts/Adwaita/AdwaitaMono-Regular.ttf".into(),
        user("JetBrainsMono-Regular.ttf"),
        "C:/Windows/Fonts/CascadiaMono.ttf".into(),
        "C:/Windows/Fonts/consola.ttf".into(),
        "/system/fonts/DroidSansMono.ttf".into(),
    ];
    let mut f = FontDefinitions::default();
    for (family, paths) in [(FontFamily::Proportional, &ui[..]), (FontFamily::Monospace, &mono[..])] {
        if let Some(b) = paths.iter().find_map(|p| map(p)) {
            let name = format!("{family:?}");
            f.font_data.insert(name.clone(), FontData::from_static(b).into());
            f.families.get_mut(&family).unwrap().insert(0, name);
        }
    }
    // For what those lack: Chinese and Japanese, and Sitelen Pona.
    let cjk = [
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "C:/Windows/Fonts/YuGothM.ttc",
        "C:/Windows/Fonts/msgothic.ttc",
        "/system/fonts/NotoSansCJK-Regular.ttc",
    ];
    let nanpa: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/nanpa.otf"));
    for (name, data) in [("cjk", cjk.iter().find_map(|p| map(p))), ("nanpa", Some(nanpa))] {
        if let Some(d) = data {
            f.font_data.insert(name.into(), FontData::from_static(d).into());
            f.families.values_mut().for_each(|l| l.push(name.into()));
        }
    }
    ctx.set_fonts(f);
}

/// Font files stay on disk, and only the parts in use take up memory. That matters: those with
/// Japanese have tens of megabytes.
fn map(path: &str) -> Option<&'static [u8]> {
    static MAPPED: std::sync::Mutex<Vec<(String, &'static [u8])>> = std::sync::Mutex::new(vec![]);
    let mut all = MAPPED.lock().unwrap();
    if let Some(m) = all.iter().find(|m| m.0 == path) {
        return Some(m.1);
    }
    let f = std::fs::File::open(path).ok()?;
    // SAFETY: installed fonts are replaced as a whole when updated, not written to.
    let m: &'static [u8] = Box::leak(Box::new(unsafe { memmap2::Mmap::map(&f) }.ok()?));
    all.push((path.into(), m));
    Some(m)
}

// ---- squircles ---------------------------------------------------------------------------------

/// The outline of a rectangle whose corners are superellipses: curvature changes gradually where
/// straight edges meet the corners, instead of jumping as with circular arcs.
pub fn squircle(r: Rect, radius: [f32; 4]) -> Vec<Pos2> {
    let mut pts = Vec::with_capacity(44);
    let limit = r.width().min(r.height()) * 0.5;
    // Clockwise from the top left: (corner, direction along the x and y axes into the rectangle).
    let corners = [(r.left_top(), 1.0, 1.0), (r.right_top(), -1.0, 1.0), (r.right_bottom(), -1.0, -1.0), (r.left_bottom(), 1.0, -1.0)];
    for (i, (p, sx, sy)) in corners.into_iter().enumerate() {
        // The curve starts further from the corner than a circle's would, and is squarer; when there is
        // no room for that (pills), it approaches a circle.
        let size = (radius[i] * 1.55).min(limit);
        if size < 0.5 {
            pts.push(p);
            continue;
        }
        let n = 2.0 + 1.1 * ((size / radius[i].max(0.1) - 1.0) / 0.55).clamp(0.25, 1.0);
        const STEPS: usize = 10;
        for k in 0..=STEPS {
            let k = if i % 2 == 0 { k } else { STEPS - k };
            let (s, c) = (k as f32 / STEPS as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
            // On the unit superellipse, seen from the centre of the corner's curve.
            let (x, y) = (c.max(0.0).powf(2.0 / n), s.powf(2.0 / n)); // cos(90°) rounds to below zero
            pts.push(pos2(p.x + sx * size * (1.0 - x), p.y + sy * size * (1.0 - y)));
        }
    }
    // Corners that meet share a point. Twice, it would draw a line across see-through fills.
    pts.dedup_by(|a, b| a.distance(*b) < 0.01);
    if pts.len() > 1 && pts[0].distance(pts[pts.len() - 1]) < 0.01 {
        pts.pop();
    }
    pts
}

pub fn squircle_shape(r: Rect, radius: f32, fill: Color32, stroke: Stroke) -> Shape {
    let inset = r.shrink(stroke.width * 0.5);
    Shape::Path(PathShape { points: squircle(inset, [radius; 4]), closed: true, fill, stroke: PathStroke::new(stroke.width, stroke.color) })
}

/// Replaces every rounded rectangle that egui painted with a squircle, so that all of its widgets get
/// the look without having to be rewritten.
pub fn squirclify(shapes: &mut [ClippedShape]) {
    fn convert(s: &mut Shape) {
        match s {
            Shape::Vec(v) => v.iter_mut().for_each(convert),
            Shape::Rect(RectShape { rect, corner_radius: r, fill, stroke, stroke_kind, blur_width, brush: None, angle, .. })
                if *blur_width == 0.0 && *angle == 0.0 && r.nw.max(r.ne).max(r.sw).max(r.se) >= 3 && rect.is_positive() =>
            {
                let grow = match stroke_kind {
                    StrokeKind::Inside => -0.5,
                    StrokeKind::Middle => 0.0,
                    StrokeKind::Outside => 0.5,
                } * stroke.width;
                let points = squircle(rect.expand(grow), [r.nw, r.ne, r.se, r.sw].map(f32::from));
                *s = Shape::Path(PathShape { points, closed: true, fill: *fill, stroke: PathStroke::new(stroke.width, stroke.color) });
            }
            _ => {}
        }
    }
    shapes.iter_mut().for_each(|s| convert(&mut s.shape));
}

// ---- icons -------------------------------------------------------------------------------------

/// Line icons on a 16x16 grid. Polylines are `x,y` pairs separated by spaces; `o` is a circle
/// (`ox,y,r`); a leading `*` fills the shape.
const ICONS: &[(&str, &str)] = &[
    ("play", "*4.5,2.8 13,8 4.5,13.2"),
    ("pause", "*4,3 6.6,3 6.6,13 4,13|*9.4,3 12,3 12,13 9.4,13"),
    ("stop", "*3.6,3.6 12.4,3.6 12.4,12.4 3.6,12.4"),
    ("sidebar_left", "2,3.5 14,3.5 14,12.5 2,12.5 2,3.5|6,3.5 6,12.5"),
    ("sidebar_right", "2,3.5 14,3.5 14,12.5 2,12.5 2,3.5|10,3.5 10,12.5"),
    ("panel_bottom", "2,3.5 14,3.5 14,12.5 2,12.5 2,3.5|2,9.2 14,9.2"),
    ("plus", "8,3 8,13|3,8 13,8"),
    ("minus", "3,8 13,8"),
    ("close", "4,4 12,12|12,4 4,12"),
    ("check", "3,8.5 6.5,12 13,4.5"),
    ("search", "o7,7,4.2|10.2,10.2 13.8,13.8"),
    ("folder", "2,4 6.4,4 7.8,5.6 14,5.6 14,12.6 2,12.6 2,4"),
    ("file", "4,2 9.4,2 12.4,5 12.4,14 4,14 4,2|9.2,2 9.2,5.2 12.4,5.2"),
    ("code", "5.4,4.2 1.8,8 5.4,11.8|10.6,4.2 14.2,8 10.6,11.8|9,3.4 7,12.6"),
    ("cube", "8,1.8 13.6,4.8 13.6,11.2 8,14.2 2.4,11.2 2.4,4.8 8,1.8|2.4,4.8 8,7.8 13.6,4.8|8,7.8 8,14.2"),
    ("scene", "2,12.5 6,6 8.8,10.4 10.6,7.8 14,12.5 2,12.5|o11.4,4.4,1.4"),
    ("circuit", "o3.6,8,1.8|o12.4,3.8,1.8|o12.4,12.2,1.8|5.4,8 8,8 8,3.8 10.6,3.8|8,8 8,12.2 10.6,12.2"),
    ("text", "3,4.6 3,3 13,3 13,4.6|8,3 8,13|6,13 10,13"),
    ("image", "2,3 14,3 14,13 2,13 2,3|2,11 6,7.4 9,10 11,8.4 14,11|o10.6,5.8,1"),
    ("camera", "2,4.6 10,4.6 10,11.4 2,11.4 2,4.6|10,7.2 14,5 14,11 10,8.8"),
    ("sun", "o8,8,2.8|8,1.6 8,3.2|8,12.8 8,14.4|1.6,8 3.2,8|12.8,8 14.4,8|3.5,3.5 4.6,4.6|11.4,11.4 12.5,12.5|12.5,3.5 11.4,4.6|4.6,11.4 3.5,12.5"),
    ("bulb", "o8,6.4,3.8|6.6,12 9.4,12|7,14 9,14"),
    ("warning", "8,2 14.4,13.4 1.6,13.4 8,2|8,6.4 8,9.8|8,11.4 8,11.9"),
    ("error", "o8,8,6|8,4.4 8,8.8|8,10.8 8,11.3"),
    ("terminal", "2,3 14,3 14,13 2,13 2,3|4.4,6 6.8,8 4.4,10|8,10.4 11,10.4"),
    ("gauge", "2,11.5 2.4,7.4 5,4.4 8,3.6 11,4.4 13.6,7.4 14,11.5|8,11 11,7"),
    ("clock", "o8,8,6|8,4.4 8,8 10.6,9.6"),
    ("sliders", "2,5 14,5|2,11 14,11|*o6,5,1.9|*o10.4,11,1.9"),
    ("move", "8,1.6 8,14.4|1.6,8 14.4,8|6.2,3.4 8,1.6 9.8,3.4|6.2,12.6 8,14.4 9.8,12.6|3.4,6.2 1.6,8 3.4,9.8|12.6,6.2 14.4,8 12.6,9.8"),
    ("rotate", "13,8 12.2,5.2 10,3.3 7.2,3 4.6,4.4 3.1,7 3.3,9.9 5.1,12.2 7.9,13 10.6,12.2|10.4,8 13,8.2 14.8,6"),
    ("scale", "2.4,2.4 7,2.4 7,7 2.4,7 2.4,2.4|9.4,13.6 13.6,13.6 13.6,9.4|13.6,13.6 8.8,8.8"),
    ("box", "o8,8,1.4|2.6,5 2.6,2.6 5,2.6|11,2.6 13.4,2.6 13.4,5|13.4,11 13.4,13.4 11,13.4|5,13.4 2.6,13.4 2.6,11"),
    ("export", "8,10 8,1.8|5,4.6 8,1.8 11,4.6|4.6,7 2.6,7 2.6,14 13.4,14 13.4,7 11.4,7"),
    ("headset", "2,5 14,5 14.4,8.4 13.6,11.6 10.4,11.6 9,9.6 7,9.6 5.6,11.6 2.4,11.6 1.6,8.4 2,5"),
    ("room", "1.8,8 8,2.4 14.2,8|3.6,6.6 3.6,13.6 12.4,13.6 12.4,6.6|6.6,13.6 6.6,9.6 9.4,9.6 9.4,13.6"),
    ("arrow_up", "8,13.4 8,2.6|4,6.6 8,2.6 12,6.6"),
    ("arrow_down", "8,2.6 8,13.4|4,9.4 8,13.4 12,9.4"),
    ("branch", "o4.4,3.8,1.7|o4.4,12.2,1.7|o11.6,5.4,1.7|4.4,5.5 4.4,10.5|11.6,7.1 11.2,8.6 9.8,9.4 4.4,9.8"),
    ("undo", "5.4,2.8 2.4,5.8 5.4,8.8|2.4,5.8 9.8,5.8 12.4,7 13.4,9.3 12.4,11.8 9.8,13 6,13"),
    ("redo", "10.6,2.8 13.6,5.8 10.6,8.8|13.6,5.8 6.2,5.8 3.6,7 2.6,9.3 3.6,11.8 6.2,13 10,13"),
    ("save", "2.6,2.6 11,2.6 13.4,5 13.4,13.4 2.6,13.4 2.6,2.6|5,2.6 5,6 10,6 10,2.6|4.8,13.4 4.8,9 11.2,9 11.2,13.4"),
    ("left", "10,4 6,8 10,12"),
    ("right", "6,4 10,8 6,12"),
    ("backspace", "5.4,3.6 14,3.6 14,12.4 5.4,12.4 1.6,8 5.4,3.6|7.6,6 11.4,10|11.4,6 7.6,10"),
    ("shift", "8,2.4 14,8.4 10.6,8.4 10.6,13.2 5.4,13.2 5.4,8.4 2,8.4 8,2.4"),
    ("enter", "13,3.6 13,9.4 3,9.4|6,6.2 2.8,9.4 6,12.6"),
    ("chevron", "6,4 10,8 6,12"),
    ("chevron_down", "4,6 8,10 12,6"),
    ("dots", "*o3.6,8,1.2|*o8,8,1.2|*o12.4,8,1.2"),
    ("pencil", "2.8,13.2 3.5,10.2 11,2.7 13.3,5 5.8,12.5 2.8,13.2|9.2,4.5 11.5,6.8"),
    ("copy", "5.8,5.8 13.4,5.8 13.4,13.4 5.8,13.4 5.8,5.8|10.2,3.4 10.2,2.6 2.6,2.6 2.6,10.2 3.4,10.2"),
    ("trash", "3,4.4 13,4.4|6,4.4 6,2.6 10,2.6 10,4.4|4.2,4.4 4.8,13.6 11.2,13.6 11.8,4.4"),
    ("prefab", "8,1.8 13.6,4.8 13.6,11.2 8,14.2 2.4,11.2 2.4,4.8 8,1.8|*o8,8,2"),
    ("dot", "*o8,8,2.6"),
    ("moon", "10.8,2.4 7.4,2.6 4.6,4.6 3.4,8 4.4,11.2 7.2,13.4 10.6,13.4 13.2,11.6 10,11 7.9,8.8 7.7,6 8.8,3.8 10.8,2.4"),
];

pub fn icon(p: &Painter, r: Rect, name: &str, color: Color32) {
    let Some((_, def)) = ICONS.iter().find(|i| i.0 == name) else { return };
    let k = r.width().min(r.height()) / 16.0;
    let origin = r.center() - Vec2::splat(8.0 * k);
    let stroke = Stroke::new((1.25 * k).max(1.0), color);
    for part in def.split('|') {
        let (fill, part) = part.strip_prefix('*').map_or((false, part), |p| (true, p));
        let nums = |s: &str| s.split(',').map(|n| n.parse::<f32>().unwrap()).collect::<Vec<_>>();
        if let Some(o) = part.strip_prefix('o') {
            let v = nums(o);
            let at = origin + vec2(v[0], v[1]) * k;
            if fill { p.circle_filled(at, v[2] * k, color) } else { p.circle_stroke(at, v[2] * k, stroke) };
            continue;
        }
        let pts: Vec<Pos2> = part.split(' ').map(nums).map(|v| origin + vec2(v[0], v[1]) * k).collect();
        if fill {
            // The outline rounds off the corners.
            p.add(PathShape { points: pts, closed: true, fill: color, stroke: PathStroke::new(1.4 * k, color) });
        } else if pts.len() > 2 && pts[0] == pts[pts.len() - 1] {
            p.add(Shape::closed_line(pts[1..].to_vec(), stroke));
        } else {
            p.add(Shape::line(pts, stroke));
        }
    }
}

/// The icon and colour that stand for an asset or source file.
pub fn file_icon(path: &str, p: &Palette) -> (&'static str, Color32) {
    match path.rsplit('.').next().unwrap_or("") {
        "scene" => ("scene", p.accent),
        "circuit" => ("circuit", p.code.property),
        "shader" => ("circuit", p.green),
        "rs" => ("code", p.code.attribute),
        "swift" => ("code", p.code.string),
        "png" | "jpg" | "jpeg" | "svg" => ("image", p.green),
        "ttf" | "otf" | "ttc" | "lang" => ("text", p.green),
        "glb" | "gltf" | "dmesh" => ("cube", p.code.ty),
        "toml" => ("sliders", p.dim),
        _ => ("file", p.dim),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Games look like the editor unless they have a theme of their own.
    #[test]
    fn games_have_the_same_colours() {
        use dumb_engine::{Color, UiTheme};
        let same = |c: Color, p: Color32| assert_eq!(c, Color::hex((p.r() as u32) << 16 | (p.g() as u32) << 8 | p.b() as u32));
        for (t, p) in [(UiTheme::default(), DARK), (UiTheme::light(), LIGHT)] {
            for (c, p) in [(t.surface, p.panel), (t.control, p.field), (t.accent, p.accent), (t.text, p.text), (t.line, p.line)] {
                same(c, p);
            }
        }
    }

    #[test]
    fn squircles_stay_inside_and_are_convex() {
        for (w, h, r) in [(100.0, 40.0, 8.0), (30.0, 30.0, 15.0), (200.0, 10.0, 20.0), (10.0, 10.0, 0.0)] {
            let rect = Rect::from_min_size(pos2(5.0, 5.0), vec2(w, h));
            let p = squircle(rect, [r; 4]);
            assert!(p.iter().all(|p| rect.expand(1e-3).contains(*p)));
            // Touches all four sides, so nothing looks smaller than it is.
            let b = Rect::from_points(&p);
            assert!((b.size() - rect.size()).length() < 1e-2, "{b:?}");
            for i in 0..p.len() {
                let (a, b, c) = (p[i], p[(i + 1) % p.len()], p[(i + 2) % p.len()]);
                let cross = (b - a).x * (c - b).y - (b - a).y * (c - b).x;
                assert!(cross >= -1e-2, "{w}x{h} r{r} at {i}: {cross}");
            }
        }
    }

    #[test]
    fn icons_parse() {
        let ctx = egui::Context::default();
        let out = ctx.run_ui(Default::default(), |ui| ICONS.iter().for_each(|i| icon(ui.painter(), Rect::from_min_size(Pos2::ZERO, Vec2::splat(16.0)), i.0, Color32::WHITE)));
        assert!(out.shapes.len() >= ICONS.len());
        out.drop_without_applying_deltas();
    }
}
