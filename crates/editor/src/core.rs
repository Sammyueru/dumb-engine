//! The editor without any user interface: the open project and scene, undo, play mode, builds and hot
//! reload. The desktop window, the headset and the tests all drive this.

use crate::tr::*;
use dumb_engine::*;
use dumb_export::{ExportResult, Presets, Project};
use dumb_runtime::{folder_assets, load_module, new_app, reset_simulation};
use notify::Watcher;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Edit,
    Play,
    Pause,
}

struct Step {
    label: String,
    world: Snapshot,
    /// What the scenes placed in this one looked like then.
    texts: SceneTexts,
    selection: Vec<Entity>,
}

enum Msg {
    Built { module: u32, result: Result<PathBuf, String>, time: Duration },
    Files(Vec<PathBuf>),
    Progress(String),
    Exported(Result<ExportResult, String>),
}

/// Called from other threads when there is something for [`Editor::poll`].
pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Build {
    running: bool,
    /// Sources changed while building.
    again: bool,
    pub last: Option<Result<Duration, String>>,
}

pub struct Editor {
    pub project: Project,
    pub app: App,
    /// Path of the open scene inside `assets/`.
    pub scene: String,
    pub selection: Vec<Entity>,
    pub mode: Mode,
    pub dirty: bool,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Consecutive changes with the same key become one undo step.
    merge: Option<u64>,
    before_play: Option<(Step, String)>,
    /// Placed scenes as their files have them, to tell what was changed here.
    baselines: Baselines,
    builds: [Build; 2],
    pub exporting: Option<String>,
    pub export_log: Vec<String>,
    pub presets: Result<Presets, String>,
    /// Every changed asset, for each renderer to follow at its own pace.
    pub asset_log: Vec<String>,
    /// Bumped when files appear or disappear.
    pub files_version: u32,
    /// Files changed on disk, for open documents to reload.
    pub changed_files: Vec<PathBuf>,
    /// A project file the interface should open.
    pub open_next: Option<String>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    wake: Wake,
    _watcher: Option<notify::RecommendedWatcher>,
    last_saved: Option<(PathBuf, String)>,
    /// Whether game code was loaded, so that components still unknown are worth a warning.
    pub code_loaded: bool,
    /// Whether things may run in the background.
    pub live: bool,
}

const MODULE_NAMES: [&str; 2] = ["Rust", "Swift"];
const MAX_UNDO: usize = 200;

impl Editor {
    /// Opens a project. With `live` false there is no file watching and no background building, for
    /// screenshots and tests.
    pub fn open(root: &Path, wake: Wake, live: bool) -> Result<Editor, String> {
        let project = Project::open(root)?;
        let mut app = new_app();
        app.world.insert_resource(ReportsUnknown);
        app.world.insert_resource(folder_assets(project.assets()));
        let (tx, rx) = channel();
        let watcher = if live {
            match watch(&project, tx.clone(), wake.clone()) {
                Ok(w) => Some(w),
                Err(e) => {
                    app.world.log(Level::Warn, tf("Files are not watched, so changes need a restart: {error}", &[("error", &e)]));
                    None
                }
            }
        } else {
            None
        };
        let mut ed = Editor {
            scene: project.manifest.main_scene.clone(),
            presets: Presets::load(&project.root),
            project,
            app,
            selection: vec![],
            mode: Mode::Edit,
            dirty: false,
            undo: vec![],
            redo: vec![],
            merge: None,
            before_play: None,
            baselines: Baselines::default(),
            builds: Default::default(),
            exporting: None,
            export_log: vec![],
            asset_log: vec![],
            files_version: 0,
            changed_files: vec![],
            open_next: None,
            tx,
            rx,
            wake,
            _watcher: watcher,
            last_saved: None,
            code_loaded: false,
            live,
        };
        ed.code_loaded = !ed.project.has_rust() && ed.project.swift_sources().is_empty();
        // Components of game code are unknown until the first build is done. They are kept as text until
        // then, so the scene shows right away.
        ed.load_languages();
        ed.load_scene(&ed.scene.clone());
        if live {
            ed.build(0);
            ed.build(1);
        }
        Ok(ed)
    }

    // ---- scenes --------------------------------------------------------------------------------

    pub fn load_scene(&mut self, path: &str) {
        self.stop();
        self.app.world.clear();
        self.app.world.insert_resource(UnknownComponents::default());
        (self.scene, self.dirty, self.merge) = (path.to_string(), false, None);
        self.undo.clear();
        self.redo.clear();
        self.selection.clear();
        self.app.world.insert_resource(SceneTexts::default());
        self.baselines = Baselines::default();
        let text = std::fs::read_to_string(self.project.assets().join(path)).map_err(|e| e.to_string());
        match text.and_then(|t| load_scene(&mut self.app.world, &t)) {
            // Unknown components are reported below, once it is clear that they stay unknown.
            Ok((_, w)) => w.iter().filter(|w| !w.contains("unknown component")).for_each(|m| self.log(Level::Warn, &format!("{path}: {m}"))),
            Err(e) => self.log(Level::Error, &format!("{path}: {e}")),
        }
        self.app.update(0.0, false);
        self.report_unknown();
        assign_scene_ids(&mut self.app.world);
    }

    fn report_unknown(&mut self) {
        let Some(u) = self.app.world.resource::<UnknownComponents>().filter(|_| self.code_loaded) else { return };
        let mut names: Vec<String> = vec![];
        for l in u.0.values().flatten() {
            let t = tokens(l);
            let Some(n) = t.iter().find(|t| !t.starts_with('%')).map(|n| n.trim_start_matches('-')) else { continue };
            if !n.is_empty() && self.app.world.id_by_name(n).is_none() && !names.iter().any(|o| o == n) {
                names.push(n.into());
            }
        }
        if !names.is_empty() {
            names.sort();
            let m = tf("Unknown components, kept as they are: {names}", &[("names", &names.join(", "))]);
            self.log(Level::Warn, &m);
        }
    }

    pub fn save_scene(&mut self) -> Result<(), String> {
        if self.mode != Mode::Edit {
            return Err(t("Stop the game before saving").into());
        }
        let text = save_scene(&self.app.world, None);
        let file = self.project.assets().join(&self.scene);
        if let Err(e) = write_file(&file, &text) {
            self.log(Level::Error, &e);
            return Err(e);
        }
        self.last_saved = Some((file, text));
        self.dirty = false;
        Ok(())
    }

    /// Saves also while the game runs, as the scene was before that. For when the system may end the program.
    pub fn save_now(&mut self) -> Result<(), String> {
        let Some((_, text)) = &self.before_play else { return self.save_scene() };
        let file = self.project.assets().join(&self.scene);
        write_file(&file, text)?;
        self.last_saved = Some((file, text.clone()));
        self.dirty = false;
        Ok(())
    }

    pub fn log(&mut self, l: Level, m: &str) {
        self.app.world.log(l, m)
    }

    // ---- undo ----------------------------------------------------------------------------------

    fn now(&mut self, label: &str) -> Step {
        let texts = self.app.world.resource_or_default::<SceneTexts>().clone();
        Step { label: label.into(), world: self.app.world.snapshot(), texts, selection: self.selection.clone() }
    }
    /// False if the step is of no use any more, because game code changed a component since.
    fn restore(&mut self, s: Step) -> bool {
        if !self.app.world.restore(&s.world) {
            return false;
        }
        self.selection = s.selection;
        let texts = self.app.world.resource_or_default::<SceneTexts>().clone();
        if !Arc::ptr_eq(&texts.0, &s.texts.0) && texts.0 != s.texts.0 {
            // A placed scene was edited in between. Bring the restored state up to date.
            self.app.world.insert_resource(s.texts);
            refresh_instances(&mut self.app.world, texts);
        }
        true
    }

