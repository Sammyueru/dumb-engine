//! Draws the editor: into a window, an image, or a panel in the headset.

use crate::{core::*, theme, ui::*, xr_keyboard::TouchKeys};
use dumb_engine::*;
use dumb_render::*;
use dumb_runtime::KeyPress;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::{Window, WindowId},
};

const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// One egui interface and what it needs to paint itself.
pub struct Canvas {
    pub ctx: egui::Context,
    egui: egui_wgpu::Renderer,
}
impl Canvas {
    pub fn new(gpu: &Gpu, output: wgpu::TextureFormat, dark: bool) -> Self {
        let ctx = egui::Context::default();
        theme::install(&ctx, dark);
        Canvas { ctx, egui: egui_wgpu::Renderer::new(&gpu.device, output, Default::default()) }
    }

    /// Paints what the interface put out into `target`, over `clear`.
    pub fn paint(&mut self, gpu: &Gpu, mut out: egui::FullOutput, target: &wgpu::TextureView, size: (u32, u32), clear: wgpu::Color) -> Frame {
        let ppp = out.pixels_per_point;
        theme::squirclify(&mut out.shapes);
        let jobs = self.ctx.tessellate(out.shapes, ppp);
        for (id, deltas) in &out.textures_delta.set {
            for d in deltas {
                self.egui.update_texture(&gpu.device, &gpu.queue, *id, d);
            }
        }
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [size.0, size.1], pixels_per_point: ppp };
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        let mut buffers = self.egui.update_buffers(&gpu.device, &gpu.queue, &mut enc, &jobs, &screen);
        {
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("editor"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            self.egui.render(&mut pass, &jobs, &screen);
        }
        buffers.push(enc.finish());
        gpu.queue.submit(buffers);
        for id in &out.textures_delta.free {
            self.egui.free_texture(id);
        }
        let repaint_after = out.viewport_output.values().map(|v| v.repaint_delay).min().unwrap_or(Duration::MAX);
        out.textures_delta.clear();
        Frame { platform: out.platform_output, repaint_after }
    }
}

/// egui and the scene renderer on one GPU.
pub struct Painter {
    pub renderer: Renderer,
    pub canvas: Canvas,
    scene: Option<(egui::TextureId, (u32, u32), wgpu::TextureView)>,
    /// How much of [`Editor::asset_log`] this renderer has seen.
    assets_seen: usize,
    /// For touch screens.
    pub keys: Option<TouchKeys>,
}

pub struct Frame {
    pub platform: egui::PlatformOutput,
    pub repaint_after: Duration,
}

impl Painter {
    /// `scene_format` differs only in the headset, where the renderer draws to the eyes directly.
    pub fn new(gpu: Gpu, output: wgpu::TextureFormat, scene_format: Option<wgpu::TextureFormat>, dark: bool) -> Self {
        let canvas = Canvas::new(&gpu, output, dark);
        let format = scene_format.unwrap_or(SCENE_FORMAT);
        let renderer = Renderer::new(gpu, RenderOptions { format, samples: 4, shadows: true, picking: true });
        Painter { renderer, canvas, scene: None, assets_seen: 0, keys: None }
    }

    pub fn follow_assets(&mut self, ed: &mut Editor) {
        while self.assets_seen < ed.asset_log.len() {
            let path = ed.asset_log[self.assets_seen].clone();
            self.renderer.invalidate(&mut ed.app.world, &path);
            self.assets_seen += 1;
        }
    }

    /// Runs the interface, renders the scene view and paints everything into `target`.
    pub fn frame(&mut self, ui: &mut EditorUi, ed: &mut Editor, mut input: egui::RawInput, target: &wgpu::TextureView, size: (u32, u32)) -> Frame {
        self.follow_assets(ed);
        let texture = self.scene.as_ref().map(|s| s.0);
        let ctx = self.canvas.ctx.clone();
        if let Some(k) = &mut self.keys {
            k.filter(&mut input);
        }
        let out = ctx.clone().run_ui(input, |u| {
            ui.ui(u, ed, &self.renderer, texture);
            if self.keys.as_mut().is_some_and(|k| k.show(&ctx)) {
                ctx.request_repaint();
            }
        });
        // Derived data (world transforms, instanced scenes) must follow edits before drawing.
        if ed.mode != Mode::Play {
            ed.update(0.0);
        }
        if !ui.immersive {
            self.draw_scene(ui, ed, out.pixels_per_point);
        }

        let gpu = self.renderer.gpu.clone();
        self.canvas.paint(&gpu, out, target, size, wgpu::Color::BLACK)
    }

