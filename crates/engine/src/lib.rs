//! Dumb Engine's game-facing API.
//!
//! ```
//! use dumb_engine::*;
//!
//! component! {
//!     pub struct Spin { pub speed: f32 = 1.0 }
//! }
//!
//! pub fn setup(app: &mut App) {
//!     app.register::<Spin>();
//!     app.add_system(Stage::Update, "spin", |w| {
//!         let dt = w.dt();
//!         w.query_mut::<(&mut Transform, &Spin)>()
//!             .for_each(|(t, s)| t.rotation = Quat::from_rotation_y(s.speed * dt) * t.rotation);
//!     });
//! }
//! dumb_engine::export_module!(setup);
//! ```

mod behavior;
pub mod capi;
mod chips;
mod components;
mod input;
mod locale;
mod model;
mod net;
mod random;
mod scene;
mod transform;
mod ui;
mod xr_play;

pub use behavior::*;
pub use chips::*;
pub use components::*;
pub use dumb_ecs::*;
pub use dumb_macros::{behavior, solid};
pub use glam::{self, Affine3A, EulerRot, Mat3, Mat4, Quat, Vec2, Vec3, Vec4, vec2, vec3, vec4};
pub use input::*;
pub use locale::*;
pub use model::*;
pub use net::*;
pub use random::*;
pub use scene::*;
pub use transform::*;
pub use ui::*;
pub use xr_play::*;

/// Identifies the engine sources and compiler. See `build.rs`.
pub const FINGERPRINT: &str = env!("DUMB_FINGERPRINT");

/// Frame timing.
#[derive(Clone, Copy, Debug)]
pub struct Time {
    /// Seconds since the previous frame (or the fixed step, inside `FixedUpdate`).
    pub dt: f32,
    pub elapsed: f64,
    pub fixed_dt: f32,
    pub frame: u64,
}
impl Default for Time {
    fn default() -> Self {
        Time { dt: 0.0, elapsed: 0.0, fixed_dt: 1.0 / 60.0, frame: 0 }
    }
}

/// How the engine reads project files: from the project folder in the editor, from the pak in games. For
/// a path that ends with `/` it returns the names of the files below it, one per line.
#[derive(Clone)]
pub struct AssetSource(pub std::sync::Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Info,
    Warn,
    Error,
}

/// Recent log lines, shown in the editor console. Bounded, so logging every frame cannot leak.
#[derive(Default)]
pub struct Log {
    pub lines: std::collections::VecDeque<(Level, String)>,
    /// Total lines ever logged.
    pub total: u64,
}
impl Log {
    pub const MAX: usize = 1000;
}

/// Conveniences on [`World`] for the resources every game uses.
pub trait WorldExt {
    fn time(&self) -> Time;
    fn dt(&self) -> f32 {
        self.time().dt
    }
    fn input(&self) -> &Input;
    /// What the player does with the user interface.
    fn ui(&self) -> &Ui;
    fn log(&mut self, level: Level, msg: impl Into<String>);
    fn read_asset(&self, path: &str) -> Option<Vec<u8>>;
    /// Paths of all files in a folder, whose name ends with `/`.
    fn list_assets(&self, folder: &str) -> Vec<String>;
    fn name(&self, e: Entity) -> &str;
    fn find(&self, name: &str) -> Option<Entity>;
    fn children(&self, e: Entity) -> Vec<Entity>;
    fn despawn_tree(&mut self, e: Entity);
    /// Gives a model with bones an entity for each, to move it with. Those that are there already stay.
    fn add_joints(&mut self, model: Entity);
    /// The entity that moves this bone of a model.
    fn joint(&self, model: Entity, bone: &str) -> Option<Entity>;
}
impl WorldExt for World {
    fn time(&self) -> Time {
        self.resource::<Time>().copied().unwrap_or_default()
    }
    fn input(&self) -> &Input {
        static EMPTY: std::sync::OnceLock<Input> = std::sync::OnceLock::new();
        self.resource::<Input>().unwrap_or_else(|| EMPTY.get_or_init(Input::default))
    }
    fn ui(&self) -> &Ui {
        static EMPTY: std::sync::OnceLock<Ui> = std::sync::OnceLock::new();
        self.resource::<Ui>().unwrap_or_else(|| EMPTY.get_or_init(Ui::default))
    }
    fn log(&mut self, level: Level, msg: impl Into<String>) {
        let msg = msg.into();
        eprintln!("[{level:?}] {msg}");
        let l = self.resource_or_default::<Log>();
        if l.lines.len() == Log::MAX {
            l.lines.pop_front();
        }
        l.lines.push_back((level, msg));
        l.total += 1;
    }
    fn read_asset(&self, path: &str) -> Option<Vec<u8>> {
        (self.resource::<AssetSource>()?.0)(path)
    }
    fn list_assets(&self, folder: &str) -> Vec<String> {
        let list = self.read_asset(folder).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        list.lines().map(|l| format!("{folder}{l}")).collect()
    }
    fn name(&self, e: Entity) -> &str {
        self.get::<Name>(e).map_or("", |n| self.str(n.value))
    }
    fn find(&self, name: &str) -> Option<Entity> {
        self.query::<(Entity, &Name)>().iter().find(|(_, n)| self.str(n.value) == name).map(|(e, _)| e)
    }
    fn children(&self, e: Entity) -> Vec<Entity> {
        self.query::<(Entity, &Parent)>().iter().filter(|(_, p)| p.entity == e).map(|(c, _)| c).collect()
    }
    fn add_joints(&mut self, model: Entity) {
        if let Err(m) = add_joints(self, model) {
            let text = format!("{}: no joints: {m}", self.name(model));
            self.log(Level::Error, text);
        }
    }
    fn joint(&self, model: Entity, bone: &str) -> Option<Entity> {
        self.query::<(Entity, &Joint)>().iter().find(|(_, j)| j.model == model && self.str(j.bone) == bone).map(|(e, _)| e)
    }
    fn despawn_tree(&mut self, e: Entity) {
        for c in self.children(e) {
            self.despawn_tree(c);
        }
        self.despawn(e);
    }
}

