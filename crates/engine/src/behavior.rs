//! What `behavior!` builds on: components with functions, run by ordinary systems.

use crate::*;
use std::ops::{Deref, DerefMut};

/// A component with functions that the engine calls. Make one with [`behavior!`], add it with
/// [`App::add_behavior`] or [`game!`].
pub trait Behavior: Component + PartialEq {
    /// Marks entities whose `start` has run. A component, so that stopping the game takes it back and a
    /// reload does not.
    type Started: Component;
    const HOOKS: &'static [Hook<Self>];
    /// Registers what this needs on the same entity, and returns its id.
    const REQUIRES: &'static [fn(&mut World) -> u16] = &[];
}

/// By component id, the ids that it requires.
#[derive(Default)]
pub(crate) struct Required(pub(crate) std::collections::HashMap<u16, Vec<u16>>);

/// Adds a component and everything that it requires, with default values. Those that are there stay as they are.
pub fn add_component(w: &mut World, e: Entity, id: u16) {
    let (mut all, mut i) = (vec![id], 0);
    while let Some(&id) = all.get(i) {
        i += 1;
        if !w.has_id(e, id) {
            let default = w.info(id).default.clone();
            w.insert_raw(e, id, &default);
        }
        for &r in w.resource::<Required>().and_then(|r| r.0.get(&id)).into_iter().flatten() {
            if !all.contains(&r) {
                all.push(r);
            }
        }
    }
}

/// A function of a behavior, by when it is called.
pub enum Hook<T: Behavior> {
    Start(fn(&mut This<T>)),
    Update(fn(&mut This<T>, f32)),
    FixedUpdate(fn(&mut This<T>, f32)),
    LateUpdate(fn(&mut This<T>, f32)),
    CollisionEnter(fn(&mut This<T>, Entity)),
    CollisionExit(fn(&mut This<T>, Entity)),
    UiClick(fn(&mut This<T>)),
    UiChange(fn(&mut This<T>)),
    /// A whole system, which `behavior!` makes with [`run_fast`].
    Fast(Stage, &'static str, fn(&mut World)),
    /// Describes the mesh of an entity, from the bytes of the component. Made with [`run_body`].
    Body(fn(&[u8]) -> Solid),
}

/// `self` in a behavior: its own fields, and the entity it is on.
///
/// The fields and `transform` are copies, which go back into the world when the function ends if they were changed.
pub struct This<'w, T: Behavior> {
    pub world: &'w mut World,
    pub entity: Entity,
    /// Relative to the parent. An entity without one gets it when you change this.
    pub transform: Transform,
    data: T,
}

impl<T: Behavior> Deref for This<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.data
    }
}
impl<T: Behavior> DerefMut for This<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.data
    }
}

impl<T: Behavior> This<'_, T> {
    /// Another component of this entity.
    pub fn get<C: Component>(&self) -> Option<&C> {
        self.world.get(self.entity)
    }
    pub fn get_mut<C: Component>(&mut self) -> Option<&mut C> {
        self.world.get_mut(self.entity)
    }
    /// Removes this entity and its children. The rest of the function still runs.
    pub fn despawn(&mut self) {
        self.world.despawn_tree(self.entity)
    }
}

/// Turns a function of a behavior into one for [`World::visit`].
fn on<T: Behavior>(mut f: impl FnMut(&mut This<T>)) -> impl FnMut(&mut World, Entity, T, Transform) -> (T, Transform) {
    move |world, entity, data, transform| {
        let mut this = This { world, entity, transform, data };
        f(&mut this);
        (this.data, this.transform)
    }
}

impl<T: Behavior> Hook<T> {
    /// Whether entities have to be prepared, by adding what is required and calling `start`. Nothing else is
    /// called before that.
    const HAS_START: bool = {
        let (mut i, mut has) = (0, !T::REQUIRES.is_empty());
        while i < T::HOOKS.len() {
            has |= matches!(T::HOOKS[i], Hook::Start(_));
            i += 1;
        }
        has
    };
}

/// From this many entities on, waking up other threads is worth it.
const PARALLEL: usize = 2000;

/// Runs a function that gets references: a query, which the compiler can build the function into.
#[doc(hidden)]
pub fn run_fast<T: Behavior, F: Fetch>(w: &mut World, f: impl for<'a> Fn(F::Item<'a>, f32) + Sync) {
    let dt = w.dt();
    let many = w.query::<Entity>().with::<T>().count() >= PARALLEL;
    let mut q = w.query_mut::<F>().with::<T>();
    if Hook::<T>::HAS_START {
        q = q.with::<T::Started>();
    }
    if many { q.par_for_each(|x| f(x, dt)) } else { q.for_each(|x| f(x, dt)) }
}