    fn draw_scene(&mut self, ui: &EditorUi, ed: &mut Editor, ppp: f32) {
        let r = ui.viewport.rect;
        let size = ((r.width() * ppp).round() as u32, (r.height() * ppp).round() as u32);
        if size.0 < 8 || size.1 < 8 || ui.docs.get(ui.tab).is_some_and(|d| !matches!(d, Doc::Scene)) {
            return;
        }
        let gpu = self.renderer.gpu.clone();
        if self.scene.as_ref().is_none_or(|s| s.1 != size) {
            let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("scene view"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: SCENE_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[SCENE_FORMAT.remove_srgb_suffix()],
            });
            // egui blends in gamma space, so it gets to see the encoded values.
            let plain = t.create_view(&wgpu::TextureViewDescriptor {
                format: Some(SCENE_FORMAT.remove_srgb_suffix()),
                usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
                ..Default::default()
            });
            let id = match &self.scene {
                Some(s) => {
                    self.canvas.egui.update_egui_texture_from_wgpu_texture(&gpu.device, &plain, wgpu::FilterMode::Linear, s.0);
                    s.0
                }
                None => {
                    self.canvas.ctx.request_repaint(); // the first frame was laid out without it
                    self.canvas.egui.register_native_texture(&gpu.device, &plain, wgpu::FilterMode::Linear)
                }
            };
            self.scene = Some((id, size, t.create_view(&Default::default())));
        }
        let camera = ui.viewport.view(ed, self.canvas.ctx.global_style().visuals.dark_mode);
        let overlay = ui.viewport.overlay(ed, &self.renderer);
        let view = &self.scene.as_ref().unwrap().2;
        self.renderer.render(&mut ed.app.world, &[Target { view, size, area: size, camera }], &overlay);
    }
}

/// Renders the editor without a window.
pub struct Offscreen {
    pub painter: Painter,
    texture: wgpu::Texture,
    size: (u32, u32),
    scale: f32,
    time: f64,
}
impl Offscreen {
    pub fn new(size: (u32, u32), scale: f32, dark: bool) -> Result<Self, String> {
        let gpu = Gpu::headless()?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Ok(Offscreen { painter: Painter::new(gpu, format, None, dark), texture, size, scale, time: 0.0 })
    }
    pub fn frame(&mut self, ui: &mut EditorUi, ed: &mut Editor, events: Vec<egui::Event>) {
        let input = self.input(events);
        let view = self.texture.create_view(&Default::default());
        self.painter.frame(ui, ed, input, &view, self.size);
    }
    /// For interfaces other than the editor's.
    pub fn frame_with(&mut self, events: Vec<egui::Event>, f: impl FnMut(&mut egui::Ui)) {
        let input = self.input(events);
        let out = self.painter.canvas.ctx.clone().run_ui(input, f);
        let (gpu, view) = (self.painter.renderer.gpu.clone(), self.texture.create_view(&Default::default()));
        self.painter.canvas.paint(&gpu, out, &view, self.size, wgpu::Color::BLACK);
    }
    fn input(&mut self, events: Vec<egui::Event>) -> egui::RawInput {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(self.size.0 as f32, self.size.1 as f32) / self.scale)),
            time: Some(self.time),
            events,
            focused: true,
            ..Default::default()
        };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.scale);
        self.time += 1.0 / 60.0;
        input
    }
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let px = self.painter.renderer.gpu.read_texture(&self.texture);
        image::RgbaImage::from_raw(self.size.0, self.size.1, px).ok_or("bad image size")?.save(path).map_err(|e| e.to_string())
    }
}

// ---- the window --------------------------------------------------------------------------------

struct Win {
    window: Arc<Window>,
    surface: WindowSurface,
    state: egui_winit::State,
}