    /// Changes the scene as one undoable step. Steps with the same `key` merge until
    /// [`Editor::end_merge`], so dragging a slider is one step.
    pub fn change<R>(&mut self, label: &str, key: Option<u64>, f: impl FnOnce(&mut Editor) -> R) -> R {
        if self.mode == Mode::Edit {
            if key.is_none() || self.merge != key {
                if self.undo.len() == MAX_UNDO {
                    self.undo.remove(0);
                }
                let s = self.now(label);
                self.undo.push(s);
            }
            self.merge = key;
            self.redo.clear();
            self.dirty = true;
            let r = f(self);
            assign_scene_ids(&mut self.app.world);
            return r;
        }
        f(self)
    }

    pub fn end_merge(&mut self) {
        self.merge = None;
    }

    pub fn undo(&mut self) {
        self.step(true)
    }
    pub fn redo(&mut self) {
        self.step(false)
    }
    fn step(&mut self, back: bool) {
        if self.mode != Mode::Edit {
            return;
        }
        let Some(s) = (if back { &mut self.undo } else { &mut self.redo }).pop() else { return };
        let now = self.now(&s.label);
        if self.restore(s) {
            (if back { &mut self.redo } else { &mut self.undo }).push(now);
        } else {
            self.undo.clear();
            self.redo.clear();
            self.log(Level::Warn, t("Undo history was reset because a component's fields changed"));
        }
        self.dirty = true;
        self.merge = None;
    }
    /// Labels of what undo and redo would do, newest last.
    pub fn history(&self) -> (Vec<&str>, Vec<&str>) {
        (self.undo.iter().map(|s| s.label.as_str()).collect(), self.redo.iter().map(|s| s.label.as_str()).collect())
    }

    // ---- entities ------------------------------------------------------------------------------

    pub fn select(&mut self, e: Option<Entity>, add: bool) {
        match e {
            Some(e) if add => match self.selection.iter().position(|s| *s == e) {
                Some(i) => drop(self.selection.remove(i)),
                None => self.selection.push(e),
            },
            _ => self.selection = e.into_iter().collect(),
        }
    }

    /// The selected entities without those whose parent is selected too, so that moving or copying
    /// does not apply twice.
    pub fn top_selection(&self) -> Vec<Entity> {
        let w = &self.app.world;
        let inside = |mut e: Entity| {
            while let Some(p) = w.get::<Parent>(e) {
                e = p.entity;
                if self.selection.contains(&e) {
                    return true;
                }
            }
            false
        };
        self.selection.iter().copied().filter(|e| w.contains(*e) && !inside(*e)).collect()
    }

    pub fn spawn(&mut self, name: &str, parent: Option<Entity>, at: Vec3, f: impl FnOnce(&mut World, Entity)) -> Entity {
        self.change(&tf("Add {what}", &[("what", &name)]), None, |ed| {
            let w = &mut ed.app.world;
            let value = w.intern(name);
            let e = w.spawn((Name { value }, Transform { position: at, ..Default::default() }));
            if let Some(entity) = parent {
                w.insert(e, Parent { entity });
            }
            f(w, e);
            if w.has::<UiBox>(e) {
                w.remove::<Transform>(e); // the layout decides where it is
            }
            ed.selection = vec![e];
            e
        })
    }

    /// Adds a component to what is selected, and those it requires.
    pub fn add_component(&mut self, name: &str) {
        let Some(id) = self.app.world.id_by_name(name) else { return };
        self.change(&tf("Add {what}", &[("what", &name)]), None, |ed| {
            for &e in &ed.selection {
                let w = &mut ed.app.world;
                let new = !w.has_id(e, id);
                add_component(w, e, id);
                // Half a metre is a good size in the world, and nothing on a canvas.
                if new && w.has::<UiBox>(e) && let Some(t) = w.get_mut::<Text>(e).filter(|_| name == "Text") {
                    t.size = UI_TEXT;
                }
            }
        });
    }

    pub fn delete_selection(&mut self) {
        let all = self.top_selection();
        if !all.is_empty() {
            self.change(t("Delete"), None, |ed| {
                all.iter().for_each(|e| ed.app.world.despawn_tree(*e));
                ed.selection.clear();
            });
        }
    }

    /// The entities and everything below them, for copying.
    fn tree(&self, roots: &[Entity]) -> Vec<Entity> {
        let mut out = roots.to_vec();
        let mut i = 0;
        while i < out.len() {
            out.extend(self.app.world.children(out[i]));
            i += 1;
        }
        out
    }

    /// The selection as scene text, which is also what goes on the clipboard.
    pub fn copy(&self) -> String {
        save_scene(&self.app.world, Some(&self.tree(&self.top_selection())))
    }

    pub fn paste(&mut self, text: &str) -> bool {
        if !text.starts_with("dumbscene") {
            return false;
        }
        self.change(t("Paste"), None, |ed| match load_scene(&mut ed.app.world, text) {
            Ok((es, _)) => {
                ed.selection = es.into_iter().filter(|e| !ed.app.world.get::<Parent>(*e).is_some_and(|p| ed.app.world.contains(p.entity))).collect();
                true
            }
            Err(e) => {
                ed.log(Level::Error, &e);
                false
            }
        })
    }

    pub fn duplicate(&mut self) {
        let roots = self.top_selection();
        let parents: Vec<Option<Parent>> = roots.iter().map(|e| self.app.world.get::<Parent>(*e).copied()).collect();
        let text = self.copy();
        self.change(t("Duplicate"), None, |ed| {
            if let Ok((es, _)) = load_scene(&mut ed.app.world, &text) {
                // Roots come first, in order. Their parents are outside of the copied text.
                ed.selection = es[..roots.len().min(es.len())].to_vec();
                for (e, p) in ed.selection.clone().into_iter().zip(parents) {
                    if let Some(p) = p {
                        ed.app.world.insert(e, p);
                    }
                }
            }
        });
    }

    /// Moves an entity below another (or to the top level), staying where it is in the world.
    pub fn reparent(&mut self, e: Entity, to: Option<Entity>) {
        let mut up = to;
        while let Some(p) = up {
            if p == e {
                return; // would make a loop
            }
            up = self.app.world.get::<Parent>(p).map(|p| p.entity).filter(|p| self.app.world.contains(*p));
        }
        self.change(t("Move in hierarchy"), None, |ed| {
            let w = &mut ed.app.world;
            let a = world_affine(w, e);
            match to {
                Some(entity) => drop(w.insert(e, Parent { entity })),
                None => drop(w.remove::<Parent>(e)),
            }
            if w.has::<Transform>(e) {
                set_world_affine(w, e, a);
            }
        });
    }

    // ---- scenes in scenes ----------------------------------------------------------------------

    /// A path in `assets/scenes/` that is not taken.
    fn free_scene_path(&self, name: &str) -> String {
        let name: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
        let name = if name.is_empty() { "scene" } else { &name };
        let paths = (1..).map(|i| if i == 1 { format!("scenes/{name}.scene") } else { format!("scenes/{name}_{i}.scene") });
        paths.into_iter().find(|p| !self.project.assets().join(p).exists()).unwrap()
    }

