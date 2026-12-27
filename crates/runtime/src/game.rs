use dumb_engine::*;
use std::path::{Component as Part, Path, PathBuf};

/// Runtime settings, stored in the pak as `game.cfg` with one `key=value` per line.
#[derive(Clone, Debug, PartialEq)]
pub struct GameConfig {
    pub title: String,
    pub scene: String,
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    pub vsync: bool,
    pub samples: u32,
    pub shadows: bool,
    pub xr: bool,
    /// Fixed steps per second.
    pub tick_rate: u32,
    /// Shown to players whose own language the game does not have.
    pub language: String,
}
impl Default for GameConfig {
    fn default() -> Self {
        GameConfig {
            title: "Game".into(),
            scene: "main.scene".into(),
            width: 1280,
            height: 720,
            fullscreen: false,
            vsync: true,
            samples: 4,
            shadows: true,
            xr: false,
            tick_rate: 60,
            language: String::new(),
        }
    }
}
pub const CONFIG_PATH: &str = "game.cfg";

impl GameConfig {
    pub fn to_text(&self) -> String {
        let GameConfig { title, scene, width, height, fullscreen, vsync, samples, shadows, xr, tick_rate, language } = self;
        let title = title.replace(['\n', '\r'], " ");
        format!(
            "title={title}\nscene={scene}\nwidth={width}\nheight={height}\nfullscreen={fullscreen}\nvsync={vsync}\n\
             samples={samples}\nshadows={shadows}\nxr={xr}\ntick_rate={tick_rate}\nlanguage={language}\n"
        )
    }
    pub fn parse(s: &str) -> Self {
        fn set<T: std::str::FromStr>(o: &mut T, v: &str) {
            if let Ok(v) = v.parse() {
                *o = v
            }
        }
        let mut c = Self::default();
        for (k, v) in s.lines().filter_map(|l| l.split_once('=')) {
            match k {
                "title" => c.title = v.into(),
                "scene" => c.scene = v.into(),
                "language" => c.language = v.into(),
                "width" => set(&mut c.width, v),
                "height" => set(&mut c.height, v),
                "fullscreen" => set(&mut c.fullscreen, v),
                "vsync" => set(&mut c.vsync, v),
                "samples" => set(&mut c.samples, v),
                "shadows" => set(&mut c.shadows, v),
                "xr" => set(&mut c.xr, v),
                "tick_rate" => set(&mut c.tick_rate, v),
                _ => {}
            }
        }
        c
    }
}

/// Reads assets from a folder. Paths leaving the folder are refused.
pub fn folder_assets(root: PathBuf) -> AssetSource {
    AssetSource(std::sync::Arc::new(move |p| {
        let safe = Path::new(p).components().all(|c| matches!(c, Part::Normal(_)));
        match safe {
            true if p.ends_with('/') || p.is_empty() => Some(list(&root.join(p), "").into_bytes()),
            true => std::fs::read(root.join(p)).ok(),
            false => None,
        }
    }))
}

fn list(dir: &Path, prefix: &str) -> String {
    let mut all: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().collect();
    all.sort_by_key(|f| f.file_name());
    all.iter()
        .map(|f| {
            let n = format!("{prefix}{}", f.file_name().to_string_lossy());
            if f.path().is_dir() { list(&f.path(), &(n + "/")) } else { n + "\n" }
        })
        .collect()
}

/// An app with all the engine systems this build includes.
pub fn new_app() -> App {
    let mut app = App::new();
    // First, so that what arrives is there for everything else in the frame.
    #[cfg(feature = "net")]
    dumb_net::install(&mut app);
    app.schedule.add_always(Stage::PreUpdate, "placed scenes", instantiate_scenes);
    app.add_system(Stage::Update, "sprite animation", animate_sprites);
    app.add_system(Stage::PreUpdate, "xr hands", follow_hands);
    app.add_system(Stage::PreUpdate, "xr grab", grab);
    #[cfg(any(feature = "physics3d", feature = "physics2d"))]
    {
        dumb_physics::install(&mut app);
        let load = |w: &World, p: &str| dumb_render::MeshData::load(w, p).ok().map(|m| (m.positions(), m.indices));
        app.world.insert_resource(dumb_physics::CollisionMeshes(Box::new(load)));
    }
    #[cfg(feature = "circuits")]
    dumb_circuits::install(&mut app);
    app
}

/// The language the operating system is set to, such as `nl-NL`.
pub fn system_language() -> String {
    sys_locale::get_locale().unwrap_or_default()
}

/// Drops simulation state that is derived from components, when play mode starts or stops.
pub fn reset_simulation(w: &mut World) {
    #[cfg(feature = "net")]
    dumb_net::reset(w);
    #[cfg(any(feature = "physics3d", feature = "physics2d"))]
    dumb_physics::reset(w);
    #[cfg(feature = "circuits")]
    dumb_circuits::reset(w);
    let fixed_dt = w.time().fixed_dt;
    w.insert_resource(Time { fixed_dt, ..Default::default() });
    w.insert_resource(Collisions::default());
    w.insert_resource(PhysicsCommands::default());
}

/// Loads a scene file into the world, logging problems.
pub fn load_scene_file(w: &mut World, path: &str) -> bool {
    let r = w.read_asset(path).and_then(|b| String::from_utf8(b).ok()).ok_or("cannot read file".to_string()).and_then(|t| load_scene(w, &t));
    match r {
        Ok((_, warnings)) => {
            *w.resource_or_default::<CurrentScene>() = CurrentScene { path: path.into(), next: None };
            warnings.into_iter().for_each(|m| w.log(Level::Warn, format!("{path}: {m}")));
            true
        }
        Err(e) => {
            w.log(Level::Error, format!("{path}: {e}"));
            false
        }
    }
}