struct Host {
    ed: Editor,
    ui: EditorUi,
    win: Option<Win>,
    painter: Option<Painter>,
    wake: Wake,
    last: Instant,
    /// When egui wants to be drawn again even without input.
    wake_at: Option<Instant>,
    frames: Option<u32>,
    xr: Option<crate::xr_mode::Session>,
    /// Those that no window hears of while the headset is on.
    #[cfg(target_os = "linux")]
    keyboards: Option<dumb_runtime::Keyboards>,
}

/// Opens the editor window and runs until it is closed.
pub fn run(root: &Path, xr: bool) -> Result<(), String> {
    let ev = EventLoop::<()>::with_user_event().build().map_err(|e| e.to_string())?;
    run_in(ev, root, xr, None)
}

/// Shows the project launcher, then the editor with the project chosen there.
#[cfg(not(target_os = "android"))]
pub fn launch() -> Result<(), String> {
    let mut ev = EventLoop::<()>::with_user_event().build().map_err(|e| e.to_string())?;
    let mut error = None;
    loop {
        let Some(root) = crate::launcher::choose(&mut ev, error.take())? else { return Ok(()) };
        // One that cannot be opened goes back to the launcher, which says why.
        let wake = waker(&ev);
        match Editor::open(&root, wake.clone(), true) {
            // `run_app` would keep the launcher's request to exit, and end at once.
            Ok(ed) => return winit::platform::run_on_demand::EventLoopExtRunOnDemand::run_app_on_demand(&mut ev, &mut editor(ed, wake, false, None)).map_err(|e| e.to_string()),
            Err(e) => error = Some(e),
        }
    }
}

fn waker(ev: &EventLoop<()>) -> Wake {
    let proxy: EventLoopProxy<()> = ev.create_proxy();
    let proxy = std::sync::Mutex::new(proxy);
    Arc::new(move || _ = proxy.lock().unwrap().send_event(()))
}

/// With `projects`, the folder that all of them are in, one can go from one to the other.
pub fn run_in(ev: EventLoop<()>, root: &Path, xr: bool, projects: Option<PathBuf>) -> Result<(), String> {
    let wake = waker(&ev);
    let ed = Editor::open(root, wake.clone(), true)?;
    ev.run_app(&mut editor(ed, wake, xr, projects)).map_err(|e| e.to_string())
}

fn editor(ed: Editor, wake: Wake, xr: bool, projects: Option<PathBuf>) -> Host {
    #[cfg(not(target_os = "android"))]
    crate::launcher::remember(&ed.project.root);
    let mut ui = EditorUi::new(false);
    ui.xr_available = dumb_xr::Xr::available();
    ui.want_xr = xr.then_some(true);
    ui.projects = projects;
    let frames = std::env::var("DUMB_FRAMES").ok().and_then(|f| f.parse().ok());
    Host {
        ed,
        ui,
        win: None,
        painter: None,
        wake,
        last: Instant::now(),
        wake_at: None,
        frames,
        xr: None,
        #[cfg(target_os = "linux")]
        keyboards: None,
    }
}

/// Those in a folder, by name.
pub fn projects(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join("project.toml").exists()).collect();
    all.sort();
    all
}

pub fn new_project(dir: &Path) -> Result<PathBuf, String> {
    let name = free_path(dir, "Game");
    Ok(dumb_export::Project::create(&dir.join(&name), &name, false)?.root)
}

/// Phones and headsets, where the system decides which program is in front, and may end the others.
const ANDROID: bool = cfg!(target_os = "android");