    /// Saves an entity and everything below it as a scene of its own, and puts that scene in its place.
    pub fn save_branch(&mut self, e: Entity) -> Result<String, String> {
        let path = self.free_scene_path(self.app.world.name(e));
        let (place, parent) = (self.app.world.get::<Transform>(e).copied(), self.app.world.get::<Parent>(e).copied());
        let tree = self.tree(&[e]);
        let before = self.app.world.snapshot();
        // The new scene's root sits at the origin; the instance has the position.
        self.app.world.remove::<Parent>(e);
        if let Some(t) = self.app.world.get_mut::<Transform>(e) {
            *t = Transform::default();
        }
        // The same goes for boxes, which fill the one that the instance has.
        let ui = self.app.world.get::<UiBox>(e).copied();
        if ui.is_some() {
            self.app.world.insert(e, UiBox { x: UiAlign::Fill, y: UiAlign::Fill, ..Default::default() });
        }
        let text = save_scene(&self.app.world, Some(&tree));
        self.app.world.restore(&before);
        write_file(&self.project.assets().join(&path), &text)?;
        let label = self.app.world.name(e).to_string();
        self.change(t("Save branch as scene"), None, |ed| {
            let w = &mut ed.app.world;
            w.despawn_tree(e);
            let (value, scene) = (w.intern(&label), w.asset(&path));
            let n = w.spawn((Name { value }, place.unwrap_or_default(), SceneInstance { scene }));
            if let Some(p) = parent {
                w.insert(n, p);
            }
            if let Some(b) = ui {
                w.insert(n, b);
                w.remove::<Transform>(n);
            }
            instantiate_scenes(w);
            ed.selection = vec![n];
        });
        self.files_version += 1;
        Ok(path)
    }

