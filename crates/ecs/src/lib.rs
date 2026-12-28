//! Archetype ECS: components are plain data in 16 KiB chunks, worlds snapshot copy-on-write, and
//! every component is reflected so tools and other languages can use it.
//!
//! ```
//! use dumb_ecs::*;
//! component! {
//!     pub struct Pos { pub x: f32 = 0.0 }
//!     pub struct Vel { pub x: f32 = 1.0 }
//! }
//! let mut w = World::new();
//! let e = w.spawn((Pos { x: 1.0 }, Vel::default()));
//! for (p, v) in w.query_mut::<(&mut Pos, &Vel)>() { p.x += v.x; }
//! assert_eq!(w.get::<Pos>(e).unwrap().x, 2.0);
//! ```

mod component;
mod pool;
mod query;
mod schedule;
mod storage;
mod visit;
mod world;

pub use glam;
pub use component::*;
pub use pool::Pool;
pub use query::{Fetch, Iter, QueryBuilder, ReadOnly};
pub use schedule::{Schedule, Stage, System};
pub use storage::{CHUNK_BYTES, MAX_COMPONENTS};
pub use world::{Bundle, Snapshot, World, WorldStats};