impl App {
    /// Registers a behavior and adds a system for each of its functions.
    pub fn add_behavior<T: Behavior>(&mut self) -> &mut Self {
        let has_start = Hook::<T>::HAS_START;
        let id = self.world.register_info(T::info());
        let required = T::REQUIRES.iter().map(|register| register(&mut self.world)).collect();
        self.world.resource_or_default::<Required>().0.insert(id, required);
        if has_start {
            self.register::<T::Started>();
            self.add_system(Stage::PreUpdate, &format!("{}.start", T::NAME), move |w| {
                let new: Vec<Entity> = w.query::<Entity>().with::<T>().without::<T::Started>().iter().collect();
                for e in new {
                    if w.has::<T>(e) {
                        w.insert(e, T::Started::default());
                        add_component(w, e, id);
                        for hook in T::HOOKS {
                            if let Hook::Start(f) = *hook {
                                w.visit_one(e, on(f));
                            }
                        }
                    }
                }
            });
        }
        let body = T::HOOKS.iter().find_map(|h| if let Hook::Body(f) = *h { Some(f) } else { None });
        self.world.resource_or_default::<Models>().set(id, body.map(|b| std::sync::Arc::new(move |d: &[u8]| Ok(b(d))) as crate::model::Body));
        let ready = move |w: &World, e: Entity| !has_start || w.has::<T::Started>(e);
        for hook in T::HOOKS {
            let mut each = |stage, name: &str, f: fn(&mut This<T>, f32)| {
                self.add_system(stage, &format!("{}.{name}", T::NAME), move |w| {
                    let dt = w.dt();
                    w.visit::<T, Transform, T::Started>(has_start, on(|t| f(t, dt)));
                });
            };
            match *hook {
                Hook::Update(f) => each(Stage::Update, "update", f),
                Hook::FixedUpdate(f) => each(Stage::FixedUpdate, "fixed_update", f),
                Hook::LateUpdate(f) => each(Stage::PostUpdate, "late_update", f),
                Hook::Fast(stage, name, f) => _ = self.add_system(stage, &format!("{}.{name}", T::NAME), f),
                Hook::Start(_) | Hook::Body(_) => {}
                Hook::CollisionEnter(f) => self.on_collision("collision_enter", |c| &c.began, ready, f),
                Hook::CollisionExit(f) => self.on_collision("collision_exit", |c| &c.ended, ready, f),
                Hook::UiClick(f) => self.on_ui("ui_click", |u| &u.clicked, ready, f),
                Hook::UiChange(f) => self.on_ui("ui_change", |u| &u.changed, ready, f),
            }
        }
        self
    }

    fn on_ui<T: Behavior>(&mut self, name: &str, which: fn(&Ui) -> &Vec<Entity>, ready: impl Fn(&World, Entity) -> bool + Send + 'static, f: fn(&mut This<T>)) {
        self.add_system(Stage::Update, &format!("{}.{name}", T::NAME), move |w| {
            let all: Vec<_> = which(w.ui()).iter().copied().filter(|&e| w.has::<T>(e) && ready(w, e)).collect();
            for e in all {
                w.visit_one(e, on(f));
            }
        });
    }

    fn on_collision<T: Behavior>(
        &mut self,
        name: &str,
        which: fn(&Collisions) -> &Vec<Collision>,
        ready: impl Fn(&World, Entity) -> bool + Send + 'static,
        f: fn(&mut This<T>, Entity),
    ) {
        self.add_system(Stage::Update, &format!("{}.{name}", T::NAME), move |w| {
            let Some(c) = w.resource::<Collisions>() else { return };
            let both = which(c).iter().flat_map(|c| [(c.a, c.b), (c.b, c.a)]);
            let hits: Vec<_> = both.filter(|&(e, _)| w.has::<T>(e) && ready(w, e)).collect();
            for (e, other) in hits {
                w.visit_one(e, on(|t| f(t, other)));
            }
        });
    }
}

/// Makes the `setup` of a game that consists of behaviors: `dumb_engine::game!(Player, Spin);`. Write `setup`
/// yourself if there are other components, systems or chips to add.
#[macro_export]
macro_rules! game {
    ($($t:ty),+ $(,)?) => {
        pub fn setup(app: &mut $crate::App) {
            app$(.add_behavior::<$t>())+;
        }
        $crate::export_module!(setup);
    };
}