    /// Places a scene in the open one. Fails if that would never end.
    pub fn place_scene(&mut self, path: &str, parent: Option<Entity>, at: Vec3) -> Option<Entity> {
        if !self.may_place(path) {
            return None;
        }
        let name = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".scene").to_string();
        Some(self.spawn(&name, parent, at, |w, e| {
            let scene = w.asset(path);
            w.insert(e, SceneInstance { scene });
            if parent.is_some_and(|p| w.has::<UiPlace>(p)) {
                w.insert(e, UiBox { x: UiAlign::Fill, y: UiAlign::Fill, ..Default::default() });
            }
            instantiate_scenes(w);
        }))
    }
    pub fn may_place(&mut self, path: &str) -> bool {
        let open = self.scene.clone();
        let ends = !scene_contains(&mut self.app.world, path, &open);
        if !ends {
            self.log(Level::Error, &tf("{file} cannot be placed here: it contains this scene", &[("file", &path)]));
        }
        ends
    }

    pub fn make_local(&mut self, e: Entity) {
        self.change(t("Make local"), None, |ed| make_local(&mut ed.app.world, e));
    }

    /// Moves a file to another folder, and everything that uses it follows. Paths are relative to `assets/`.
    /// Returns the new one.
    pub fn move_file(&mut self, from: &str, folder: &str) -> Result<String, String> {
        let name = from.rsplit('/').next().unwrap_or(from);
        let to = if folder.is_empty() { name.to_string() } else { format!("{folder}/{name}") };
        self.relocate(from, &to)?;
        Ok(to)
    }

    /// Gives a file or folder of the project another name in the same place. Files keep their ending, which
    /// says what they are. Returns the old and the new path in the project, those of folders with a slash
    /// at the end.
    pub fn rename_file(&mut self, path: &str, name: &str) -> Result<(String, String), String> {
        let name = name.trim();
        let folder = self.project.root.join(path).is_dir();
        let (dir, old) = path.rsplit_once('/').map_or(("", path), |(d, n)| (d, n));
        let mut name = name.to_string();
        if let Some(end) = old.rfind('.').filter(|i| *i > 0 && !folder).map(|i| &old[i..])
            && !name.is_empty()
            && !name.ends_with(end)
        {
            name += end;
        }
        // What Windows does not allow would make trouble for others who work on the project.
        let bad = |c: char| c.is_control() || r#"/\<>:"|?*"#.contains(c);
        if name.is_empty() || name.starts_with('.') || name.ends_with('.') || name.contains(bad) {
            return Err(tf("{name} cannot be the name of a file", &[("name", &quote(&name))]));
        }
        if is_fixed(path) {
            return Err(tf("{file} has to stay where it is", &[("file", &path)]));
        }
        let to = if dir.is_empty() { name } else { format!("{dir}/{name}") };
        let end = if folder { "/" } else { "" };
        let paths = (format!("{path}{end}"), format!("{to}{end}"));
        match (paths.0.strip_prefix("assets/"), paths.1.strip_prefix("assets/")) {
            (Some(a), Some(b)) => self.relocate(a, b)?,
            _ if to == path => {}
            _ => {
                self.move_on_disk(path, &to)?;
                self.files_version += 1;
                if to.ends_with(".rs") {
                    self.log(Level::Info, &how_to_use(&self.project.root, &to));
                }
            }
        }
        Ok(paths)
    }

    /// Never overwrites anything. Paths are in the project.
    fn move_on_disk(&self, from: &str, to: &str) -> Result<(), String> {
        if self.mode != Mode::Edit {
            return Err(t("Stop the game before moving files").into());
        }
        let (a, b) = (self.project.root.join(from), self.project.root.join(to));
        // Where case does not matter, a file is in the way of itself when only that changes.
        if b.exists() && b.canonicalize().ok() != a.canonicalize().ok() {
            return Err(tf("{file} already exists", &[("file", &to.trim_start_matches("assets/"))]));
        }
        std::fs::rename(a, b).map_err(|e| format!("{from}: {e}"))
    }

    /// The files that name assets and that the editor may change, as paths in the project.
    fn asset_users(&self) -> Vec<String> {
        let files = dumb_export::walk(&self.project.assets()).into_iter().filter(|f| [".scene", ".circuit", ".shader"].iter().any(|e| f.ends_with(e)));
        files.map(|f| format!("assets/{f}")).chain(["project.toml", "export.toml"].map(String::from)).collect()
    }
    /// Code is not ours to change.
    fn code_files(&self) -> Vec<String> {
        ["code/src", "swift"].iter().flat_map(|d| dumb_export::walk(&self.project.root.join(d)).into_iter().map(move |f| format!("{d}/{f}"))).collect()
    }
    /// Those of `files` that mention an asset, or one in a folder if the path ends with a slash.
    fn mentions(&self, files: Vec<String>, asset: &str) -> Vec<String> {
        let texts = [open_quote(asset), open_quote(&format!("assets/{asset}"))];
        files.into_iter().filter(|f| std::fs::read_to_string(self.project.root.join(f)).is_ok_and(|s| texts.iter().any(|t| s.contains(t)))).collect()
    }
    /// The files that use a file or folder of the project, apart from those in it.
    pub fn used_by(&self, path: &str) -> Vec<String> {
        let folder = self.project.root.join(path).is_dir();
        let Some(asset) = path.strip_prefix("assets/").map(|a| if folder { format!("{a}/") } else { a.into() }) else { return vec![] };
        let all = self.asset_users().into_iter().chain(self.code_files()).filter(|f| !is_in(f, path)).collect();
        self.mentions(all, &asset)
    }

    /// Moves a file, or a folder if both paths end with a slash, and lets everything that uses it follow:
    /// the open scene and its undo steps, and the other files. Paths are relative to `assets/`.
    fn relocate(&mut self, from: &str, to: &str) -> Result<(), String> {
        if to == from {
            return Ok(());
        }
        let (root, assets) = (self.project.root.clone(), self.project.assets());
        let files = dumb_export::walk(&assets);
        // glTF files name their pictures and data relative to themselves.
        let uris = |text: &str| text.split("\"uri\"").skip(1).map(|s| s.trim_start_matches(|c: char| c == ':' || c.is_whitespace()).to_string()).collect::<Vec<_>>();
        let dir = |p: &str| p.rsplit_once('/').map_or(String::new(), |p| p.0.into());
        let (folder, name) = (from.ends_with('/'), from.trim_end_matches('/').rsplit('/').next().unwrap_or(from));
        for f in files.iter().filter(|f| f.ends_with(".gltf")) {
            let text = std::fs::read_to_string(assets.join(f)).unwrap_or_default();
            let breaks = match (folder, moved(f, from, to).is_some()) {
                (false, true) => dir(from) != dir(to) && uris(&text).iter().any(|u| !u.starts_with("\"data:")),
                (false, false) => text.contains(&format!("{name}\"")),
                (true, true) => uris(&text).iter().any(|u| u.contains("../") && !u.starts_with("\"data:")),
                (true, false) => uris(&text).iter().any(|u| u.contains(&format!("{name}/")) && !u.starts_with("\"data:")),
            };
            if breaks {
                return Err(tf("{file} cannot be moved alone: a glTF model and its files belong together", &[("file", &from)]));
            }
        }
        self.move_on_disk(&format!("assets/{}", from.trim_end_matches('/')), &format!("assets/{}", to.trim_end_matches('/')))?;

        for f in self.asset_users() {
            let f = root.join(f);
            let Ok(old) = std::fs::read_to_string(&f) else { continue };
            let new = follow(&old, from, to);
            if new != old
                && let Err(e) = write_file(&f, &new)
            {
                self.log(Level::Error, &e);
            }
        }
        match Project::open(&root) {
            Ok(p) => self.project = p,
            Err(e) => self.log(Level::Error, &e),
        }
        self.presets = Presets::load(&root);
        for file in self.mentions(self.code_files(), from) {
            self.log(Level::Warn, &tf("{file} still mentions {path}", &[("file", &file), ("path", &from)]));
        }

        // What is open. Snapshots refer to the same strings.
        let w = &mut self.app.world;
        for f in &files {
            if let Some(new) = moved(f, from, to) {
                w.rename_str(f, &new);
            }
        }
        for l in w.resource_or_default::<UnknownComponents>().0.values_mut().flatten() {
            *l = follow(l, from, to);
        }
        // Most undo steps share their texts, and should still do so afterwards.
        let mut last: Option<(SceneTexts, SceneTexts)> = None;
        let steps = self.undo.iter_mut().chain(&mut self.redo).map(|s| &mut s.texts);
        for t in steps.chain([w.resource_or_default::<SceneTexts>()]) {
            if last.as_ref().is_none_or(|l| !Arc::ptr_eq(&l.0.0, &t.0)) {
                let new = t.0.iter().map(|(k, v)| (moved(k, from, to).unwrap_or(k.clone()), v.as_ref().map(|v| follow(v, from, to).into())));
                last = Some((t.clone(), SceneTexts(Arc::new(new.collect()))));
            }
            *t = last.as_ref().unwrap().1.clone();
        }
        self.baselines = Baselines::default();
        if let Some(new) = moved(&self.scene, from, to) {
            self.scene = new;
        }
        // The watcher should not take this for a change by someone else.
        let file = assets.join(&self.scene);
        self.last_saved = std::fs::read_to_string(&file).ok().map(|t| (file, t));
        if from.starts_with("lang/") || to.starts_with("lang/") {
            self.load_languages();
        }
        self.files_version += 1;
        Ok(())
    }

    /// Copies a file of the project to a new one beside it. Returns its path.
    pub fn duplicate_file(&mut self, path: &str) -> Result<String, String> {
        let root = &self.project.root;
        let to = free_path(root, path);
        std::fs::copy(root.join(path), root.join(&to)).map_err(|e| format!("{path}: {e}"))?;
        self.files_version += 1;
        Ok(to)
    }

    /// Takes a file or folder out of the project. Undo cannot bring files back, so it is kept in
    /// `.dumb/trash`.
    pub fn delete_file(&mut self, path: &str) -> Result<(), String> {
        if is_fixed(path) {
            return Err(tf("{file} has to stay where it is", &[("file", &path)]));
        }
        if [&self.scene, &self.project.manifest.main_scene].iter().any(|s| is_in(&format!("assets/{s}"), path)) {
            return Err(tf("{file} is needed: it is the open scene, or the one that the game starts with", &[("file", &path)]));
        }
        let to = free_path(&self.project.root, &format!("{TRASH}/{path}"));
        let dir = self.project.root.join(&to);
        std::fs::create_dir_all(dir.parent().unwrap()).map_err(|e| format!("{to}: {e}"))?;
        self.move_on_disk(path, &to)?;
        self.files_version += 1;
        Ok(())
    }

    /// Makes an empty folder in another one. Returns its path.
    pub fn new_folder(&mut self, inside: &str) -> Result<String, String> {
        let path = free_path(&self.project.root, &format!("{inside}/folder"));
        std::fs::create_dir(self.project.root.join(&path)).map_err(|e| format!("{path}: {e}"))?;
        self.files_version += 1;
        Ok(path)
    }

    /// Writes a new scene that starts out as another one, and follows its changes.
    pub fn inherit_scene(&mut self, base: &str) -> Result<String, String> {
        let name = base.rsplit('/').next().unwrap_or(base).trim_end_matches(".scene");
        let path = self.free_scene_path(name);
        let text = format!("dumbscene 1\n@1\nName value={}\nTransform\nSceneInstance scene={}\n", quote(name), quote(base));
        write_file(&self.project.assets().join(&path), &text)?;
        self.files_version += 1;
        Ok(path)
    }

    /// For components in placed scenes: the names of the fields that were changed here, or nothing if
    /// the scene does not have the component at all.
    pub fn overridden(&mut self, e: Entity, c: u16) -> Option<Vec<&'static str>> {
        let w = &self.app.world;
        let scene = w.get::<SceneLoaded>(instance_of(w, e)?.0)?.scene;
        overridden(w, self.baselines.get(w, scene)?, e, c)
    }
    /// Takes back what was changed here about a component in a placed scene.
    pub fn revert(&mut self, e: Entity, c: u16) {
        self.change(t("Revert"), None, |ed| {
            let w = &ed.app.world;
            let Some(scene) = instance_of(w, e).and_then(|(i, _)| w.get::<SceneLoaded>(i)).map(|l| l.scene) else { return };
            if let Some(b) = ed.baselines.get(&ed.app.world, scene) {
                revert(&mut ed.app.world, b, e, c);
            }
        });
    }

    // ---- play mode -----------------------------------------------------------------------------

    pub fn play(&mut self) {
        match self.mode {
            Mode::Edit => {
                let text = save_scene(&self.app.world, None);
                self.before_play = Some((self.now(""), text));
                reset_simulation(&mut self.app.world);
                self.app.world.insert_resource(CurrentScene { path: self.scene.clone(), next: None });
                self.app.update(0.0, false);
                self.app.schedule.run(Stage::Start, &mut self.app.world, true);
                self.mode = Mode::Play;
            }
            Mode::Pause => self.mode = Mode::Play,
            Mode::Play => self.mode = Mode::Pause,
        }
    }

    /// Ends play mode and puts everything back to how it was.
    pub fn stop(&mut self) {
        let Some((before, text)) = self.before_play.take() else { return };
        self.mode = Mode::Edit;
        if !self.restore(before) {
            // A reload during play changed a layout. The scene text still works.
            self.app.world.clear();
            if let Err(e) = load_scene(&mut self.app.world, &text) {
                self.log(Level::Error, &e);
            }
            instantiate_scenes(&mut self.app.world);
            self.selection.clear();
        }
        reset_simulation(&mut self.app.world);
        let input = self.app.world.resource_or_default::<Input>();
        input.release_all();
        // While editing, canvases have their own size and not that of the game's view.
        input.viewport = Vec2::ZERO;
        self.app.update(0.0, false);
    }

    /// Advances the game, or in edit mode just derived data such as world transforms.
    pub fn update(&mut self, dt: f32) {
        self.app.update(if self.mode == Mode::Play { dt } else { 0.0 }, self.mode == Mode::Play);
        let w = &self.app.world;
        self.selection.retain(|e| w.contains(*e));
    }

    // ---- builds, files and exports -------------------------------------------------------------

    /// For other threads that have something to show.
    pub fn wake(&self) -> Wake {
        self.wake.clone()
    }

    fn build(&mut self, i: usize) {
        let present = if i == 0 { self.project.has_rust() } else { !self.project.swift_sources().is_empty() };
        if !present {
            return;
        }
        if self.builds[i].running {
            self.builds[i].again = true;
            return;
        }
        if !dumb_export::CAN_BUILD {
            return self.use_prebuilt(i as u32 + 1);
        }
        self.builds[i].running = true;
        let (p, tx, wake) = (self.project.clone(), self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let t = Instant::now();
            let result = if i == 0 { dumb_export::build_rust(&p) } else { dumb_export::build_swift(&p) };
            let _ = tx.send(Msg::Built { module: i as u32 + 1, result, time: t.elapsed() });
            wake();
        });
    }

    /// Where there is no compiler, the code comes with the project. What it does not know yet waits for a computer.
    fn use_prebuilt(&mut self, module: u32) {
        if module == dumb_export::SWIFT_MODULE {
            self.log(Level::Warn, t("Swift code does not run on this device."));
            return if !self.project.has_rust() { self.report_unknown() };
        }
        let lib = dumb_export::prebuilt(&self.project);
        let current = lib.as_ref().is_some_and(|l| l.1);
        if !current {
            self.log(Level::Warn, t(if lib.is_some() { k("The code was changed since it was compiled. That needs a computer, so the game runs as it was before.") } else { k("The code of this project was not compiled for this device. That needs a computer.") }));
        }
        // The old one is loaded already if this is about a change.
        if let Some((lib, _)) = lib.filter(|_| current || !self.code_loaded)
            && let Err(e) = load_module(&mut self.app, module, &lib)
        {
            self.log(Level::Error, &e);
        }
        self.code_loaded = true;
        self.report_unknown();
        self.app.update(0.0, false);
    }

    /// Builds and loads all game code now. For the command line.
    pub fn build_blocking(&mut self) -> Result<(), String> {
        if self.project.has_rust() {
            let lib = dumb_export::build_rust(&self.project)?;
            load_module(&mut self.app, dumb_export::RUST_MODULE, &lib)?;
        }
        if !self.project.swift_sources().is_empty() {
            let lib = dumb_export::build_swift(&self.project)?;
            load_module(&mut self.app, dumb_export::SWIFT_MODULE, &lib)?;
        }
        self.code_loaded = true;
        self.report_unknown();
        Ok(())
    }

    /// What is being built, for the status display.
    pub fn activity(&self) -> Option<String> {
        if let Some(p) = &self.exporting {
            return Some(tf("Exporting {preset}: {step}", &[("preset", p), ("step", &self.export_log.last().map_or("", |s| s.as_str()))]));
        }
        let b: Vec<&str> = self.builds.iter().zip(MODULE_NAMES).filter(|(b, _)| b.running).map(|(_, n)| n).collect();
        (!b.is_empty()).then(|| tf("Building {what}", &[("what", &b.join(", "))]))
    }
    /// The last result of building each language: time taken, or the compiler's output.
    pub fn build_results(&self) -> impl Iterator<Item = (&'static str, &Result<Duration, String>)> {
        self.builds.iter().zip(MODULE_NAMES).filter_map(|(b, n)| Some((n, b.last.as_ref()?)))
    }

    pub fn export(&mut self, preset: &str) {
        let r = match self.presets.as_ref().map_err(Clone::clone).and_then(|p| p.resolve(preset)) {
            Ok(r) if self.exporting.is_none() => r,
            Ok(_) => return,
            Err(e) => return self.log(Level::Error, &e),
        };
        if self.dirty {
            let _ = self.save_scene();
        }
        (self.exporting, self.export_log) = (Some(preset.into()), vec![]);
        let (p, tx, wake) = (self.project.clone(), self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let (tx2, wake2) = (std::sync::Mutex::new(tx.clone()), wake.clone());
            let say = move |s: &str| {
                let _ = tx2.lock().unwrap().send(Msg::Progress(s.into()));
                wake2();
            };
            let _ = tx.send(Msg::Exported(dumb_export::export(&p, &r, &say)));
            wake();
        });
    }

    /// Handles finished builds and changed files. Returns whether anything happened.
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        while let Ok(m) = self.rx.try_recv() {
            any = true;
            match m {
                Msg::Built { module, result, time } => {
                    let i = module as usize - 1;
                    self.builds[i].running = false;
                    if std::mem::take(&mut self.builds[i].again) {
                        self.build(i); // that result is already outdated
                        continue;
                    }
                    let r = result.and_then(|lib| load_module(&mut self.app, module, &lib));
                    if let Err(e) = &r {
                        self.log(Level::Error, e);
                    }
                    self.builds[i].last = Some(r.map(|()| time));
                    if !self.builds.iter().any(|b| b.running) {
                        self.code_loaded = true;
                        self.report_unknown();
                    }
                    self.app.update(0.0, false);
                }
                Msg::Files(files) => self.files_changed(files),
                Msg::Progress(s) => self.export_log.push(s),
                Msg::Exported(r) => {
                    self.exporting = None;
                    let (level, text) = match r {
                        Ok(r) => (
                            Level::Info,
                            format!("exported {} (program {}, assets {})", r.output.display(), bytes(r.binary_bytes), bytes(r.asset_bytes)),
                        ),
                        Err(e) => (Level::Error, e),
                    };
                    self.export_log.push(text.clone());
                    self.log(level, &text);
                }
            }
        }
        any
    }

    fn files_changed(&mut self, files: Vec<PathBuf>) {
        let (assets, root) = (self.project.assets(), self.project.root.clone());
        let files: HashSet<PathBuf> = files.into_iter().collect();
        self.files_version += 1;
        let (mut scenes, mut languages) = (false, false);
        for f in files {
            if f.starts_with(root.join("code")) {
                self.build(0);
            } else if f.starts_with(root.join("swift")) {
                self.build(1);
            } else if f == root.join("export.toml") {
                self.presets = Presets::load(&root);
            } else if f == root.join("project.toml") {
                match Project::open(&root) {
                    Ok(p) => self.project = p,
                    Err(e) => self.log(Level::Error, &e),
                }
            } else if let Ok(rel) = f.strip_prefix(&assets) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                if rel.ends_with(".circuit") {
                    dumb_circuits::reload(&mut self.app.world, &rel);
                } else if rel == self.scene {
                    let disk = std::fs::read_to_string(&f).unwrap_or_default();
                    let ours = self.last_saved.as_ref().is_some_and(|(p, t)| *p == f && *t == disk);
                    if !ours && self.dirty {
                        self.log(Level::Warn, &tf("{file} changed on disk but has unsaved changes here; saving will overwrite it", &[("file", &rel)]));
                    } else if !ours {
                        self.load_scene(&rel);
                    }
                } else if rel.ends_with(".scene") {
                    scenes = true;
                } else if rel.starts_with("lang/") {
                    languages = true;
                }
                self.asset_log.push(rel);
            }
            self.changed_files.push(f);
        }
        if scenes {
            refresh_instances(&mut self.app.world, SceneTexts::default());
            self.baselines = Baselines::default();
            self.app.update(0.0, false);
        }
        if languages {
            self.load_languages();
        }
    }

    /// The game's translations, for texts in the viewport.
    fn load_languages(&mut self) {
        let now = self.app.world.language().to_string();
        load_locales(&mut self.app.world, &now, &self.project.manifest.language);
    }
}

