//! The window that `dumb` opens without a project, as it does when started from the system's app
//! menu or dock: recent projects, new ones, and opening a folder. Choosing one hands the event loop
//! over to the editor.

use crate::{
    core::Wake,
    desktop, host,
    theme::{self, Palette},
    tr::{t, tf},
};
use dumb_render::{Gpu, WindowSurface, instance};
use egui::{Align, Color32, Layout, RichText, Sense, Ui, pos2, vec2};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    platform::run_on_demand::EventLoopExtRunOnDemand,
    window::{Window, WindowId},
};

const MAX_RECENT: usize = 12;

// ---- recent projects -----------------------------------------------------------------------------

/// Projects opened before, the last first. Those that are gone are left out.
pub fn recent() -> Vec<PathBuf> {
    let s = crate::tr::setting("recent").unwrap_or_default();
    s.split('\t').filter(|s| !s.is_empty()).map(PathBuf::from).filter(|p| p.join("project.toml").exists()).collect()
}

/// Puts a project at the top of [`recent`].
pub fn remember(root: &Path) {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut all = recent();
    all.retain(|p| *p != root);
    all.insert(0, root);
    all.truncate(MAX_RECENT);
    save_recent(&all);
}

fn save_recent(all: &[PathBuf]) {
    // One line in the settings, with tabs between them; a name with either in it cannot be kept.
    let names: Vec<_> = all.iter().map(|p| p.to_string_lossy()).filter(|s| !s.contains(['\t', '\n', '\r'])).collect();
    crate::tr::save_setting("recent", &names.join("\t"));
}

/// What was typed, with `~` as the home folder.
fn typed_path(s: &str) -> PathBuf {
    let s = s.trim();
    match (s.strip_prefix('~'), std::env::home_dir()) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => home.join(rest.trim_start_matches(['/', '\\'])),
        _ => PathBuf::from(s),
    }
}

/// The home folder as `~`, which is shorter and says the same.
fn short(p: &Path) -> String {
    match std::env::home_dir().and_then(|h| p.strip_prefix(h).ok().map(Path::to_path_buf)) {
        Some(rest) if cfg!(unix) => Path::new("~").join(rest).display().to_string(),
        _ => p.display().to_string(),
    }
}

/// Asks the system for a folder. `Ok(None)` when the person changed their mind, and an error when
/// there is no way to ask.
fn pick_folder(title: &str, start: &Path) -> Result<Option<PathBuf>, String> {
    use std::process::{Command, Stdio};
    let mut tries = vec![];
    if cfg!(target_os = "macos") {
        let mut c = Command::new("osascript");
        // Arguments and not text in the script, which would need quoting.
        let script = "POSIX path of (choose folder with prompt (item 1 of argv) default location (POSIX file (item 2 of argv)))";
        // It would open behind the launcher otherwise.
        c.args(["-e", "on run argv", "-e", "activate", "-e", script, "-e", "end run", title]).arg(start);
        tries.push(c);
    } else {
        let mut z = Command::new("zenity");
        z.args(["--file-selection", "--directory"]).arg(format!("--title={title}")).arg(format!("--filename={}/", start.display()));
        let mut k = Command::new("kdialog");
        k.arg("--getexistingdirectory").arg(start).arg("--title").arg(title);
        tries.extend([z, k]);
    }
    for mut c in tries {
        match c.stdin(Stdio::null()).stderr(Stdio::null()).output() {
            Ok(o) if o.status.success() => {
                let s = String::from_utf8_lossy(&o.stdout).trim_end_matches(['\n', '\r']).to_string();
                return Ok((!s.is_empty()).then(|| PathBuf::from(s)));
            }
            // All three say 1 when the person cancels. Anything else is a broken dialog: the next one may work.
            Ok(o) if o.status.code() == Some(1) => return Ok(None),
            Ok(_) | Err(_) => {}
        }
    }
    Err(t("There is no folder dialog here (zenity or kdialog). Type the folder instead.").into())
}

