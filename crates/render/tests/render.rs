//! Renders offscreen and checks pixels. Skipped (with a message) on machines without a GPU.
use dumb_engine::*;
use dumb_render::*;

const SIZE: (u32, u32) = (320, 240);

struct Rig { r: Renderer, app: App, tex: wgpu::Texture }
fn rig() -> Option<Rig> {
    // Vulkan's loader can crash when one thread makes an instance while another one drops theirs.
    static INSTANCE: std::sync::LazyLock<wgpu::Instance> = std::sync::LazyLock::new(instance);
    let gpu = match Gpu::new(INSTANCE.clone(), None) { Ok(g) => g, Err(e) => { eprintln!("skipped: {e}"); return None } };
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
        self.r.render(&mut self.app.world, &[Target { view: &self.tex.create_view(&Default::default()), size: SIZE, area: SIZE, camera }], o);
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
    r.r.render(&mut r.app.world, &[Target { view: &r.tex.create_view(&Default::default()), size: SIZE, area: SIZE, camera }], &o);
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

// ---- shader circuits ---------------------------------------------------------------------------

type Files = std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>;
/// A rig that has a compiler for shaders, and files that can be added.
fn shader_rig() -> Option<(Rig, Files)> {
    let mut r = rig()?;
    let files = Files::default();
    let f = files.clone();
    r.app.world.insert_resource(AssetSource(std::sync::Arc::new(move |p| f.lock().unwrap().get(p).map(|t| t.clone().into_bytes()))));
    r.app.world.insert_resource(ShaderCompiler(dumb_circuits::shader_text));
    Some((r, files))
}
fn errors(r: &Rig) -> Vec<String> {
    r.app.world.resource::<Log>().map_or(vec![], |l| l.lines.iter().map(|l| l.1.clone()).collect())
}

/// All chips in a few shaders, since each shader takes the driver a while.
#[test]
fn every_shader_chip_compiles() {
    let Some((mut r, files)) = shader_rig() else { return };
    let mesh = r.app.world.asset("builtin:cube");
    let lib = dumb_circuits::Library::shaders();
    let mut add = |name: String, chips: String| {
        let s = format!("dumbcircuit 1\nchip 1 surface.output 0,0\nchip 2 surface.uv 0,0\nchip 3 surface.normal 0,0\nchip 4 color.make 0,0\nchip 5 logic.less 0,0\n{chips}");
        files.lock().unwrap().insert(name.clone(), s);
        let shader = r.app.world.asset(&name);
        r.app.world.spawn((Transform::default(), MeshRenderer { mesh, shader, ..Default::default() }));
    };
    let sources = ["2.u", "3.normal", "4.out", "5.out"];
    // Nothing, a number, a vector, a colour, and a yes or no at all inputs, for pixels and for moving.
    for (k, from) in [""].iter().chain(&sources).enumerate() {
        for to in ["color", "offset"] {
            let (mut s, mut sum) = (String::new(), None);
            let mut id = 10;
            for c in lib.chips.iter().filter(|c| !c.def.outputs.is_empty()) {
                if to == "offset" && matches!(c.def.id.as_str(), "surface.color" | "texture.sample") {
                    continue;
                }
                let chip = id;
                s += &format!("chip {chip} {} 0,0\n", c.def.id);
                c.def.inputs.iter().filter(|_| !from.is_empty()).for_each(|i| s += &format!("wire {from} {chip}.{}\n", i.name));
                for o in &c.def.outputs {
                    id += 1;
                    s += &format!("chip {id} math.add 0,0\nwire {chip}.{} {id}.a\n", o.name);
                    if let Some(sum) = sum.replace(id) {
                        s += &format!("wire {sum}.out {id}.b\n");
                    }
                }
                id += 1;
            }
            add(format!("{k}{to}.shader"), format!("{s}wire {}.out 1.{to}\n", sum.unwrap()));
        }
    }
    // Each of them at all inputs of the output.
    let ends = &lib.chips.iter().find(|c| c.def.id == "surface.output").unwrap().def.inputs;
    for (k, from) in sources.iter().enumerate() {
        add(format!("end{k}.shader"), ends.iter().map(|i| format!("wire {from} 1.{}\n", i.name)).collect());
    }
    r.draw(&Overlay::default());
    assert_eq!(errors(&r), Vec::<String>::new());
}

#[test]
fn shaders_colour_move_and_shade() {
    let Some((mut r, files)) = shader_rig() else { return };
    // Red to the left of the middle of the world and green to the right, by itself so that light does not matter.
    files.lock().unwrap().insert("split.shader".into(), "dumbcircuit 1\nvar left Color 1,0,0,1\nchip 1 surface.output 0,0 color=0,0,0,1 roughness=1\nchip 2 surface.position 0,0\nchip 3 vec.split 0,0\n\
        chip 4 logic.less 0,0 b=0\nchip 5 logic.select 0,0 false=0,1,0,1\nchip 6 var.get:left 0,0\nwire 2.world 3.v\nwire 3.x 4.a\nwire 4.out 5.condition\nwire 6.value 5.true\nwire 5.out 1.emissive\n".into());
    files.lock().unwrap().insert("lift.shader".into(), "dumbcircuit 1\nchip 1 surface.output 0,0 offset=0,1.5,0\n".into());
    files.lock().unwrap().insert("glass.shader".into(), "dumbcircuit 1\nchip 1 surface.output 0,0 alpha=0\n".into());
    let w = &mut r.app.world;
    let (cube, plane) = (w.asset("builtin:cube"), w.asset("builtin:plane"));
    let [split, lift, glass] = ["split.shader", "lift.shader", "glass.shader"].map(|s| w.asset(s));
    let e = w.spawn((Transform::default(), MeshRenderer { mesh: cube, shader: split, ..Default::default() }));
    let px = r.draw(&Overlay::default());
    let (a, b) = (r.at(&px, vec3(-0.3, 0.0, 0.5)), r.at(&px, vec3(0.3, 0.0, 0.5)));
    assert!(a[0] > 150 && a[1] < 100 && b[1] > 150 && b[0] < 100, "{a:?} {b:?}");

    // Moved up by the shader, together with its shadow and the light on it.
    let w = &mut r.app.world;
    w.spawn((Transform::default().looking_at(vec3(1.0, -1.0, 0.0)), Light::default()));
    w.spawn((Transform::at(0.0, -0.5, 0.0).with_scale(Vec3::splat(20.0)), MeshRenderer { mesh: plane, ..Default::default() }));
    w.get_mut::<MeshRenderer>(e).unwrap().shader = Asset(Str::EMPTY);
    let still = r.draw(&Overlay::default());
    let shade = |r: &Rig, px: &[u8], x: f32| r.at(px, vec3(x, -0.5, 0.0))[1] as i32;
    assert!(shade(&r, &still, 2.4) > shade(&r, &still, 0.9) + 40);
    r.app.world.get_mut::<MeshRenderer>(e).unwrap().shader = lift;
    let moved = r.draw(&Overlay::default());
    assert!(shade(&r, &moved, 2.4) + 40 < shade(&r, &still, 2.4), "the shadow moves along");
    // Compared with a cube that really is there, so the normals are right too.
    r.app.world.get_mut::<MeshRenderer>(e).unwrap().shader = Asset(Str::EMPTY);
    r.app.world.get_mut::<Transform>(e).unwrap().position.y = 1.5;
    let real = r.draw(&Overlay::default());
    let differ = moved.iter().zip(&real).filter(|(a, b)| a.abs_diff(**b) > 6).count();
    assert!(differ < real.len() / 200, "{differ} of {}", real.len());

    r.app.world.get_mut::<MeshRenderer>(e).unwrap().shader = glass;
    let none = r.draw(&Overlay::default());
    r.app.world.despawn(e);
    assert!(none == r.draw(&Overlay::default()), "neither the thing nor its shadow");
    assert_eq!(errors(&r), Vec::<String>::new());
}

#[test]
fn broken_shaders_are_reported_and_replaced() {
    let Some((mut r, files)) = shader_rig() else { return };
    files.lock().unwrap().insert("a.shader".into(), "dumbcircuit 1\nchip 1 math.add 0,0\n".into());
    files.lock().unwrap().insert("b.shader".into(), "fn this is not a shader".into());
    let w = &mut r.app.world;
    let mesh = w.asset("builtin:cube");
    let bad: Vec<Entity> = ["a.shader", "b.shader", "missing.shader"].map(|s| w.asset(s)).into_iter().map(|shader| w.spawn((Transform::default(), MeshRenderer { mesh, shader, emissive: 1.0, ..Default::default() }))).collect();
    let px = r.draw(&Overlay::default());
    assert!(r.at(&px, Vec3::ZERO)[0] > 100, "looks as without a shader");
    let e = errors(&r);
    assert_eq!(e.len(), 3, "{e:?}");
    assert!(e.iter().any(|e| e.contains("surface.output")));
    // Repaired, and loaded again.
    files.lock().unwrap().insert("a.shader".into(), "dumbcircuit 1\nchip 1 surface.output 0,0 color=0,0,0,1 emissive=0,1,0,1\n".into());
    bad[1..].iter().for_each(|e| _ = r.app.world.despawn(*e));
    r.r.invalidate(&mut r.app.world, "a.shader");
    let px = r.draw(&Overlay::default());
    let c = r.at(&px, Vec3::ZERO);
    assert!(c[1] > 150 && c[0] < 100, "{c:?}");
}

#[test]
fn draws_to_a_part_and_measures_time() {
    let Some(mut r) = rig() else { return };
    let g = r.r.gpu.clone();
    if !g.adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        return eprintln!("skipped: no timestamps");
    }
    let (device, queue) = block_on(g.adapter.request_device(&wgpu::DeviceDescriptor { required_features: wgpu::Features::TIMESTAMP_QUERY, ..Default::default() })).unwrap();
    let gpu = Gpu { device, queue, ..g };
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    r.tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None, size: wgpu::Extent3d { width: SIZE.0, height: SIZE.1, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1,
        dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
    r.r = Renderer::new(gpu, RenderOptions { format, samples: 4, shadows: true, picking: false });
    r.app.world.spawn((Transform::default(), Sprite { size: Vec2::splat(100.0), ..Default::default() }));
    r.app.world.spawn((Transform::default(), Light::default()));
    for _ in 0..20 {
        r.app.update(0.01, false);
        let camera = CameraView::main(&r.app.world, 1.0).unwrap();
        let view = r.tex.create_view(&Default::default());
        r.r.render(&mut r.app.world, &[0, 1].map(|_| Target { view: &view, size: SIZE, area: (160, 120), camera }), &Overlay::default());
        let px = r.r.gpu.read_texture(&r.tex);
        let white = px.chunks(4).enumerate().filter(|(_, p)| p[0] == 255).map(|(i, _)| (i as u32 % SIZE.0, i as u32 / SIZE.0));
        assert_eq!(white.fold((0, 0, 0), |a, p| (a.0 + 1, a.1.max(p.0), a.2.max(p.1))), (160 * 120, 159, 119));
    }
    let t = r.r.gpu_time.expect("measured");
    eprintln!("{} ms", t * 1000.0);
    assert!(t > 0.0 && t < 0.5);
}

behavior! {
    struct Post { height: f32 = 1.0 }
    impl Post {
        fn body() { Cuboid(1.0, self.height, 1.0).anchor(0.0, -1.0, 0.0).color(Color::rgb(0.0, 1.0, 0.0)) }
    }
}

behavior! {
    /// A pillar with a joint halfway: soft or not, and with a picture on the upper half.
    struct Pillar { soft: bool }
    impl Pillar {
        fn body() {
            let pillar = Tube((0..=20).map(|i| Vec3::Y * i as f32 * 0.1), 0.2, 0.2);
            if self.soft {
                pillar.skin(0.2)
                Bone("Top") { }.offset(0.0, 1.0, 0.0)
            } else {
                Cuboid(0.4, 1.0, 0.4).offset(0.0, 0.5, 0.0)
                Bone("Top") { Cuboid(0.4, 1.0, 0.4).offset(0.0, 0.5, 0.0).tile(0.5).texture("green.png") }.offset(0.0, 1.0, 0.0)
            }
        }
    }
}

#[test]
fn joints_move_bones_and_parts_have_pictures() {
    let Some(mut r) = rig() else { return };
    r.app.add_behavior::<Pillar>();
    r.app.world.insert_resource(ModelBones(|w, path| MeshData::load(w, path).map(|m| m.bones)));
    let mut green = vec![];
    image::RgbImage::from_pixel(4, 4, image::Rgb([0, 255, 0])).write_to(&mut std::io::Cursor::new(&mut green), image::ImageFormat::Png).unwrap();
    r.app.world.insert_resource(AssetSource(std::sync::Arc::new(move |p| (p == "green.png").then(|| green.clone()))));
    let material = MeshRenderer { emissive: 1.0, ..Default::default() };
    // Turned and resized, so that the spaces cannot be mixed up.
    let at = Transform { position: vec3(-1.0, 0.0, 0.0), rotation: Quat::from_rotation_y(0.7), scale: Vec3::splat(1.2) };
    let e = r.app.world.spawn((at, Pillar::default(), material));
    let white = |c: [u8; 3]| c[0] > 100 && c[1] > 100;
    let is_green = |c: [u8; 3]| c[0] < 60 && c[1] > 100;
    let dark = |c: [u8; 3]| c.iter().all(|c| *c < 60);
    let px = r.draw(&Overlay::default());
    let place = |p: Vec3| at.affine().transform_point3(p);
    let (low, up) = (place(vec3(0.0, 0.5, 0.0)), place(vec3(0.0, 1.7, 0.0)));
    assert!(white(r.at(&px, low)) && is_green(r.at(&px, up)), "{:?} {:?}", r.at(&px, low), r.at(&px, up));
    assert_eq!(r.r.stats.draws, 2, "one for each picture");

    add_joints(&mut r.app.world, e).unwrap();
    let joint = r.app.world.joint(e, "Top").unwrap();
    let turn = Quat::from_rotation_z(-1.5708);
    r.app.world.get_mut::<Transform>(joint).unwrap().rotation = turn;
    let side = place(vec3(0.7, 1.0, 0.0));
    let px = r.draw(&Overlay::default());
    assert!(white(r.at(&px, low)) && dark(r.at(&px, up)) && is_green(r.at(&px, side)));
    // The pointer finds it where it is shown.
    let eye = vec3(0.0, 3.0, 6.0);
    assert_eq!(r.r.pick(&r.app.world, eye, (side - eye).normalize()).map(|p| p.0), Some(e));
    assert_eq!(r.r.pick(&r.app.world, eye, (up - eye).normalize()).map(|p| p.0), None);

    let (middle, size) = r.r.mesh_box(&r.app.world, e).unwrap();
    assert!((middle - vec3(0.4, 0.6, 0.0)).length() < 0.02 && (size - vec3(1.2, 1.2, 0.4)).length() < 0.02, "the box fits the pose: {middle} {size}");

    // One skin: the joint is bent, and nothing is torn.
    r.app.world.insert(e, Pillar { soft: true });
    let px = r.draw(&Overlay::default());
    let bend = place(vec3(0.0, 1.0, 0.0));
    assert!([low, bend, side].iter().all(|p| white(r.at(&px, *p))) && dark(r.at(&px, up)));

    // A second one is drawn together with the first, but stands straight.
    let other = r.app.world.spawn((Transform::at(1.8, 0.0, 0.0), Pillar { soft: true }, material));
    let px = r.draw(&Overlay::default());
    assert!(white(r.at(&px, vec3(1.8, 1.7, 0.0))) && white(r.at(&px, side)) && dark(r.at(&px, up)));
    assert_eq!(r.r.stats.draws, 1);
    // Far away from its model, a bone keeps the model visible.
    r.app.world.despawn(other);
    r.app.world.insert(e, Transform::at(0.0, 0.0, 40.0));
    r.app.world.insert(joint, Transform::at(0.0, 0.0, -40.0));
    let px = r.draw(&Overlay::default());
    assert!(white(r.at(&px, vec3(0.0, 0.7, 0.0))));
}

#[test]
fn models_follow_their_fields() {
    let Some(mut r) = rig() else { return };
    r.app.add_behavior::<Post>();
    let material = MeshRenderer { emissive: 1.0, ..Default::default() };
    let e = r.app.world.spawn((Transform::default(), Post::default(), material));
    let green = |c: [u8; 3]| c[1] > 100 && c[0] < 50;
    let mut look = |height: f32| {
        r.app.world.insert(e, Post { height });
        let px = r.draw(&Overlay::default());
        (green(r.at(&px, vec3(0.0, 0.5, 0.0))), green(r.at(&px, vec3(0.0, 2.0, 0.0))))
    };
    assert_eq!([1.0, 3.0, 0.1, 3.0].map(&mut look), [(true, false), (true, true), (false, false), (true, true)]);
    let size = r.r.mesh_box(&r.app.world, e).unwrap().1;
    assert_eq!(size, vec3(1.0, 3.0, 1.0));
    assert_eq!(r.r.pick(&r.app.world, vec3(0.0, 2.5, 6.0), Vec3::NEG_Z).unwrap().0, e);
    // A finished mesh from an export is used instead of the code.
    let path = shown_mesh(&r.app.world, e).unwrap();
    let w = &r.app.world;
    let baked = w.resource::<Models>().unwrap().baked_path(w, w.str(path.0)).unwrap();
    let sphere = MeshData::from_solid(&Sphere(2.0)).unwrap();
    let bytes = sphere.to_bytes();
    r.app.world.insert_resource(AssetSource(std::sync::Arc::new(move |p| (p == baked).then(|| bytes.clone()))));
    assert_eq!(MeshData::load(&r.app.world, r.app.world.str(path.0)).unwrap(), sphere);
}

// ---- user interfaces ---------------------------------------------------------------------------

fn pixel(px: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * SIZE.0 + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2]]
}