/// Where deleted files go, in the project.
pub const TRASH: &str = ".dumb/trash";

/// What a new Rust file needs to become part of the game.
pub fn how_to_use(root: &Path, file: &str) -> String {
    let (dir, name) = file.rsplit_once('/').unwrap_or(("", file));
    let parent = match dir {
        "code/src" => "code/src/lib.rs".into(),
        d if root.join(d).join("mod.rs").exists() => format!("{d}/mod.rs"),
        d => format!("{d}.rs"),
    };
    tf("Add `mod {name};` to {parent} to use {file}", &[("name", &name.trim_end_matches(".rs")), ("parent", &parent), ("file", &file)])
}

/// Files and folders that a project does not work without, and those that are not in it.
pub fn is_fixed(path: &str) -> bool {
    Path::new(path).is_absolute() || ["assets", "code", "code/src", "code/src/lib.rs", "code/Cargo.toml", "swift", "project.toml", "export.toml"].contains(&path)
}
/// Whether a path is `of` itself or something in that folder.
pub fn is_in(path: &str, of: &str) -> bool {
    path.strip_prefix(of).is_some_and(|r| r.is_empty() || r.starts_with('/'))
}

/// `path`, or if that is taken, with a number before the ending.
pub fn free_path(root: &Path, path: &str) -> String {
    let name = path.rfind('/').map_or(0, |i| i + 1);
    let (stem, end) = path.split_at(path[name..].rfind('.').filter(|i| *i > 0).map_or(path.len(), |i| name + i));
    let mut paths = (1..).map(|i| if i == 1 { path.to_string() } else { format!("{stem}_{i}{end}") });
    paths.find(|p| !root.join(p).exists()).unwrap()
}