impl Host {
    fn open_window(&mut self, ev: &ActiveEventLoop) -> Result<(), String> {
        let title = format!("{} - Dumb Engine", self.ed.project.manifest.name);
        let a = window_attributes(&title).with_inner_size(winit::dpi::LogicalSize::new(1440, 900)).with_min_inner_size(winit::dpi::LogicalSize::new(760, 480));
        let window = Arc::new(ev.create_window(a).map_err(|e| e.to_string())?);
        // Phones take the window away whenever another program is in front. The rest stays.
        let old = self.painter.as_ref().map(|p| p.renderer.gpu.clone());
        let instance = old.as_ref().map_or_else(instance, |g| g.instance.clone());
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let gpu = old.map_or_else(|| Gpu::new(instance, Some(&surface)), Ok)?;
        let s = window.inner_size();
        let surface = WindowSurface::new(&gpu, surface, (s.width, s.height), true, true)?;
        let dark = match crate::tr::setting("dark") {
            Some(d) => d == "true",
            None => window.theme() != Some(winit::window::Theme::Light),
        };
        let max = gpu.device.limits().max_texture_dimension_2d as usize;
        let painter = self.painter.get_or_insert_with(|| {
            let mut p = Painter::new(gpu, surface.format, None, dark);
            if ANDROID {
                p.keys = Some(TouchKeys::default());
                let size = egui::vec2(s.width as f32, s.height as f32) / window.scale_factor() as f32;
                // Menus and dialogs need this much space.
                let zoom = (size.min_elem() / 480.0).clamp(0.4, 1.0);
                p.canvas.ctx.set_zoom_factor(zoom);
                self.ui.fit(size / zoom);
            }
            p
        });
        let state = egui_winit::State::new(painter.canvas.ctx.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, Some(max));
        window.request_redraw();
        self.win = Some(Win { window, surface, state });
        Ok(())
    }

    fn start_xr(&mut self) -> bool {
        match crate::xr_mode::Session::start() {
            Ok(mut s) => {
                s.ui().projects = self.ui.projects.clone();
                self.xr = Some(s);
                // What is typed now is for the headset.
                if let Some(p) = &self.painter {
                    p.canvas.ctx.memory_mut(|m| m.stop_text_input());
                }
                #[cfg(target_os = "linux")]
                (self.keyboards = dumb_runtime::Keyboards::new());
                true
            }
            Err(e) => {
                eprintln!("{e}");
                self.ed.log(Level::Error, &e);
                false
            }
        }
    }

    /// Saves everything without asking, for systems that end programs without asking. Returns whether that worked.
    fn save_all(&mut self) -> bool {
        self.ui.save_now(&mut self.ed);
        if let Some(xr) = &mut self.xr {
            xr.ui().save_now(&mut self.ed);
        }
        !self.ui.unsaved(&self.ed) && !self.xr.as_mut().is_some_and(|x| x.ui().unsaved(&self.ed))
    }

    /// Opens another project instead of this one.
    fn switch(&mut self, ev: &ActiveEventLoop, root: &Path) {
        if !self.save_all() {
            return self.ed.log(Level::Error, crate::tr::t("The project stays open, since not everything could be saved"));
        }
        match Editor::open(root, self.wake.clone(), true) {
            Ok(ed) => self.ed = ed,
            Err(e) => return self.ed.log(Level::Error, &e),
        }
        crate::tr::save_setting("project", &root.file_name().unwrap_or_default().to_string_lossy());
        let old = std::mem::replace(&mut self.ui, EditorUi::new(false));
        (self.ui.xr_available, self.ui.projects) = (old.xr_available, old.projects);
        if let Some(xr) = &mut self.xr {
            xr.restart();
        }
        // What the renderer has loaded is from the old one.
        self.painter = None;
        if self.win.take().is_some()
            && let Err(e) = self.open_window(ev)
        {
            eprintln!("cannot open the window: {e}");
            ev.exit();
        }
    }

    fn draw(&mut self, ev: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = (now - std::mem::replace(&mut self.last, now)).as_secs_f32().min(0.1);
        self.ed.poll();
        // The headset has an interface of its own, and one server is enough.
        self.ui.lsp.paused = self.xr.is_some();
        self.ui.viewport.asleep = self.xr.is_some();
        let (Some(w), Some(p)) = (&mut self.win, &mut self.painter) else { return };
        // In the headset, that loop advances the game.
        if self.ed.mode == Mode::Play && self.xr.is_none() {
            self.ed.update(dt);
        }
        #[allow(unused_mut)]
        let mut input = w.state.take_egui_input(&w.window);
        #[cfg(target_os = "android")]
        keep_clear(&mut input, &w.window);
        if let Some((tex, view)) = w.surface.acquire(&p.renderer.gpu) {
            let size = w.surface.size();
            let mut out = p.frame(&mut self.ui, &mut self.ed, input, &view, size);
            if p.keys.is_some() {
                out.platform.ime = None; // it has a keyboard already
            }
            w.state.handle_platform_output(&w.window, out.platform);
            w.window.pre_present_notify();
            p.renderer.gpu.queue.present(tex);
            self.ui.frame_time(now.elapsed().as_secs_f32());
            // Draw only when something changes, or continuously while the game runs.
            let after = match self.ed.mode {
                // Every picture drawn here makes the headset miss one, which looks blurry when the head moves.
                _ if self.xr.is_some() => out.repaint_after.max(Duration::from_secs(1)),
                Mode::Play => Duration::ZERO,
                _ => out.repaint_after,
            };
            self.wake_at = None;
            if after.is_zero() {
                w.window.request_redraw();
            } else if let Some(t) = now.checked_add(after) {
                self.wake_at = Some(t);
            }
        } else {
            // Hidden: input must not be lost, but nothing is drawn.
            self.wake_at = Some(now + Duration::from_millis(200));
        }
        if self.ui.quit {
            ev.exit();
        }
        match self.ui.want_xr.take() {
            Some(true) if self.xr.is_none() => _ = self.start_xr(),
            Some(false) => self.xr = None,
            _ => {}
        }
        if let Some(p) = self.ui.next_project.take() {
            self.switch(ev, &p);
        }
        self.count_frame(ev);
    }

