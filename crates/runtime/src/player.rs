//! Runs a game in a window, on a phone, or in a headset.

use crate::*;
use dumb_engine::*;
use dumb_render::*;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Fullscreen, Window, WindowId},
};

#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;

pub type Setup = fn(&mut App);

/// Feeds a window event into the input state.
pub fn apply_window_event(input: &mut Input, ev: &WindowEvent) {
    match ev {
        WindowEvent::KeyboardInput { event, .. } => KeyPress::from(event).apply(input),
        WindowEvent::MouseInput { state, button, .. } => {
            let b = match button {
                MouseButton::Left => 0,
                MouseButton::Right => 1,
                MouseButton::Middle => 2,
                MouseButton::Back => 3,
                MouseButton::Forward => 4,
                MouseButton::Other(_) => return,
            };
            input.mouse.set(b, *state == ElementState::Pressed)
        }
        WindowEvent::CursorMoved { position, .. } => {
            let p = vec2(position.x as f32, position.y as f32);
            input.cursor_delta += p - input.cursor;
            input.cursor = p
        }
        WindowEvent::MouseWheel { delta, .. } => {
            input.scroll += match delta {
                MouseScrollDelta::LineDelta(x, y) => vec2(*x, *y),
                MouseScrollDelta::PixelDelta(p) => vec2(p.x as f32, p.y as f32) / 40.0,
            }
        }
        WindowEvent::Touch(t) => {
            let p = vec2(t.location.x as f32, t.location.y as f32);
            match t.phase {
                TouchPhase::Started => input.touches.push(Touch { id: t.id, position: p, began: true }),
                TouchPhase::Moved => input.touches.iter_mut().filter(|o| o.id == t.id).for_each(|o| o.position = p),
                TouchPhase::Ended | TouchPhase::Cancelled => input.touches.retain(|o| o.id != t.id),
            }
        }
        WindowEvent::Focused(false) => input.release_all(),
        _ => {}
    }
}

/// Builds the app of an exported game from its assets.
fn boot(assets: AssetSource, setups: &[Setup], _libs: Option<&std::path::Path>) -> (App, GameConfig) {
    let cfg = (assets.0)(CONFIG_PATH).and_then(|b| String::from_utf8(b).ok()).map_or_else(GameConfig::default, |s| GameConfig::parse(&s));
    let mut app = new_app();
    app.world.insert_resource(assets);
    load_locales(&mut app.world, &system_language(), &cfg.language);
    app.world.insert_resource(Time { fixed_dt: 1.0 / cfg.tick_rate.clamp(10, 1000) as f32, ..Default::default() });
    setups.iter().for_each(|s| s(&mut app));
    // Swift code ships as a library next to the executable.
    #[cfg(feature = "hot")]
    if let Some(lib) = _libs.map(|d| d.join(format!("{}game_swift{}", std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX)))
        && lib.exists()
        && let Err(e) = load_module(&mut app, 2, &lib)
    {
        eprintln!("{e}");
    }
    load_scene_file(&mut app.world, &cfg.scene);
    // Position everything before systems look at it.
    app.update(0.0, false);
    app.schedule.run(Stage::Start, &mut app.world, true);
    (app, cfg)
}

/// Entry point of exported desktop and iOS games: assets come from this executable, a `.dpak` next to
/// it, or a bundle's resources.
#[cfg(not(target_os = "android"))]
pub fn play(setups: &[Setup]) {
    let exe = std::env::current_exe().expect("cannot find the executable");
    let dir = exe.parent().expect("executable has a folder");
    let pak = [exe.clone(), exe.with_extension("dpak"), dir.join("data.dpak"), dir.join("../Resources/data.dpak")]
        .iter()
        .find_map(|p| Pak::open(p).ok());
    let Some(pak) = pak else {
        eprintln!("game data not found next to {}", exe.display());
        std::process::exit(1)
    };
    let (app, cfg) = boot(AssetSource(std::sync::Arc::new(move |p| pak.read(p))), setups, Some(dir));
    run(app, cfg, EventLoop::new().expect("no display"));
}

#[cfg(target_os = "android")]
pub fn play_android(android: AndroidApp, setups: &[Setup]) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let mut asset = android.asset_manager().open(c"data.dpak").expect("data.dpak missing from the APK");
    // Stored uncompressed in the APK, so this is a memory map rather than a copy. Leaked: it is needed
    // until the process ends.
    let bytes = asset.buffer().expect("cannot map data.dpak");
    let bytes: &'static [u8] = unsafe { std::slice::from_raw_parts(bytes.as_ptr(), bytes.len()) };
    std::mem::forget(asset);
    let pak = Pak::from_static(bytes).expect("damaged data.dpak");
    let (app, cfg) = boot(AssetSource(std::sync::Arc::new(move |p| pak.read(p))), setups, None);
    run(app, cfg, EventLoop::builder().with_android_app(android).build().expect("no event loop"));
    // Android keeps the process and starts in it again, but there can be only one event loop in each.
    std::process::exit(0);
}