// ---- the interface -------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Open,
    Place,
}

/// What a worker thread found.
enum Done {
    Folder(Pick, Result<Option<PathBuf>, String>),
    Created(Result<PathBuf, String>),
    Installed(Result<PathBuf, String>),
}

struct NewProject {
    name: String,
    place: String,
    swift: bool,
}

pub struct Launcher {
    recent: Vec<PathBuf>,
    new: Option<NewProject>,
    /// A folder to open, typed where the system has no dialog for it.
    typed: Option<String>,
    /// And whether it is bad news.
    message: Option<(String, bool)>,
    busy: bool,
    tx: mpsc::Sender<Done>,
    rx: mpsc::Receiver<Done>,
    wake: Wake,
    logo: Option<egui::TextureHandle>,
    installed: bool,
    /// Set once one is chosen; the window then closes.
    pub chosen: Option<PathBuf>,
}

impl Launcher {
    pub fn new(wake: Wake, error: Option<String>) -> Self {
        let (tx, rx) = mpsc::channel();
        Launcher {
            recent: recent(),
            new: None,
            typed: None,
            message: error.map(|e| (e, true)),
            busy: false,
            tx,
            rx,
            wake,
            logo: None,
            installed: desktop::installed(),
            chosen: None,
        }
    }

    /// Runs `f` on another thread, as the interface may not wait.
    fn work(&mut self, f: impl FnOnce() -> Done + Send + 'static) {
        self.busy = true;
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            _ = tx.send(f());
            wake();
        });
    }

    fn ask_folder(&mut self, pick: Pick, start: PathBuf) {
        let title = if pick == Pick::Open { t("Open a Project") } else { t("Where to Put the Project") };
        self.work(move || Done::Folder(pick, pick_folder(title, &start)));
    }

    /// Where new projects go, unless the person says otherwise: next to the last one.
    fn usual_place(&self) -> PathBuf {
        let home = std::env::home_dir().unwrap_or_default();
        self.recent.first().and_then(|p| p.parent()).map_or(home, Path::to_path_buf)
    }

    fn open(&mut self, p: PathBuf) {
        // The file itself is fine too.
        let p = if p.file_name().is_some_and(|n| n == "project.toml") { p.parent().map_or(p.clone(), Path::to_path_buf) } else { p };
        if p.join("project.toml").exists() {
            self.chosen = Some(p);
        } else {
            self.message = Some((tf("There is no project.toml in {folder}", &[("folder", &short(&p))]), true));
        }
    }

    fn poll(&mut self) {
        while let Ok(d) = self.rx.try_recv() {
            self.busy = false;
            match d {
                Done::Folder(_, Ok(None)) => {}
                Done::Folder(Pick::Open, Ok(Some(p))) => self.open(p),
                Done::Folder(Pick::Place, Ok(Some(p))) => {
                    if let Some(n) = &mut self.new {
                        n.place = p.display().to_string();
                    }
                }
                Done::Folder(pick, Err(e)) => {
                    self.message = Some((e, true));
                    if pick == Pick::Open {
                        self.typed = Some(String::new());
                    }
                }
                Done::Created(Ok(p)) => self.open(p),
                Done::Created(Err(e)) => self.message = Some((e, true)),
                Done::Installed(Ok(p)) => {
                    self.installed = true;
                    self.message = Some((tf("Dumb Engine is now among your apps: {place}", &[("place", &short(&p))]), false));
                }
                Done::Installed(Err(e)) => self.message = Some((e, true)),
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        self.poll();
        let p = theme::palette(ui.ctx());
        if let Some(f) = ui.ctx().input(|i| i.raw.dropped_files.iter().next().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty())) {
            self.open(f);
        }
        let logo = self.logo.get_or_insert_with(|| {
            let i = host::icon_image();
            let (w, h) = i.dimensions();
            ui.ctx().load_texture("logo", egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &i), Default::default())
        });
        let logo = egui::load::SizedTexture::new(logo.id(), vec2(56.0, 56.0));
        let frame = egui::Frame::new().fill(p.window).inner_margin(28.0);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Image::new(logo));
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Dumb Engine").size(24.0).strong());
                    ui.label(RichText::new(tf("Version {version}", &[("version", &env!("CARGO_PKG_VERSION"))])).color(p.dim));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if desktop::SUPPORTED && !self.installed && ui.add_enabled(!self.busy, egui::Button::new(t("Add to Apps")).min_size(vec2(0.0, 30.0))).on_hover_text(t("Puts Dumb Engine with its icon in the menu of apps")).clicked() {
                        self.work(|| Done::Installed(desktop::install()));
                    }
                });
            });
            ui.add_space(20.0);
            let bottom = 44.0 + if self.message.is_some() { 26.0 } else { 0.0 };
            if self.new.is_some() {
                self.new_project(ui, &p);
            } else if self.typed.is_some() {
                self.type_folder(ui);
            } else {
                ui.label(RichText::new(t("Recent Projects")).color(p.dim).size(12.5));
                ui.add_space(6.0);
                let h = (ui.available_height() - bottom).max(60.0);
                egui::Frame::new().fill(p.panel).corner_radius(12.0).inner_margin(6.0).show(ui, |ui| {
                    ui.set_min_size(vec2(ui.available_width(), h - 12.0));
                    ui.set_max_height(h - 12.0);
                    self.list(ui, &p);
                });
            }
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                ui.horizontal(|ui| {
                    if self.new.is_some() || self.typed.is_some() {
                        return; // those have buttons of their own
                    }
                    let size = vec2(0.0, 32.0);
                    let idle = !self.busy;
                    if ui.add_enabled(idle, egui::Button::new(RichText::new(t("New Project...")).color(Color32::WHITE)).fill(p.accent).min_size(size)).clicked() {
                        self.message = None;
                        self.new = Some(NewProject { name: t("My Game").into(), place: self.usual_place().display().to_string(), swift: false });
                    }
                    if ui.add_enabled(idle, egui::Button::new(t("Open...")).min_size(size)).clicked() {
                        self.message = None;
                        let start = self.usual_place();
                        self.ask_folder(Pick::Open, start);
                    }
                    if self.busy {
                        ui.spinner();
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(t("Or drop a project folder here")).color(p.faint).size(12.0));
                    });
                });
                if let Some((m, bad)) = &self.message {
                    ui.add_space(6.0);
                    ui.label(RichText::new(m).color(if *bad { p.red } else { p.green }));
                }
            });
        });
    }

    fn list(&mut self, ui: &mut Ui, p: &Palette) {
        if self.recent.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(t("No projects yet. Make a new one, or open a folder with one in it.")).color(p.dim));
            });
            return;
        }
        let mut forget = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (i, path) in self.recent.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
                let x = egui::Rect::from_center_size(r.right_center() - vec2(22.0, 0.0), vec2(26.0, 26.0));
                let on_x = resp.hover_pos().is_some_and(|h| x.contains(h));
                if resp.hovered() {
                    ui.painter().rect_filled(r, 9.0, if resp.is_pointer_button_down_on() && !on_x { p.press } else { p.hover });
                }
                theme::icon(ui.painter(), egui::Rect::from_center_size(r.left_center() + vec2(22.0, 0.0), vec2(18.0, 18.0)), "folder", p.accent);
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let painter = ui.painter().with_clip_rect(egui::Rect::from_min_max(r.min, pos2(r.right() - 44.0, r.bottom())));
                painter.text(pos2(r.left() + 44.0, r.center().y - 1.0), egui::Align2::LEFT_BOTTOM, name, egui::FontId::proportional(14.0), p.text);
                painter.text(pos2(r.left() + 44.0, r.center().y + 2.0), egui::Align2::LEFT_TOP, short(path), egui::FontId::proportional(11.5), p.dim);
                if resp.hovered() {
                    if on_x {
                        ui.painter().rect_filled(x, 7.0, p.press);
                    }
                    theme::icon(ui.painter(), x.shrink(6.0), "close", p.dim);
                }
                let resp = resp.on_hover_text(path.display().to_string());
                if resp.clicked() {
                    if on_x { forget = Some(i) } else { self.chosen = Some(path.clone()) }
                }
            }
        });
        if let Some(i) = forget {
            self.recent.remove(i);
            save_recent(&self.recent);
        }
    }

    fn new_project(&mut self, ui: &mut Ui, p: &Palette) {
        let busy = self.busy;
        let Some(n) = &mut self.new else { return };
        let (mut create, mut cancel, mut choose) = (false, false, false);
        ui.label(RichText::new(t("New Project")).color(p.dim).size(12.5));
        ui.add_space(6.0);
        egui::Frame::new().fill(p.panel).corner_radius(12.0).inner_margin(16.0).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            egui::Grid::new("new project").num_columns(2).spacing(vec2(12.0, 10.0)).show(ui, |ui| {
                ui.label(t("Name"));
                let name = ui.add(egui::TextEdit::singleline(&mut n.name).desired_width(f32::INFINITY));
                if name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    create = true;
                }
                ui.end_row();
                ui.label(t("Folder"));
                ui.horizontal(|ui| {
                    choose = ui.add_enabled(!busy, egui::Button::new(t("Choose..."))).clicked();
                    ui.add(egui::TextEdit::singleline(&mut n.place).desired_width(f32::INFINITY));
                });
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut n.swift, t("Code in Swift instead of Rust"));
                ui.end_row();
            });
            let name = n.name.trim();
            let place = typed_path(&n.place).join(name);
            // Started from a menu, the current folder is `/`, so a relative one means nothing.
            let bad = name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') || !place.is_absolute();
            ui.add_space(8.0);
            ui.label(RichText::new(tf("It will be in {folder}", &[("folder", &short(&place))])).color(p.dim).size(12.0));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let b = egui::Button::new(RichText::new(t("Create")).color(Color32::WHITE)).fill(p.accent).min_size(vec2(84.0, 30.0));
                create = (ui.add_enabled(!busy && !bad, b).clicked() || create) && !busy && !bad;
                cancel = ui.add_enabled(!busy, egui::Button::new(t("Cancel")).min_size(vec2(0.0, 30.0))).clicked();
            });
        });
        if choose {
            let start = Some(typed_path(&n.place)).filter(|d| d.is_dir()).unwrap_or_else(|| self.usual_place());
            self.ask_folder(Pick::Place, start);
        } else if create {
            let (name, swift) = (n.name.trim().to_string(), n.swift);
            let root = typed_path(&n.place).join(&name);
            self.message = None;
            self.work(move || Done::Created(dumb_export::Project::create(&root, &name, swift).map(|p| p.root)));
        } else if cancel {
            self.new = None;
        }
    }

    fn type_folder(&mut self, ui: &mut Ui) {
        let Some(s) = &mut self.typed else { return };
        ui.label(t("Project folder"));
        let r = ui.add(egui::TextEdit::singleline(s).desired_width(f32::INFINITY).hint_text("~/Games/my-game"));
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let (mut go, mut cancel) = (enter, false);
        ui.horizontal(|ui| {
            go |= ui.button(t("Open")).clicked();
            cancel = ui.button(t("Cancel")).clicked();
        });
        if go {
            let p = typed_path(s);
            self.open(p);
        } else if cancel {
            self.typed = None;
        }
    }
}