    /// One frame in the headset. Returns whether there will be another.
    fn draw_xr(&mut self, ev: &ActiveEventLoop) -> bool {
        self.read_keyboards();
        let Some(xr) = &mut self.xr else { return false };
        match xr.frame(&mut self.ed) {
            Ok(true) => {}
            Ok(false) => {
                if ANDROID {
                    // There the headset is all there is.
                    self.save_all();
                    ev.exit();
                }
                self.xr = None;
                return false;
            }
            Err(e) => {
                eprintln!("{e}");
                self.ed.log(Level::Error, &e);
                self.xr = None;
                if self.win.is_none()
                    && let Err(e) = self.open_window(ev)
                {
                    eprintln!("cannot open the window: {e}");
                    ev.exit();
                }
                return false;
            }
        }
        if let (Some(text), Some(w)) = (xr.copied(), &mut self.win) {
            w.state.set_clipboard_text(text);
        }
        let (quit, next) = (std::mem::take(&mut xr.ui().quit), xr.ui().next_project.take());
        if quit {
            self.xr = None;
            // The window may have changes too, and asks about them.
            self.ui.request_quit(&self.ed);
            if self.ui.quit || self.win.is_none() {
                ev.exit();
            }
            return false;
        }
        if let Some(p) = next {
            self.switch(ev, &p);
        }
        true
    }

    /// Whether someone types into the window while another uses the headset.
    fn typing_here(&self) -> bool {
        let (Some(w), Some(p)) = (&self.win, &self.painter) else { return false };
        w.window.has_focus() && p.canvas.ctx.text_edit_focused()
    }

    #[cfg(target_os = "linux")]
    fn read_keyboards(&mut self) {
        let (Some(k), Some(xr)) = (&mut self.keyboards, &self.xr) else { return };
        let all = k.read(xr.focused());
        if !self.typing_here() {
            all.iter().for_each(|k| self.key(k));
        }
    }
    #[cfg(not(target_os = "linux"))]
    fn read_keyboards(&mut self) {}

    /// A key for the headset.
    fn key(&mut self, k: &KeyPress) {
        let Some(xr) = &mut self.xr else { return };
        // Asking other programs takes time.
        let clipboard = self.win.as_mut().filter(|_| k.pressed && xr.command()).and_then(|w| w.state.clipboard_text());
        xr.key(&mut self.ed, k, clipboard);
    }

    fn count_frame(&mut self, ev: &ActiveEventLoop) {
        if let Some(n) = &mut self.frames {
            *n = n.saturating_sub(1);
            if *n == 0 {
                eprintln!("frame limit reached, memory {}", resident().map_or("unknown".into(), bytes));
                ev.exit();
            }
        }
    }
}

impl ApplicationHandler for Host {
    fn resumed(&mut self, ev: &ActiveEventLoop) {
        if self.xr.is_some() || ANDROID && self.win.is_none() && self.ui.xr_available && self.start_xr() {
            return;
        }
        if self.win.is_none()
            && let Err(e) = self.open_window(ev)
        {
            eprintln!("cannot open the window: {e}");
            ev.exit();
        }
    }