/// What a game module sets up: components and systems.
pub struct App {
    pub world: World,
    pub schedule: Schedule,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}
impl App {
    /// An app with the engine's own components and transform propagation.
    pub fn new() -> Self {
        let mut a = App { world: World::new(), schedule: Schedule::default() };
        register_components(&mut a.world);
        a.world.insert_resource(Time::default());
        a.world.insert_resource(Input::default());
        a.world.insert_resource(Log::default());
        a.world.insert_resource(ChipRegistry::default());
        a.world.insert_resource(Collisions::default());
        a.world.insert_resource(PhysicsCommands::default());
        a.schedule.add(Stage::PreUpdate, "scene change", change_scenes);
        a.schedule.add(Stage::PreUpdate, "ui input", ui_input);
        let mut seen = 0;
        a.schedule.add_always(Stage::PostUpdate, "transforms", move |w| propagate_transforms(w, &mut seen));
        a.schedule.add_always(Stage::PostUpdate, "ui layout", layout_ui);
        a.world.insert_resource(Models::default());
        a.schedule.add_always(Stage::PostUpdate, "models", update_models);
        a
    }
    pub fn register<T: Component>(&mut self) -> &mut Self {
        // Not `World::register`, which insists on the layout it knows: after a hot reload the fields may
        // be different, and existing data is converted.
        self.world.register_info(T::info());
        self
    }
    /// Adds a system. One that panics is logged and disabled, so a bug in game code does not take the
    /// editor down (exported games are built with `panic = "abort"` and do stop).
    pub fn add_system(&mut self, stage: Stage, name: &str, mut f: impl FnMut(&mut World) + Send + 'static) -> &mut Self {
        let (label, mut dead) = (name.to_string(), false);
        self.schedule.add(stage, name, move |w| {
            if !dead && std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(w))).is_err() {
                dead = true;
                w.log(Level::Error, format!("system {label:?} panicked and was disabled until the next reload"));
            }
        });
        self
    }
    /// Adds a chip to the circuits palette.
    pub fn add_chip(&mut self, c: ChipDef) -> &mut Self {
        self.world.resource_or_default::<ChipRegistry>().add(c);
        self
    }
    /// Advances one frame: fixed steps as needed, then the per-frame stages.
    pub fn update(&mut self, dt: f32, playing: bool) {
        let mut t = self.world.time();
        let steps = {
            let acc = self.world.resource_or_default::<FixedAccumulator>();
            // Drop time after a long stall instead of spiralling.
            acc.0 = if playing { (acc.0 + dt).min(t.fixed_dt * 5.0) } else { 0.0 };
            let n = (acc.0 / t.fixed_dt) as u32;
            acc.0 -= n as f32 * t.fixed_dt;
            n
        };
        let run = |s: &mut Self, stage| s.schedule.run(stage, &mut s.world, playing);
        t.dt = dt;
        self.world.insert_resource(t);
        run(self, Stage::PreUpdate);
        t.dt = t.fixed_dt;
        self.world.insert_resource(t);
        if playing {
            // Events cover every fixed step of this frame.
            self.world.insert_resource(Collisions::default());
        }
        for _ in 0..steps {
            run(self, Stage::FixedUpdate);
        }
        t.dt = dt;
        self.world.insert_resource(t);
        run(self, Stage::Update);
        run(self, Stage::PostUpdate);
        if playing {
            t.elapsed += dt as f64;
            t.frame += 1;
            self.world.insert_resource(t);
        }
        if let Some(i) = self.world.resource_mut::<Input>() {
            i.end_frame();
        }
    }
}

#[derive(Default)]
struct FixedAccumulator(f32);

/// Exports `fn setup(app: &mut App)` so the editor can hot-load the crate as a `cdylib`.
/// Exported games call the function directly and link everything statically.
#[macro_export]
macro_rules! export_module {
    ($f:path) => {
        #[cfg(feature = "hot")]
        #[unsafe(no_mangle)]
        pub extern "C" fn dumb_fingerprint(len: *mut usize) -> *const u8 {
            // SAFETY: the loader passes a valid pointer.
            unsafe { *len = $crate::FINGERPRINT.len() };
            $crate::FINGERPRINT.as_ptr()
        }
        #[cfg(feature = "hot")]
        #[unsafe(no_mangle)]
        pub fn dumb_module(app: &mut $crate::App) -> bool {
            ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {
                $f(app);
            }))
            .is_ok()
        }
    };
}
