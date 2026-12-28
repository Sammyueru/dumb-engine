//! Visiting entities one at a time with the whole world at hand, which behaviors need.

use crate::storage::{Chunk, Mask};
use crate::{Component, Entity, World};
use std::sync::Arc;

/// Where an entity's `A` and `B` are, until the structure of the world changes.
#[derive(Clone, Copy)]
struct At {
    arch: u16,
    chunk: u32,
    row: u16,
    a: usize,
    b: Option<usize>,
}

/// Which world it was, and its structure. While both are the same, every entity is where it was.
struct Still {
    /// Holding on to it keeps its address from being used again, should `f` replace the world.
    me: Arc<()>,
    structure: u32,
}
impl Still {
    fn of(w: &World) -> Self {
        Still { me: w.me.clone(), structure: w.structure }
    }
    fn holds(&self, w: &World) -> bool {
        w.structure == self.structure && Arc::ptr_eq(&w.me, &self.me)
    }
}

impl World {
    /// Calls `f` for every entity with an `A` (and a `Needs`, if `needs`), with copies of `A` and `B`. What it
    /// returns is written back if it is different. Without a `B`, `f` gets the default one, and the entity gets
    /// a `B` when that changes.
    ///
    /// `f` may do anything to the world. Entities that lose their `A` before their turn are left out, and those
    /// that appear are not visited.
    pub fn visit<A, B, Needs>(&mut self, needs: bool, mut f: impl FnMut(&mut World, Entity, A, B) -> (A, B))
    where
        A: Component + PartialEq,
        B: Component + PartialEq,
        Needs: Component,
    {
        let mut with = Mask::default();
        for id in [Some(self.id_of::<A>()), needs.then(|| self.id_of::<Needs>())].into_iter().flatten() {
            let Some(id) = id else { return };
            with.set(id, true);
        }
        // Copied, because `f` may move entities around.
        let (mut runs, mut entities) = (vec![], vec![]);
        for (arch, a) in self.archetypes.iter().enumerate().filter(|(_, a)| a.mask & with == with) {
            for (chunk, k) in a.chunks.iter().enumerate() {
                runs.push((arch as u16, chunk as u32, k.len));
                // SAFETY: every chunk has `len` entities there.
                entities.extend_from_slice(unsafe { std::slice::from_raw_parts(k.ptr().add(a.entities_offset()) as *const Entity, k.len as usize) });
            }
        }
        let mut still = Still::of(self);
        let mut moved = false;
        let mut entities = entities.into_iter();
        for (arch, chunk, len) in runs {
            let mut found = None;
            for (row, e) in (0..len).zip(&mut entities) {
                if !still.holds(self) {
                    (still, moved) = (Still::of(self), true);
                }
                let at = if !moved {
                    let (a, b) = *found.get_or_insert_with(|| self.columns::<A, B>(arch).expect("it was just there"));
                    Some(At { arch, chunk, row, a, b })
                } else {
                    self.locate::<A, B>(e)
                };
                if let Some(at) = at {
                    self.visit_at(e, at, &still, &mut f);
                }
            }
        }
    }

    /// [`Self::visit`] for one entity. Does nothing if it has no `A`.
    pub fn visit_one<A, B>(&mut self, e: Entity, f: impl FnOnce(&mut World, Entity, A, B) -> (A, B))
    where
        A: Component + PartialEq,
        B: Component + PartialEq,
    {
        if let Some(at) = self.locate::<A, B>(e) {
            self.visit_at(e, at, &Still::of(self), f);
        }
    }

    fn columns<A: Component, B: Component>(&self, arch: u16) -> Option<(usize, Option<usize>)> {
        let a = &self.archetypes[arch as usize];
        Some((a.col(self.id_of::<A>()?)?, self.id_of::<B>().and_then(|id| a.col(id))))
    }

    fn locate<A: Component, B: Component>(&self, e: Entity) -> Option<At> {
        let s = self.slot(e)?;
        let (a, b) = self.columns::<A, B>(s.arch)?;
        Some(At { arch: s.arch, chunk: s.chunk, row: s.row, a, b })
    }

    /// `at` must be where `e` is right now, and `still` of right now too.
    #[inline]
    fn visit_at<A, B>(&mut self, e: Entity, at: At, still: &Still, f: impl FnOnce(&mut World, Entity, A, B) -> (A, B))
    where
        A: Component + PartialEq,
        B: Component + PartialEq,
    {
        let k = &self.archetypes[at.arch as usize].chunks[at.chunk as usize];
        // SAFETY: a live row, and the columns of A and B, whose layouts `register` guarantees.
        let (a, b) = unsafe {
            let cell = |col| k.ptr().add(k.offset(col));
            (*(cell(at.a) as *const A).add(at.row as usize), at.b.map(|c| *(cell(c) as *const B).add(at.row as usize)))
        };
        let b = b.unwrap_or_default();
        let (new_a, new_b) = f(self, e, a, b);
        // Only what changed: a write marks the whole chunk as changed.
        let (write_a, write_b) = (new_a != a, new_b != b);
        if !write_a && !write_b {
            return;
        }
        if still.holds(self) && (at.b.is_some() || !write_b) {
            let version = self.version;
            let a = &mut self.archetypes[at.arch as usize];
            let (n, k) = (a.cols.len(), &mut a.chunks[at.chunk as usize]);
            let base = k.ptr_mut();
            // SAFETY: nothing moved, so these are the cells from above, in a chunk that is now ours alone.
            unsafe {
                if write_a {
                    Chunk::set_version(base, n, at.a, version);
                    *(base.add(k.offset(at.a)) as *mut A).add(at.row as usize) = new_a;
                }
                if let Some(c) = at.b.filter(|_| write_b) {
                    Chunk::set_version(base, n, c, version);
                    *(base.add(k.offset(c)) as *mut B).add(at.row as usize) = new_b;
                }
            }
            return;
        }
        if write_a && let Some(p) = self.get_mut::<A>(e) {
            *p = new_a;
        }
        if write_b {
            self.insert(e, new_b);
        }
    }
}