#[test]
fn hud_and_spatial_canvases() {
    let Some(mut r) = rig() else { return };
    let w = &mut r.app.world;
    w.resource_mut::<Input>().unwrap().viewport = vec2(SIZE.0 as f32, SIZE.1 as f32);
    let cam = w.query::<(Entity, &Camera)>().iter().next().unwrap().0;
    w.insert(cam, Transform::at(0.0, 0.0, 1.0));
    // Closer than anything else, and still under the HUD.
    w.spawn((Transform::at(0.0, 0.0, 0.9), Sprite { color: Color::rgb(0.0, 0.0, 1.0), ..Default::default() }));
    let entity = w.spawn((Transform::at(50.0, 0.0, 0.0), UiCanvas { size: vec2(320.0, 240.0), ..Default::default() }));
    let red = UiPanel { fill: UiFill::Custom, color: Color::rgb(1.0, 0.0, 0.0), radius: 20.0, ..Default::default() };
    let at = |x: f32, y: f32, w: f32, h: f32| UiBox { x: UiAlign::Start, y: UiAlign::Start, offset: vec2(x, y), size: vec2(w, h), ..Default::default() };
    let panel = w.spawn((Parent { entity }, at(20.0, 20.0, 100.0, 60.0), red));
    // Cut off by the list that it is in.
    let list = w.spawn((Parent { entity }, at(200.0, 20.0, 50.0, 50.0), UiStack::default(), UiScroll { position: 10.0 }));
    w.spawn((Parent { entity: list }, at(0.0, 0.0, 50.0, 200.0), red));
    w.spawn((Parent { entity }, at(20.0, 150.0, 200.0, 20.0), UiBar { value: 0.5, ..Default::default() }));
    let px = r.draw(&Overlay::default());
    assert_eq!(pixel(&px, 70, 50), [255, 0, 0]);
    assert_eq!(pixel(&px, 160, 120), [0, 0, 255]);
    assert_eq!([pixel(&px, 22, 22), pixel(&px, 18, 50), pixel(&px, 121, 50)], [[0, 0, 255]; 3], "round corners, and no wider than it is");
    // Edges are smooth, so they have a trace of what is behind them.
    assert!([20, 119].iter().all(|x| pixel(&px, *x, 50)[0] == 255 && pixel(&px, *x, 50)[2] < 8));
    assert_eq!([pixel(&px, 225, 22), pixel(&px, 225, 68), pixel(&px, 225, 72)], [[255, 0, 0], [255, 0, 0], [0, 0, 255]], "a list cuts off");
    assert_eq!([pixel(&px, 60, 160), pixel(&px, 180, 160)], [[0x3D, 0x9B, 0xFF], [0x2A, 0x2C, 0x34]], "the editor's colors");

    // The same canvas as a thing in the world.
    r.app.world.insert(entity, UiCanvas { space: UiSpace::Spatial, size: vec2(320.0, 240.0), ..Default::default() });
    r.app.world.insert(entity, Transform::at(0.0, 0.0, 0.95));
    let px = r.draw(&Overlay::default());
    let p = *r.app.world.get::<UiPlace>(panel).unwrap();
    assert_eq!(r.at(&px, p.affine(&r.app.world).translation.into()), [0, 0, 255], "too large to be seen from here");
    r.app.world.insert(entity, Transform::at(0.0, 0.0, 0.95).with_scale(Vec3::splat(0.1)));
    let px = r.draw(&Overlay::default());
    let p = *r.app.world.get::<UiPlace>(panel).unwrap();
    let middle: Vec3 = p.affine(&r.app.world).translation.into();
    assert_eq!(r.at(&px, middle), [255, 0, 0]);
    let hit = r.r.pick(&r.app.world, Vec3::Z, (middle - Vec3::Z).normalize()).unwrap();
    assert_eq!(hit.0, panel);
}
