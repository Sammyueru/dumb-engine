use crate::World;
use std::time::{Duration, Instant};

/// When a system runs within a frame.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// Once, before the first update after pressing play or launching.
    Start,
    PreUpdate,
    /// Zero or more times per frame at a fixed rate. Physics lives here.
    FixedUpdate,
    Update,
    PostUpdate,
}
impl Stage {
    pub const ALL: [Stage; 5] = [Stage::Start, Stage::PreUpdate, Stage::FixedUpdate, Stage::Update, Stage::PostUpdate];
}

pub type System = Box<dyn FnMut(&mut World) + Send>;

struct Entry {
    name: String,
    module: u32,
    run: System,
    last: Duration,
    /// Runs while the editor is not playing too (transform propagation and the like).
    always: bool,
}

/// Ordered systems per stage. Systems run in the order they were added; parallelism lives inside
/// systems (`par_for_each`), which keeps ordering deterministic.
#[derive(Default)]
pub struct Schedule {
    stages: [Vec<Entry>; 5],
    module: u32,
}

impl Schedule {
    pub fn add(&mut self, stage: Stage, name: &str, f: impl FnMut(&mut World) + Send + 'static) {
        self.push(stage, name, Box::new(f), false)
    }
    /// Adds a system that also runs while the editor is paused.
    pub fn add_always(&mut self, stage: Stage, name: &str, f: impl FnMut(&mut World) + Send + 'static) {
        self.push(stage, name, Box::new(f), true)
    }
    fn push(&mut self, stage: Stage, name: &str, run: System, always: bool) {
        let e = Entry { name: name.into(), module: self.module, run, last: Duration::ZERO, always };
        self.stages[stage as usize].push(e);
    }

    /// Systems added from now on belong to `module` (0 is the engine).
    pub fn set_module(&mut self, module: u32) {
        self.module = module;
    }
    /// Drops a module's systems, before its library is replaced.
    pub fn remove_module(&mut self, module: u32) {
        for s in &mut self.stages {
            s.retain(|e| e.module != module);
        }
    }

    pub fn run(&mut self, stage: Stage, world: &mut World, playing: bool) {
        for e in &mut self.stages[stage as usize] {
            if playing || e.always {
                world.advance();
                // The web has no clock in std; only the editor shows these.
                if cfg!(target_family = "wasm") {
                    (e.run)(world);
                    continue;
                }
                let t = Instant::now();
                (e.run)(world);
                e.last = t.elapsed();
            }
        }
    }

    /// `(stage, system name, duration of the last run)`.
    pub fn timings(&self) -> impl Iterator<Item = (Stage, &str, Duration)> {
        Stage::ALL.into_iter().zip(&self.stages).flat_map(|(s, v)| v.iter().map(move |e| (s, e.name.as_str(), e.last)))
    }
}
