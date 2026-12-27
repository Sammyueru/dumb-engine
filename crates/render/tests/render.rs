//! Renders offscreen and checks pixels. Skipped (with a message) on machines without a GPU.
use dumb_engine::*;
use dumb_render::*;

const SIZE: (u32, u32) = (320, 240);

struct Rig { r: Renderer, app: App, tex: wgpu::Texture }
fn rig() -> Option<Rig> {
    let gpu = match Gpu::headless() { Ok(g) => g, Err(e) => { eprintln!("skipped: {e}"); return None } };
    eprintln!("{:?}", gpu.adapter.get_info());
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None, size: wgpu::Extent3d { width: SIZE.0, height: SIZE.1, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1,
        dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
    let mut app = App::new();
    app.world.spawn((Camera { background: Color::BLACK, ..Default::default() }, Transform::at(0.0, 3.0, 6.0).looking_at(Vec3::ZERO)));
    Some(Rig { r: Renderer::new(gpu, RenderOptions { format, samples: 4, shadows: true, picking: true }), app, tex })
}
impl Rig {
    fn draw(&mut self, o: &Overlay) -> Vec<u8> {
        self.app.update(0.01, false);
        let camera = CameraView::main(&self.app.world, SIZE.0 as f32 / SIZE.1 as f32).unwrap();
        self.r.render(&mut self.app.world, &[Target { view: &self.tex.create_view(&Default::default()), size: SIZE, camera }], o);
        self.r.gpu.read_texture(&self.tex)
    }
    fn at(&self, px: &[u8], p: Vec3) -> [u8; 3] {
        let uv = CameraView::main(&self.app.world, SIZE.0 as f32 / SIZE.1 as f32).unwrap().project(p).unwrap();
        let i = ((uv.y * SIZE.1 as f32) as usize * SIZE.0 as usize + (uv.x * SIZE.0 as f32) as usize) * 4;
        [px[i], px[i + 1], px[i + 2]]
    }
}

#[test]
fn lit_scene_with_shadow_and_picking() {
    let Some(mut r) = rig() else { return };
    let w = &mut r.app.world;
    let (cube, plane) = (w.asset("builtin:cube"), w.asset("builtin:plane"));
    w.spawn((Transform::default().looking_at(vec3(1.0, -1.0, 0.0)), Light::default()));
    w.spawn((Transform::at(0.0, -0.5, 0.0).with_scale(Vec3::splat(20.0)), MeshRenderer { mesh: plane, ..Default::default() }));
    let red = w.spawn((Transform::default(), MeshRenderer { mesh: cube, color: Color::rgb(0.8, 0.05, 0.05), ..Default::default() }));
    let px = r.draw(&Overlay::default());
    let top = r.at(&px, vec3(0.0, 0.5, 0.0));
    assert!(top[0] > 120 && top[0] > top[1] * 2, "cube is lit red: {top:?}");
    let (shade, lit) = (r.at(&px, vec3(0.9, -0.5, 0.0)), r.at(&px, vec3(-1.5, -0.5, 0.0)));
    assert!(lit[1] as i32 > shade[1] as i32 + 40, "shadow {shade:?} vs lit {lit:?}");
    let (o, d) = (vec3(0.0, 3.0, 6.0), vec3(0.0, -3.0, -6.0).normalize());
    let (e, t) = r.r.pick(&r.app.world, o, d).unwrap();
    assert_eq!(e, red);
    assert!((5.0..6.7).contains(&t));
}

#[test]
fn sprites_layer_and_lines_draw() {
    let Some(mut r) = rig() else { return };
    let w = &mut r.app.world;
    w.spawn((Transform::at(0.0, 0.0, 1.0), Sprite { color: Color::rgb(1.0, 0.0, 0.0), ..Default::default() }));
    w.spawn((Transform::default(), Sprite { color: Color::rgb(0.0, 1.0, 0.0), size: Vec2::splat(4.0), layer: -1, ..Default::default() }));
    let mut o = Overlay::default();
    o.line(vec3(-1.5, 0.0, 0.0), vec3(1.5, 0.0, 0.0), Color::rgb(0.0, 0.0, 1.0), true);
    let px = r.draw(&o);
    assert_eq!(r.at(&px, vec3(0.0, 0.3, 1.0)), [255, 0, 0]);
    assert_eq!(r.at(&px, vec3(1.0, 1.0, 0.0)), [0, 255, 0]);
    assert!(px.chunks(4).any(|p| p[2] > 100 && p[0] < 50), "line visible");
}

#[test]
fn many_instances_share_draws() {
    let Some(mut r) = rig() else { return };
    let mesh = r.app.world.asset("builtin:cube");
    for i in 0..10_000 { r.app.world.spawn((Transform::at((i % 100) as f32 * 0.05 - 2.5, 0.0, (i / 100) as f32 * -0.05), MeshRenderer { mesh, ..Default::default() })); }
    r.draw(&Overlay::default());
    assert_eq!(r.r.stats.draws, 1);
    assert!(r.r.stats.instances > 5000, "{:?}", r.r.stats);
}

/// Files by name for a test.
fn files(w: &mut World, f: &'static [(&'static str, &'static str)]) {
    w.insert_resource(AssetSource(std::sync::Arc::new(move |p| f.iter().find(|x| x.0 == p).map(|x| x.1.as_bytes().to_vec()))));
}

#[test]
fn vectors_are_exact_at_any_size() {
    let Some(mut r) = rig() else { return };
    // A ring: nonzero fill leaves the hole open because the inner circle runs the other way.
    files(&mut r.app.world, &[("ring.svg", r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><path fill="#fff"
        d="M0 4a4 4 0 1 0 8 0a4 4 0 1 0 -8 0M2 4a2 2 0 1 1 4 0a2 2 0 1 1 -4 0"/></svg>"##)]);
    let w = &mut r.app.world;
    let cam = w.query::<(Entity, &Camera)>().iter().next().unwrap().0;
    let texture = w.asset("ring.svg");
    let e = w.spawn((Transform::default(), Sprite { texture, ..Default::default() }));
    for size in [0.4f32, 3.0, 5.5, 400.0] {
        // At the largest size the camera sees a piece of the outer edge, 200 units from the centre.
        let x = if size > 100.0 { size * 0.5 } else { 0.0 };
        r.app.world.insert(cam, Transform::at(x, 0.0, 6.0));
        r.app.world.insert(cam, Camera { background: Color::BLACK, ..Default::default() });
        r.app.world.get_mut::<Sprite>(e).unwrap().size = Vec2::splat(size);
        let px = r.draw(&Overlay::default());
        let center = vec2(x, 0.0);
        let per_px = 2.0 * 6.0 * 30f32.to_radians().tan() / SIZE.1 as f32;
        let (mut worst, mut sum, mut edge) = ((0f32, 0.0, 0.0, 0, 0), 0.0, 0);
        for py in 0..SIZE.1 {
            for pxx in 0..SIZE.0 {
                // The part of the pixel inside the ring, from 16 x 16 samples.
                let mut inside = 0;
                for k in 0..256 {
                    let q = vec2((k % 16) as f32 + 0.5, (k / 16) as f32 + 0.5) / 16.0;
                    let at = center + (vec2(pxx as f32 + q.x, SIZE.1 as f32 - py as f32 - q.y) - vec2(SIZE.0 as f32, SIZE.1 as f32) * 0.5) * per_px;
                    inside += (size * 0.25..size * 0.5).contains(&at.length()) as u32;
                }
                let i = ((py * SIZE.0 + pxx) * 4) as usize;
                let c = px[i] as f32 / 255.0;
                let cover = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
                let off = (cover - inside as f32 / 256.0).abs();
                sum += off as f64 * (off > 0.004) as u32 as f64;
                edge += (inside % 256 != 0) as u32;
                if off > worst.0 {
                    worst = (off, cover, inside as f32 / 256.0, pxx, py);
                }
            }
        }
        eprintln!("size {size}: worst {worst:?}, mean over {edge} edge pixels {:.4}", sum / edge.max(1) as f64);
        assert!(worst.0 < 0.2 && sum / (edge as f64) < 0.08, "size {size}: {worst:?}");
    }
}

#[test]
fn vector_sheets_frames_and_gradients() {
    let Some(mut r) = rig() else { return };
    files(&mut r.app.world, &[
        ("sheet.svg", r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 30 10"><path fill="#f00" d="M0 0h10v10h-10z"/><path fill="#0f0" d="M10 0h10v10h-10z"/><path fill="#00f" d="M20 0h10v10h-10z"/></svg>"##),
        ("move.svg", r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><g id="frame1"><path fill="#fff" d="M0 0h2v10h-2z"/></g><g id="frame2"><path fill="#fff" d="M8 0h2v10h-2z"/></g></svg>"##),
        ("fade.svg", r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><linearGradient id="g"><stop offset="0" stop-color="#000"/><stop offset="1" stop-color="#fff"/></linearGradient><rect width="10" height="10" fill="url(#g)"/></svg>"##),
    ]);
    let w = &mut r.app.world;
    let mut at = |x: f32, file: &str, a: SpriteAnimation| {
        let texture = w.asset(file);
        w.spawn((Transform::at(x, 0.0, 0.0), Sprite { texture, ..Default::default() }, a));
    };
    at(-1.5, "sheet.svg", SpriteAnimation { columns: 3, fps: 1.0, time: 1.5, ..Default::default() });
    at(0.0, "move.svg", SpriteAnimation { fps: 1.0, time: 0.5, smooth: true, ..Default::default() });
    at(1.5, "fade.svg", SpriteAnimation::default());
    for _ in 0..3 {
        let px = r.draw(&Overlay::default());
        assert_eq!(r.at(&px, vec3(-1.5, 0.0, 0.0)), [0, 255, 0], "the second cell");
        assert_eq!(r.at(&px, vec3(-1.95, 0.4, 0.0)), [0, 255, 0], "fills the sprite");
        assert_eq!(r.at(&px, vec3(0.0, 0.0, 0.0)), [255, 255, 255], "half way between the frames");
        assert_eq!(r.at(&px, vec3(-0.4, 0.0, 0.0)), [0, 0, 0]);
        let mid = r.at(&px, vec3(1.5, 0.0, 0.0))[0] as i32;
        assert!((mid - 128).abs() < 8, "sRGB middle grey, not {mid}");
    }
    assert_eq!(r.r.stats.draws, 3);
}

#[test]
fn text_is_laid_out_and_drawn() {
    let Some(mut r) = rig() else { return };
    // Any font will do; the project does not ship one.
    let font = ["/usr/share/fonts/TTF/DejaVuSans.ttf", "/System/Library/Fonts/Supplemental/Arial.ttf", "C:/Windows/Fonts/arial.ttf"].iter().find_map(|f| std::fs::read(f).ok());
    let Some(font) = font else { eprintln!("skipped: no font found"); return };
    let w = &mut r.app.world;
    w.insert_resource(AssetSource(std::sync::Arc::new(move |p| match p { "f.ttf" => Some(font.clone()), "" => Some(b"f.ttf\n".to_vec()), _ => None })));
    let mut l = Locales::default();
    l.add(Locale::parse("en", "bar = IIII").0);
    l.add(Locale::parse("xx", "bar = I").0);
    w.insert_resource(l);
    let cam = w.query::<(Entity, &Camera)>().iter().next().unwrap().0;
    w.insert(cam, Transform::at(0.0, 0.0, 6.0));
    let value = w.intern("bar");
    let e = w.spawn((Transform::default(), Text { value, size: 3.0, ..Default::default() }));
    let lit = |px: &[u8]| px.chunks(4).filter(|p| p[0] > 200).count();
    let four = lit(&r.draw(&Overlay::default()));
    assert_eq!(r.r.stats.draws, 1, "one draw for all letters");
    r.app.world.set_language("xx");
    let one = lit(&r.draw(&Overlay::default()));
    assert!(one > 100 && (four as f32 / one as f32 - 4.0).abs() < 0.2, "{four} pixels, then {one}");
    assert_eq!(r.r.pick(&r.app.world, vec3(0.0, 0.0, 6.0), Vec3::NEG_Z).map(|p| p.0), Some(e));
    // Wrapping: two words above each other are half as wide and twice as high.
    let value = r.app.world.intern("II II");
    r.app.world.insert(e, Text { value, size: 1.0, width: 1.0, ..Default::default() });
    let px = r.draw(&Overlay::default());
    let rows: Vec<bool> = px.chunks(4 * SIZE.0 as usize).map(|r| r.chunks(4).any(|p| p[0] > 200)).collect();
    assert_eq!(rows.windows(2).filter(|w| !w[0] && w[1]).count(), 2, "two lines");
}

#[test]
fn transparent_background_for_passthrough() {
    let Some(mut r) = rig() else { return };
    let w = &mut r.app.world;
    let cube = w.asset("builtin:cube");
    // Slightly see-through vertex colours or textures of opaque things count as opaque.
    w.spawn((Transform::default(), MeshRenderer { mesh: cube, emissive: 1.0, ..Default::default() }));
    w.spawn((Transform::at(-2.0, 0.0, 0.0), Sprite { color: Color([1.0, 0.0, 0.0, 0.5]), ..Default::default() }));
    r.app.update(0.01, false);
    let mut camera = CameraView::main(&r.app.world, SIZE.0 as f32 / SIZE.1 as f32).unwrap();
    assert_eq!(camera.background.0[3], 1.0);
    camera.background = Color([0.5, 0.5, 0.5, 0.0]);
    let mut o = Overlay::default();
    o.bar(vec3(1.5, 0.0, 0.0), vec3(2.5, 0.0, 0.0), [0.3; 2], Color::rgb(0.0, 1.0, 0.0), false);
    r.r.render(&mut r.app.world, &[Target { view: &r.tex.create_view(&Default::default()), size: SIZE, camera }], &o);
    let px = r.r.gpu.read_texture(&r.tex);
    let at = |p: Vec3| {
        let uv = camera.project(p).unwrap();
        let i = ((uv.y * SIZE.1 as f32) as usize * SIZE.0 as usize + (uv.x * SIZE.0 as f32) as usize) * 4;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    assert_eq!(px[..4], [0; 4], "nothing but the room");
    assert_eq!(at(vec3(0.0, 0.5, 0.0))[3], 255);
    assert_eq!(at(vec3(2.0, 0.0, 0.0)), [0, 255, 0, 255], "bars are solid");
    let s = at(vec3(-2.0, 0.0, 0.0));
    assert!((126..=129).contains(&s[3]) && (186..=189).contains(&s[0]), "colours are multiplied by alpha: {s:?}");
}

/// Panels hold what egui paints: sRGB colours that are already multiplied by alpha.
#[test]
fn see_through_panels_keep_their_colours() {
    let Some(mut r) = rig() else { return };
    // Solid, half see-through in the same colour, and nothing.
    let px: [[u8; 4]; 3] = [[200, 100, 0, 255], [100, 50, 0, 128], [0; 4]];
    let bytes: Vec<u8> = (0..64 * 192).flat_map(|i| px[i % 192 / 64]).collect();
    let g = r.r.gpu.clone();
    let size = wgpu::Extent3d { width: 192, height: 64, depth_or_array_layers: 1 };
    let t = g.device.create_texture(&wgpu::TextureDescriptor {
        label: None, size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[] });
    g.queue.write_texture(t.as_image_copy(), &bytes, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(192 * 4), rows_per_image: None }, size);
    r.r.register_panel(1, &t.create_view(&Default::default()));
    let mut o = Overlay::default();
    o.panels.push((Affine3A::from_scale(vec3(3.0, 1.0, 1.0)), 1));
    let out = r.draw(&o);
    let near = |a: [u8; 3], b: [i32; 3]| a.iter().zip(b).all(|(a, b)| (*a as i32 - b).abs() <= 4);
    let (solid, half, none) = (r.at(&out, Vec3::NEG_X), r.at(&out, Vec3::ZERO), r.at(&out, Vec3::X));
    assert!(near(solid, [200, 100, 0]), "{solid:?}");
    // Half of the light, over black: 0.5 to the power of 1 / 2.2 is 0.73.
    assert!(near(half, [146, 72, 0]), "{half:?}");
    assert_eq!(none, [0; 3]);
}