/// Runs an app until its window closes or the headset session ends.
pub fn run(app: App, cfg: GameConfig, ev: EventLoop<()>) {
    ev.set_control_flow(ControlFlow::Poll);
    let mut p = Player { app, cfg, window: None, gpu: None, last: Instant::now(), frames: frame_limit(), #[cfg(feature = "xr")] xr: None, #[cfg(all(feature = "xr", target_os = "linux"))] keyboards: None };
    if let Err(e) = ev.run_app(&mut p) {
        eprintln!("event loop: {e}");
    }
}

/// `DUMB_FRAMES=n` quits after n frames; used by smoke tests.
fn frame_limit() -> Option<u64> {
    std::env::var("DUMB_FRAMES").ok()?.parse().ok()
}

struct Win {
    surface: WindowSurface,
    window: Arc<Window>,
}

struct Player {
    app: App,
    cfg: GameConfig,
    window: Option<Win>,
    /// Outlives the window: phones destroy the surface whenever the app goes to the background.
    gpu: Option<Renderer>,
    last: Instant,
    frames: Option<u64>,
    #[cfg(feature = "xr")]
    xr: Option<(dumb_xr::Xr, Renderer)>,
    /// With a headset, there is no window that gets the keys.
    #[cfg(all(feature = "xr", target_os = "linux"))]
    keyboards: Option<Keyboards>,
}

impl Player {
    fn dt(&mut self) -> f32 {
        let now = Instant::now();
        // Long pauses (breakpoints, suspended apps) become one slow frame.
        (now - std::mem::replace(&mut self.last, now)).min(Duration::from_millis(100)).as_secs_f32()
    }

    fn count_frame(&mut self, ev: &ActiveEventLoop) {
        if let Some(n) = &mut self.frames {
            *n = n.saturating_sub(1);
            if *n == 0 {
                eprintln!("frame limit reached");
                ev.exit();
            }
        }
    }

    fn open_window(&mut self, ev: &ActiveEventLoop) -> Result<(), String> {
        let mut a = Window::default_attributes().with_title(&self.cfg.title).with_inner_size(winit::dpi::LogicalSize::new(self.cfg.width, self.cfg.height));
        if self.cfg.fullscreen {
            a = a.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let window = Arc::new(ev.create_window(a).map_err(|e| e.to_string())?);
        let instance = self.gpu.as_ref().map_or_else(instance, |r| r.gpu.instance.clone());
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let gpu = match &self.gpu {
            Some(r) => r.gpu.clone(),
            None => Gpu::new(instance, Some(&surface))?,
        };
        let s = window.inner_size();
        let surface = WindowSurface::new(&gpu, surface, (s.width, s.height), self.cfg.vsync, false)?;
        if self.gpu.is_none() {
            let samples = if self.cfg.samples > 1 { 4 } else { 1 };
            self.gpu = Some(Renderer::new(gpu, RenderOptions { format: surface.format, samples, shadows: self.cfg.shadows, picking: false }));
        }
        window.request_redraw();
        self.window = Some(Win { surface, window });
        Ok(())
    }

    fn draw(&mut self) {
        let dt = self.dt();
        let (Some(win), Some(r)) = (&mut self.window, &mut self.gpu) else { return };
        let size = win.surface.size();
        if let Some(i) = self.app.world.resource_mut::<Input>() {
            i.viewport = vec2(size.0 as f32, size.1 as f32);
        }
        self.app.update(dt, true);
        if let Some((tex, view)) = win.surface.acquire(&r.gpu) {
            let camera = CameraView::main(&self.app.world, size.0 as f32 / size.1 as f32)
                .unwrap_or_else(|| CameraView { hud: true, ..CameraView::from_camera(&Camera::default(), Affine3A::IDENTITY, 1.0) });
            r.render(&mut self.app.world, &[Target { view: &view, size, area: size, camera }], &Overlay::default());
            win.window.pre_present_notify();
            r.gpu.queue.present(tex);
        }
        win.window.request_redraw();
    }

    #[cfg(feature = "xr")]
    fn draw_xr(&mut self, ev: &ActiveEventLoop) {
        let Some((xr, r)) = &mut self.xr else { return };
        let status = xr.poll();
        #[cfg(target_os = "linux")]
        if let (Some(k), Some(i)) = (&mut self.keyboards, self.app.world.resource_mut::<Input>()) {
            k.read(matches!(status, dumb_xr::Status::Running) && xr.focused).iter().for_each(|k| k.apply(i));
        }
        match status {
            dumb_xr::Status::Exit => return ev.exit(),
            dumb_xr::Status::Idle => return std::thread::sleep(Duration::from_millis(20)),
            dumb_xr::Status::Running => {}
        }
        let r = xr.begin(r.gpu_time).and_then(|mut f| {
            if let Some(i) = self.app.world.resource_mut::<Input>() {
                i.xr = f.state;
            }
            self.app.update(f.dt, true);
            let passthrough = xr_passthrough(&self.app.world);
            if let Some(t) = xr.targets(&mut f)? {
                let (origin, mut cam) = (xr_origin(&self.app.world), main_camera(&self.app.world));
                cam.background.0[3] = if passthrough { 0.0 } else { 1.0 };
                let targets = [0, 1].map(|i| Target { view: &t[i], size: xr.size, area: f.size, camera: eye_camera(&f.eyes[i], origin, &cam) });
                r.render(&mut self.app.world, &targets, &Overlay::default());
            }
            xr.end(f, passthrough)
        });
        if let Err(e) = r {
            eprintln!("{e}");
            ev.exit();
        }
    }
}

#[cfg(feature = "xr")]
fn main_camera(w: &World) -> Camera {
    w.query::<&Camera>().iter().max_by_key(|c| c.priority).copied().unwrap_or_default()
}

/// The render camera of one eye, taking planes and background from the scene's camera. The room shows
/// through a background with an alpha of 0.
#[cfg(feature = "xr")]
pub fn eye_camera(eye: &dumb_xr::Eye, origin: Affine3A, cam: &Camera) -> CameraView {
    // The origin's scale changes the player's size, which must scale eye distance but not the image.
    let world = origin * eye.pose.affine();
    let (_, r, t) = world.to_scale_rotation_translation();
    CameraView {
        world: Affine3A::from_rotation_translation(r, t),
        proj: perspective(eye.tangents, cam.near.max(1e-3), cam.far.max(cam.near + 0.01)),
        background: cam.background,
        hud: false,
    }
}

impl ApplicationHandler for Player {
    fn resumed(&mut self, ev: &ActiveEventLoop) {
        #[cfg(feature = "xr")]
        if self.cfg.xr && self.xr.is_none() {
            match dumb_xr::Xr::start(&self.cfg.title) {
                Ok((xr, g)) => {
                    eprintln!("XR: {}", xr.runtime);
                    let gpu = Gpu { instance: g.instance, adapter: g.adapter, device: g.device, queue: g.queue };
                    let samples = if self.cfg.samples > 1 { 4 } else { 1 };
                    let r = Renderer::new(gpu, RenderOptions { format: xr.format, samples, shadows: self.cfg.shadows, picking: false });
                    self.xr = Some((xr, r));
                    #[cfg(target_os = "linux")]
                    (self.keyboards = Keyboards::new());
                    return;
                }
                Err(e) => eprintln!("{e}; playing in a window instead"),
            }
        }
        #[cfg(feature = "xr")]
        if self.xr.is_some() {
            return;
        }
        if self.window.is_none()
            && let Err(e) = self.open_window(ev)
        {
            eprintln!("cannot open the window: {e}");
            ev.exit();
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.window = None;
        if let Some(i) = self.app.world.resource_mut::<Input>() {
            i.release_all();
        }
    }

    /// Surfaces use the window system's connection, which closes with the event loop.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.window = None;
    }

    fn window_event(&mut self, ev: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        match e {
            WindowEvent::CloseRequested => ev.exit(),
            WindowEvent::Resized(s) => {
                if let (Some(w), Some(r)) = (&mut self.window, &self.gpu) {
                    w.surface.resize(&r.gpu, (s.width, s.height));
                }
            }
            WindowEvent::RedrawRequested => {
                self.draw();
                self.count_frame(ev);
            }
            e => {
                if let Some(i) = self.app.world.resource_mut::<Input>() {
                    apply_window_event(i, &e)
                }
            }
        }
    }

    fn about_to_wait(&mut self, ev: &ActiveEventLoop) {
        #[cfg(feature = "xr")]
        if self.xr.is_some() {
            // The headset sets the pace; there is no window whose events would wake us.
            ev.set_control_flow(ControlFlow::Poll);
            self.draw_xr(ev);
            self.count_frame(ev);
            return;
        }
        // Redraws are paced by presentation, so just wait for them.
        ev.set_control_flow(ControlFlow::Wait);
    }
}