    /// Only phones do this, and may not come back.
    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.save_all();
        self.win = None;
    }

    /// The clipboard and the surface use the window system's connection, which closes with the event loop.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        (self.xr, self.win, self.painter) = (None, None, None);
    }

    fn user_event(&mut self, _: &ActiveEventLoop, _: ()) {
        if let Some(w) = &self.win {
            w.window.request_redraw();
        }
    }

    fn window_event(&mut self, ev: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        if let WindowEvent::KeyboardInput { event, .. } = &e
            && self.xr.is_some()
            && !self.typing_here()
        {
            #[cfg(target_os = "linux")]
            if self.keyboards.as_ref().is_some_and(|k| k.any()) {
                return; // it came from there already
            }
            return self.key(&KeyPress::from(event));
        }
        let Some(w) = &mut self.win else { return };
        if let (WindowEvent::KeyboardInput { .. }, Some(k)) = (&e, self.painter.as_mut().and_then(|p| p.keys.as_mut())) {
            k.hardware = true;
        }
        if w.state.on_window_event(&w.window, &e).repaint {
            w.window.request_redraw();
        }
        match e {
            WindowEvent::CloseRequested => {
                self.ui.request_quit(&self.ed);
                w.window.request_redraw();
            }
            WindowEvent::Resized(s) => {
                if let Some(p) = &self.painter {
                    w.surface.resize(&p.renderer.gpu, (s.width, s.height));
                }
                w.window.request_redraw();
            }
            WindowEvent::RedrawRequested => self.draw(ev),
            // It can still be seen, but may be ended without another word.
            WindowEvent::Focused(false) if ANDROID => _ = self.save_all(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, ev: &ActiveEventLoop) {
        if self.xr.is_some() {
            let goes_on = self.draw_xr(ev);
            // The window is only drawn when something happens to it, and once more when the headset is done.
            if let Some(w) = self.win.as_ref().filter(|_| !goes_on || self.wake_at.is_some_and(|t| t <= Instant::now())) {
                self.wake_at = None;
                w.window.request_redraw();
            }
            ev.set_control_flow(ControlFlow::Poll);
            self.count_frame(ev);
            return;
        }
        match self.wake_at {
            Some(t) if t <= Instant::now() => {
                self.wake_at = None;
                if let Some(w) = &self.win {
                    w.window.request_redraw();
                }
                ev.set_control_flow(ControlFlow::Wait);
            }
            Some(t) => ev.set_control_flow(ControlFlow::WaitUntil(t)),
            None => ev.set_control_flow(ControlFlow::Wait),
        }
    }
}

/// Leaves out what the bars of the system cover.
#[cfg(target_os = "android")]
fn keep_clear(input: &mut egui::RawInput, w: &Window) {
    let free = winit::platform::android::WindowExtAndroid::content_rect(w);
    let (size, Some(all)) = (w.inner_size(), input.screen_rect.as_mut()) else { return };
    let k = all.width() / size.width.max(1) as f32;
    let r = egui::Rect::from_min_max(egui::pos2(free.left as f32, free.top as f32) * k, egui::pos2(free.right as f32, free.bottom as f32) * k).intersect(*all);
    // It is empty until the system has thought about it.
    if r.width() > all.width() * 0.5 && r.height() > all.height() * 0.5 {
        *all = r;
    }
}

pub fn icon_image() -> image::RgbaImage {
    image::load_from_memory(include_bytes!("../../../assets/icon.png")).map(|i| i.into_rgba8()).unwrap_or_default()
}

/// With the icon, and on Linux the name that the `.desktop` file of [`crate::desktop`] expects, so
/// that docks and task bars show that icon for the window.
pub fn window_attributes(title: &str) -> winit::window::WindowAttributes {
    let i = icon_image();
    let (w, h) = i.dimensions();
    let a = Window::default_attributes().with_title(title).with_window_icon(winit::window::Icon::from_rgba(i.into_raw(), w, h).ok());
    #[cfg(target_os = "linux")]
    let a = {
        use crate::desktop::APP_ID;
        let a = winit::platform::wayland::WindowAttributesExtWayland::with_name(a, APP_ID, APP_ID);
        winit::platform::x11::WindowAttributesExtX11::with_name(a, APP_ID, APP_ID)
    };
    a
}
