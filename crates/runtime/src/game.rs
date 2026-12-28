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
    app.world.insert_resource(ModelBones(|w, path| dumb_render::MeshData::load(w, path).map(|m| m.bones)));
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

#[cfg(all(test, feature = "physics3d"))]
mod tests {
    use super::*;

    behavior! {
        struct Step { height: f32 = 1.0 }
        impl Step {
            fn body() { Cuboid(4.0, self.height, 4.0).anchor(0.0, -1.0, 0.0) }
        }
    }

    behavior! {
        struct Arm { length: f32 = 1.0 }
        impl Arm {
            fn start() { self.world.add_joints(self.entity) }
            fn body() {
                Bone("Upper") {
                    Tube([Vec3::ZERO, Vec3::X * self.length * 2.0], 0.1, 0.1).skin(0.1)
                    Bone("Lower") { }.offset(self.length, 0.0, 0.0)
                }
                .offset(0.0, 1.0, 0.0)
            }
        }
    }

    #[test]
    fn joints_are_made_once() {
        let mut app = new_app();
        app.add_behavior::<Arm>();
        let arm = app.world.spawn((Transform::default(), Arm::default()));
        app.update(0.01, true);
        app.update(0.01, true);
        let w = &mut app.world;
        let (upper, lower) = (w.joint(arm, "Upper").unwrap(), w.joint(arm, "Lower").unwrap());
        assert_eq!((w.get::<Parent>(upper).unwrap().entity, w.get::<Parent>(lower).unwrap().entity), (arm, upper));
        assert_eq!(w.get::<GlobalTransform>(lower).unwrap().t, vec3(1.0, 1.0, 0.0));
        // Only what is missing comes back.
        w.despawn(lower);
        assert_eq!(add_joints(w, arm), Ok(1));
        assert_eq!(add_joints(w, arm), Ok(0));
        assert_eq!(w.joint(arm, "Upper"), Some(upper));
        let plain = w.spawn(Transform::default());
        assert!(add_joints(w, plain).is_err());
        assert_eq!(w.resource::<Log>().unwrap().lines, []);
    }

    #[test]
    fn models_are_solid() {
        let mut app = new_app();
        app.add_behavior::<Step>();
        let step = app.world.spawn((Transform::default(), Step::default(), Collider { shape: Shape::Mesh, ..Default::default() }));
        let ball = app.world.spawn((Transform::at(0.3, 3.0, 0.2), Collider { shape: Shape::Sphere, ..Default::default() }, RigidBody::default()));
        let mut rests = |height: f32| {
            app.world.insert(step, Step { height });
            app.world.insert(ball, Transform::at(0.3, height + 0.8, 0.2));
            (0..120).for_each(|_| app.update(1.0 / 60.0, true));
            let y = app.world.get::<Transform>(ball).unwrap().position.y;
            assert!((y - height - 0.5).abs() < 0.05, "at {y} on {height}");
        };
        rests(1.0);
        rests(2.0);
        assert_eq!(app.world.resource::<Log>().unwrap().lines, []);
    }
}