/// The folders of a project with nothing in them, each with a slash at the end.
pub fn empty_folders(root: &Path) -> Vec<String> {
    fn go(root: &Path, dir: &str, out: &mut Vec<String>) {
        let mut empty = true;
        for e in std::fs::read_dir(root.join(dir)).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = format!("{dir}{name}/");
            if name.starts_with('.') || ["dist/", "code/target/"].contains(&path.as_str()) {
                continue;
            }
            empty = false;
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                go(root, &path, out);
            }
        }
        if empty && !dir.is_empty() {
            out.push(dir.into());
        }
    }
    let mut out = vec![];
    go(root, "", &mut out);
    out.sort();
    out
}

/// The new path of something that is `from`, or in it if that is a folder and ends with a slash.
pub fn moved(path: &str, from: &str, to: &str) -> Option<String> {
    path.strip_prefix(from).filter(|r| from.ends_with('/') || r.is_empty()).map(|r| format!("{to}{r}"))
}
/// In quotes, but without the last one for folders, since the paths go on.
fn open_quote(path: &str) -> String {
    let mut q = quote(path);
    if path.ends_with('/') {
        q.pop();
    }
    q
}
/// Replaces the path of an asset that has moved, wherever a text has it in quotes. For folders, both paths
/// end with a slash.
pub fn follow(text: &str, from: &str, to: &str) -> String {
    let text = text.replace(&open_quote(from), &open_quote(to));
    text.replace(&open_quote(&format!("assets/{from}")), &open_quote(&format!("assets/{to}")))
}

/// Size of new texts on a canvas.
pub const UI_TEXT: f32 = 22.0;

pub fn write_file(p: &Path, text: &str) -> Result<(), String> {
    // Write to the side first, so that a crash or a full disk cannot destroy the old version.
    let tmp = p.with_file_name(format!(".{}.tmp", p.file_name().unwrap_or_default().to_string_lossy()));
    let r = p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&tmp, text)).and_then(|()| std::fs::rename(&tmp, p));
    r.map_err(|e| format!("{}: {e}", p.display()))
}

pub fn bytes(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.0} KB", n as f64 / 1024.0),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
}