// ---- the window ----------------------------------------------------------------------------------

struct Win {
    window: Arc<Window>,
    surface: WindowSurface,
    state: egui_winit::State,
    gpu: Gpu,
    canvas: host::Canvas,
}

struct App {
    launcher: Launcher,
    win: Option<Win>,
    wake_at: Option<Instant>,
    frames: Option<u32>,
    error: Option<String>,
}

/// Shows the launcher until a project is chosen, or the window closed: then `None`. `error` is
/// what went wrong with the last choice.
pub fn choose(ev: &mut EventLoop<()>, error: Option<String>) -> Result<Option<PathBuf>, String> {
    let proxy = std::sync::Mutex::new(ev.create_proxy());
    let wake: Wake = Arc::new(move || _ = proxy.lock().unwrap().send_event(()));
    let frames = std::env::var("DUMB_FRAMES").ok().and_then(|f| f.parse().ok());
    let mut app = App { launcher: Launcher::new(wake, error), win: None, wake_at: None, frames, error: None };
    ev.run_app_on_demand(&mut app).map_err(|e| e.to_string())?;
    match app.error {
        Some(e) => Err(e),
        None => Ok(app.launcher.chosen),
    }
}

impl App {
    fn open_window(&mut self, ev: &ActiveEventLoop) -> Result<(), String> {
        let a = host::window_attributes("Dumb Engine").with_inner_size(winit::dpi::LogicalSize::new(760, 560)).with_min_inner_size(winit::dpi::LogicalSize::new(560, 420));
        let window = Arc::new(ev.create_window(a).map_err(|e| e.to_string())?);
        let instance = instance();
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let gpu = Gpu::new(instance, Some(&surface))?;
        let s = window.inner_size();
        let surface = WindowSurface::new(&gpu, surface, (s.width, s.height), true, true)?;
        let dark = match crate::tr::setting("dark") {
            Some(d) => d == "true",
            None => window.theme() != Some(winit::window::Theme::Light),
        };
        let canvas = host::Canvas::new(&gpu, surface.format, dark);
        let max = gpu.device.limits().max_texture_dimension_2d as usize;
        let state = egui_winit::State::new(canvas.ctx.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, Some(max));
        window.request_redraw();
        self.win = Some(Win { window, surface, state, gpu, canvas });
        Ok(())
    }

    fn draw(&mut self, ev: &ActiveEventLoop) {
        let Some(w) = &mut self.win else { return };
        let now = Instant::now();
        let input = w.state.take_egui_input(&w.window);
        let Some((tex, view)) = w.surface.acquire(&w.gpu) else {
            self.wake_at = Some(now + Duration::from_millis(200));
            return;
        };
        let ctx = w.canvas.ctx.clone();
        let out = ctx.run_ui(input, |ui| self.launcher.ui(ui));
        let frame = w.canvas.paint(&w.gpu, out, &view, w.surface.size(), wgpu::Color::BLACK);
        w.state.handle_platform_output(&w.window, frame.platform);
        w.window.pre_present_notify();
        w.gpu.queue.present(tex);
        self.wake_at = None;
        if frame.repaint_after.is_zero() {
            w.window.request_redraw();
        } else {
            self.wake_at = now.checked_add(frame.repaint_after);
        }
        if let Some(n) = &mut self.frames {
            *n = n.saturating_sub(1);
            if *n == 0 {
                ev.exit();
            }
        }
        if self.launcher.chosen.is_some() {
            ev.exit();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, ev: &ActiveEventLoop) {
        if self.win.is_none()
            && let Err(e) = self.open_window(ev)
        {
            self.error = Some(format!("cannot open the window: {e}"));
            ev.exit();
        }
    }

    /// The editor opens a window of its own, on the same event loop.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.win = None;
    }

    fn user_event(&mut self, _: &ActiveEventLoop, _: ()) {
        if let Some(w) = &self.win {
            w.window.request_redraw();
        }
    }

    fn window_event(&mut self, ev: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        let Some(w) = &mut self.win else { return };
        if w.state.on_window_event(&w.window, &e).repaint {
            w.window.request_redraw();
        }
        match e {
            WindowEvent::CloseRequested => ev.exit(),
            WindowEvent::Resized(s) => {
                w.surface.resize(&w.gpu, (s.width, s.height));
                w.window.request_redraw();
            }
            WindowEvent::RedrawRequested => self.draw(ev),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, ev: &ActiveEventLoop) {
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