/// Watches the project's sources and assets, collecting bursts of events.
fn watch(p: &Project, tx: Sender<Msg>, wake: Wake) -> Result<notify::RecommendedWatcher, notify::Error> {
    let (raw_tx, raw) = channel::<PathBuf>();
    let mut w = notify::recommended_watcher(move |e: Result<notify::Event, _>| {
        if let Ok(e) = e
            && !e.kind.is_access()
        {
            e.paths.into_iter().for_each(|p| drop(raw_tx.send(p)));
        }
    })?;
    // Watch only what matters: build output inside the project would flood us.
    for d in ["assets", "code/src", "swift"] {
        let d = p.root.join(d);
        if d.exists() {
            w.watch(&d, notify::RecursiveMode::Recursive)?;
        }
    }
    w.watch(&p.root, notify::RecursiveMode::NonRecursive)?;
    if p.has_rust() {
        w.watch(&p.root.join("code"), notify::RecursiveMode::NonRecursive)?;
    }
    std::thread::spawn(move || {
        while let Ok(first) = raw.recv() {
            let mut files = vec![first];
            // Editors save in several steps; 30 ms of silence means they are done.
            while let Ok(f) = raw.recv_timeout(Duration::from_millis(30)) {
                files.push(f);
            }
            files.retain(|f| {
                let n = f.file_name().unwrap_or_default().to_string_lossy();
                !n.starts_with('.') && !n.ends_with('~') && n != "Cargo.lock" && n != "target" && n != "dist" && n != "code" && n != "assets" && n != "swift"
            });
            if !files.is_empty() {
                if tx.send(Msg::Files(files)).is_err() {
                    return;
                }
                wake();
            }
        }
    });
    Ok(w)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A fresh project from the template, deleted when dropped.
    pub struct Temp(pub PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    pub fn editor(name: &str, live: bool) -> (Editor, Temp) {
        let d = std::env::temp_dir().join(format!("dumb-editor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        Project::create(&d, name, false).unwrap();
        (Editor::open(&d, Arc::new(|| {}), live).unwrap(), Temp(d))
    }

    #[test]
    fn adding_a_behavior_adds_what_it_requires() {
        dumb_engine::behavior! { struct Lamp requires Light, Collider { on: bool = true } }
        let (mut ed, _t) = editor("requires", false);
        ed.app.add_behavior::<Lamp>();
        let e = ed.app.world.spawn(Light { intensity: 3.0, ..Default::default() });
        ed.selection = vec![e];
        ed.add_component("Lamp");
        let w = &ed.app.world;
        assert!(w.has::<Lamp>(e) && w.has::<Collider>(e));
        assert_eq!(w.get::<Light>(e).unwrap().intensity, 3.0, "what is there stays");
        ed.undo();
        assert!(!ed.app.world.has::<Lamp>(e) && !ed.app.world.has::<Collider>(e), "one step");
    }

    #[test]
    fn undo_redo_and_merging() {
        let (mut ed, _t) = editor("undo", false);
        let e = ed.app.world.find("Player").unwrap();
        let x = |ed: &Editor| ed.app.world.get::<Transform>(e).unwrap().position.x;
        for i in 1..=5 {
            ed.change("Move", Some(1), |ed| ed.app.world.get_mut::<Transform>(e).unwrap().position.x = i as f32);
        }
        ed.end_merge();
        ed.change("Move", Some(1), |ed| ed.app.world.get_mut::<Transform>(e).unwrap().position.x = 9.0);
        assert_eq!(ed.history().0, ["Move", "Move"]);
        ed.undo();
        assert_eq!(x(&ed), 5.0);
        ed.undo();
        assert_eq!(x(&ed), 0.0);
        ed.undo();
        ed.redo();
        ed.redo();
        assert_eq!(x(&ed), 9.0);
        ed.selection = vec![e];
        ed.delete_selection();
        assert!(!ed.app.world.contains(e));
        ed.undo();
        assert_eq!((x(&ed), ed.selection.as_slice()), (9.0, &[e][..]));
    }

    #[test]
    fn playing_leaves_no_trace() {
        let (mut ed, _t) = editor("play", false);
        let before = save_scene(&ed.app.world, None);
        ed.play();
        (0..60).for_each(|_| ed.update(1.0 / 60.0));
        assert_ne!(save_scene(&ed.app.world, None), before, "physics moved something");
        assert!(ed.save_scene().is_err());
        ed.stop();
        assert_eq!(save_scene(&ed.app.world, None), before);
        assert!(!ed.dirty);
    }

    #[test]
    fn duplicate_reparent_branch() {
        let (mut ed, t) = editor("branch", false);
        let (a, b) = (ed.app.world.find("Crate A").unwrap(), ed.app.world.find("Crate B").unwrap());
        let at = world_affine(&ed.app.world, b);
        ed.reparent(b, Some(a));
        ed.reparent(a, Some(b)); // refused: a loop
        assert!(world_affine(&ed.app.world, b).abs_diff_eq(at, 1e-4));
        assert!(!ed.app.world.has::<Parent>(a));

        ed.selection = vec![a, b];
        assert_eq!(ed.top_selection(), [a]);
        ed.duplicate();
        assert_eq!(ed.selection.len(), 1);
        assert_eq!(ed.app.world.children(ed.selection[0]).len(), 1);

        let path = ed.save_branch(a).unwrap();
        assert!(t.0.join("assets").join(&path).exists());
        let inst = ed.selection[0];
        ed.update(0.0);
        let root = ed.app.world.children(inst)[0];
        assert!(world_affine(&ed.app.world, ed.app.world.children(root)[0]).abs_diff_eq(at, 1e-3), "contents stay in place");
        ed.save_scene().unwrap();
        let text = std::fs::read_to_string(t.0.join("assets/scenes/main.scene")).unwrap();
        assert!(text.contains(&format!("SceneInstance scene=\"{path}\"")));
        assert!(text.contains("Spin speed=1.5"), "components of unloaded game code survive");
        // Changes inside of the instance stay here, can be told apart, and can be taken back.
        let id = ed.app.world.id_of::<Transform>().unwrap();
        ed.change("Move", None, |ed| ed.app.world.get_mut::<Transform>(root).unwrap().scale.x = 3.0);
        assert_eq!(ed.overridden(root, id), Some(vec!["scale"]));
        ed.save_scene().unwrap();
        ed.load_scene("scenes/main.scene");
        let root = ed.app.world.query::<(Entity, &Generated, &Transform)>().iter().find(|x| x.2.scale.x == 3.0).unwrap().0;
        ed.revert(root, id);
        assert_eq!(ed.overridden(root, id), Some(vec![]));
        ed.undo();
        assert_eq!(ed.app.world.get::<Transform>(root).unwrap().scale.x, 3.0);
        // Never inside itself.
        ed.load_scene(&path);
        assert!(ed.place_scene("scenes/main.scene", None, Vec3::ZERO).is_none());
    }

    #[test]
    fn undo_after_a_placed_scene_changed() {
        let (mut ed, t) = editor("epoch", false);
        let a = ed.app.world.find("Crate A").unwrap();
        let path = ed.save_branch(a).unwrap();
        let inst = ed.selection[0];
        ed.change("Move", None, |ed| ed.app.world.get_mut::<Transform>(inst).unwrap().position.x = 7.0);
        let f = t.0.join("assets").join(&path);
        std::fs::write(&f, std::fs::read_to_string(&f).unwrap().replace("density=300", "density=42")).unwrap();
        ed.files_changed(vec![std::fs::canonicalize(&f).unwrap()]);
        let density = |ed: &Editor| ed.app.world.get::<Collider>(ed.app.world.children(inst)[0]).unwrap().density;
        assert_eq!(density(&ed), 42.0);
        ed.undo();
        assert_eq!(density(&ed), 42.0, "the old state shows the new scene");
        assert!(!save_scene(&ed.app.world, None).contains('%'), "and does not mistake the difference for a change made here");
    }

    #[test]
    fn moved_files_are_followed() {
        let (mut ed, t) = editor("move", false);
        let assets = t.0.join("assets");
        let read = |f: &str| std::fs::read_to_string(t.0.join(f)).unwrap();
        let a = ed.app.world.find("Crate A").unwrap();
        let old = ed.save_branch(a).unwrap();
        let inst = ed.selection[0];
        ed.save_scene().unwrap();
        // Something changed inside the placed scene, and not saved yet.
        let inside = ed.app.world.children(inst)[0];
        ed.change("Move", None, |ed| ed.app.world.get_mut::<Transform>(inside).unwrap().scale.x = 3.0);
        write_file(&assets.join("props/a.circuit"), &format!("dumbcircuit 1\nchip 1 event.start 0,0 x={}\n", quote(&old))).unwrap();
        write_file(&t.0.join("code/src/other.rs"), &format!("const S: &str = {};\n", quote(&old))).unwrap();

        let new = ed.move_file(&old, "props").unwrap();
        assert_eq!(new, format!("props/{}", old.rsplit('/').next().unwrap()));
        assert!(!assets.join(&old).exists() && assets.join(&new).exists());
        for f in ["assets/scenes/main.scene", "assets/props/a.circuit"] {
            assert!(read(f).contains(&quote(&new)) && !read(f).contains(&quote(&old)), "{f}");
        }
        assert!(read("code/src/other.rs").contains(&old), "code is left alone");
        assert!(ed.dirty, "what was not saved still is not");
        let shown = |ed: &Editor| ed.app.world.str(ed.app.world.get::<SceneInstance>(inst).unwrap().scene.0).to_string();
        assert_eq!(shown(&ed), new);
        let id = ed.app.world.id_of::<Transform>().unwrap();
        assert_eq!(ed.overridden(inside, id), Some(vec!["scale"]));
        ed.undo();
        assert_eq!((shown(&ed), ed.overridden(inside, id)), (new.clone(), Some(vec![])), "older states follow too");
        ed.redo();

        // The open scene itself, which the project starts with.
        assert_eq!(ed.move_file("scenes/main.scene", "").unwrap(), "main.scene");
        assert_eq!((ed.scene.as_str(), ed.project.manifest.main_scene.as_str()), ("main.scene", "main.scene"));
        let files = ["main.scene", "scenes/main.scene"].map(|f| assets.join(f)).to_vec();
        ed.files_changed(files);
        // Contents of placed scenes are made again, with what was changed in them.
        let inside = ed.app.world.children(inst)[0];
        assert!(ed.dirty && ed.app.world.get::<Transform>(inside).unwrap().scale.x == 3.0, "not loaded again");
        ed.save_scene().unwrap();
        assert!(read("assets/main.scene").contains("scale=3"));

        // There and back.
        ed.move_file(&new, "scenes").unwrap();
        assert_eq!(shown(&ed), old);
        // Nothing gets overwritten, and nothing moves while playing.
        write_file(&assets.join(&new), "").unwrap();
        assert!(ed.move_file(&old, "props").is_err() && assets.join(&old).exists());
        ed.play();
        assert!(ed.move_file(&old, "").is_err());
        ed.stop();
        // A model takes its data along, or stays.
        write_file(&assets.join("m/a.gltf"), r#"{"buffers":[{"uri": "a.bin"}]}"#).unwrap();
        write_file(&assets.join("m/b.gltf"), r#"{"buffers":[{"uri": "data:x"}]}"#).unwrap();
        write_file(&assets.join("m/a.bin"), "").unwrap();
        assert!(ed.move_file("m/a.gltf", "").is_err() && ed.move_file("m/a.bin", "").is_err());
        assert!(ed.move_file("m/b.gltf", "").is_ok());
    }

    #[test]
    fn renamed_files_are_followed() {
        let (mut ed, t) = editor("rename", false);
        let assets = t.0.join("assets");
        let read = |f: &str| std::fs::read_to_string(t.0.join(f)).unwrap();
        let a = ed.app.world.find("Crate A").unwrap();
        let old = ed.save_branch(a).unwrap();
        let inst = ed.selection[0];
        ed.save_scene().unwrap();
        let shown = |ed: &Editor| ed.app.world.str(ed.app.world.get::<SceneInstance>(inst).unwrap().scene.0).to_string();
        let path = format!("assets/{old}");
        assert_eq!(ed.used_by(&path), ["assets/scenes/main.scene"]);

        // The ending stays, whether it was typed or not.
        assert_eq!(ed.rename_file(&path, " box ").unwrap(), (path, "assets/scenes/box.scene".into()));
        assert_eq!(shown(&ed), "scenes/box.scene");
        assert!(read("assets/scenes/main.scene").contains("\"scenes/box.scene\""));
        assert_eq!(ed.rename_file("assets/scenes/box.scene", "box.scene").unwrap().1, "assets/scenes/box.scene");

        // A whole folder, with the open scene in it.
        write_file(&t.0.join("code/src/other.rs"), "const S: &str = \"scenes/box.scene\";\n").unwrap();
        write_file(&assets.join("scenes2/other.scene"), "").unwrap();
        assert!(ed.rename_file("assets/scenes", "scenes2").is_err(), "would mix two folders");
        assert_eq!(ed.rename_file("assets/scenes", "levels").unwrap(), ("assets/scenes/".into(), "assets/levels/".into()));
        assert_eq!((shown(&ed).as_str(), ed.scene.as_str()), ("levels/box.scene", "levels/main.scene"));
        assert_eq!(ed.project.manifest.main_scene, "levels/main.scene");
        assert!(read("assets/levels/main.scene").contains("\"levels/box.scene\""));
        let log = &ed.app.world.resource::<Log>().unwrap().lines;
        assert!(log.iter().any(|l| l.1.contains("code/src/other.rs")), "code is only reported");

        // Names that would leave the folder, or that some systems cannot have.
        for bad in ["", " ", "..", ".x", "a/b", "../x", "a\\b", "a:b", "a\nb"] {
            assert!(ed.rename_file("assets/levels/box.scene", bad).is_err(), "{bad:?}");
        }
        for fixed in ["assets", "code/src/lib.rs", "project.toml", "/elsewhere/a.rs"] {
            assert!(ed.rename_file(fixed, "x").is_err() && ed.delete_file(fixed).is_err(), "{fixed}");
        }
        assert_eq!(ed.rename_file("code/src/other.rs", "more").unwrap().1, "code/src/more.rs");

        // A model may change its name beside its data, but the data may not.
        write_file(&assets.join("m/a.gltf"), r#"{"buffers":[{"uri": "a.bin"}]}"#).unwrap();
        write_file(&assets.join("m/a.bin"), "").unwrap();
        assert!(ed.rename_file("assets/m/a.bin", "b").is_err());
        assert!(ed.rename_file("assets/m/a.gltf", "b").is_ok() && ed.rename_file("assets/m", "n").is_ok());
        assert!(assets.join("n/b.gltf").exists() && assets.join("n/a.bin").exists());
    }

    #[test]
    fn deleted_files_are_kept() {
        let (mut ed, t) = editor("delete", false);
        let assets = t.0.join("assets");
        write_file(&assets.join("a.b/x.svg"), "1").unwrap();
        assert_eq!(ed.duplicate_file("assets/a.b/x.svg").unwrap(), "assets/a.b/x_2.svg");
        assert_eq!(ed.duplicate_file("assets/a.b/x.svg").unwrap(), "assets/a.b/x_3.svg");
        ed.delete_file("assets/a.b/x.svg").unwrap();
        write_file(&assets.join("a.b/x.svg"), "2").unwrap();
        ed.delete_file("assets/a.b/x.svg").unwrap();
        let kept = |f: &str| std::fs::read_to_string(t.0.join(TRASH).join("assets/a.b").join(f)).unwrap();
        assert_eq!((kept("x.svg").as_str(), kept("x_2.svg").as_str()), ("1", "2"), "both of them");
        ed.delete_file("assets/a.b").unwrap();
        assert!(!assets.join("a.b").exists());
        // Not what is open, nor what it is in.
        assert!(ed.delete_file("assets/scenes/main.scene").is_err() && ed.delete_file("assets/scenes").is_err());
        assert!(assets.join("scenes/main.scene").exists());

        assert_eq!(ed.new_folder("assets").unwrap(), "assets/folder");
        assert_eq!(ed.new_folder("assets/folder").unwrap(), "assets/folder/folder");
        assert_eq!(empty_folders(&t.0), ["assets/folder/folder/"]);
        // Also for code, where a new file has to be mentioned in the file of its folder.
        assert_eq!(ed.new_folder("code/src").unwrap(), "code/src/folder");
        assert_eq!(empty_folders(&t.0), ["assets/folder/folder/", "code/src/folder/"]);
        assert_eq!(ed.rename_file("code/src/folder", "enemies").unwrap().1, "code/src/enemies/");
        assert!(how_to_use(&t.0, "code/src/a.rs").contains("`mod a;` to code/src/lib.rs"));
        assert!(how_to_use(&t.0, "code/src/enemies/a.rs").contains("`mod a;` to code/src/enemies.rs"));
        write_file(&t.0.join("code/src/enemies/mod.rs"), "").unwrap();
        assert!(how_to_use(&t.0, "code/src/enemies/a.rs").contains("to code/src/enemies/mod.rs"));
        ed.play();
        assert!(ed.delete_file("assets/folder").is_err());
    }

    #[test]
    fn external_edits_are_picked_up() {
        let (mut ed, t) = editor("watch", true);
        let f = t.0.join("assets/scenes/main.scene");
        let text = std::fs::read_to_string(&f).unwrap().replace("\"Crate A\"", "\"Renamed\"");
        let start = Instant::now();
        std::fs::write(&f, text).unwrap();
        while ed.app.world.find("Renamed").is_none() {
            assert!(start.elapsed() < Duration::from_secs(5), "not reloaded");
            ed.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        // Cargo remembers for all projects that the compiler failed, if the folder disappears while it starts.
        while ed.activity().is_some() {
            ed.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
