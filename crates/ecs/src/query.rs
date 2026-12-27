//! Typed queries over chunks.

use crate::storage::{Archetype, Chunk, Mask};
use crate::{Component, Entity, World};
use std::marker::PhantomData;

/// Something a query can fetch: `Entity`, `&T`, `&mut T`, `Option<..>` of those, or a tuple.
///
/// # Safety
/// `access` must report every component read or written, and `get` must stay within the row.
pub unsafe trait Fetch {
    type Item<'w>;
    /// Per-chunk cursor.
    type Ptr: Copy;
    const WRITES: bool;
    fn register(w: &mut World);
    /// Calls `f(component id, required, write)`; `None` id means "never registered".
    fn access(w: &World, f: &mut dyn FnMut(Option<u16>, bool, bool));
    /// # Safety: `base` must be this chunk's memory, exclusively owned if `WRITES`.
    unsafe fn chunk(w: &World, a: &Archetype, k: &Chunk, base: *mut u8, version: u32) -> Self::Ptr;
    /// # Safety: `row` must be live, and not fetched mutably twice at once.
    unsafe fn get<'w>(p: Self::Ptr, row: usize) -> Self::Item<'w>;
}

/// A [`Fetch`] that only reads.
/// # Safety: `WRITES` must be false.
pub unsafe trait ReadOnly: Fetch {}

unsafe impl Fetch for Entity {
    type Item<'w> = Entity;
    type Ptr = *const Entity;
    const WRITES: bool = false;
    fn register(_: &mut World) {}
    fn access(_: &World, _: &mut dyn FnMut(Option<u16>, bool, bool)) {}
    unsafe fn chunk(_: &World, a: &Archetype, _: &Chunk, base: *mut u8, _: u32) -> Self::Ptr {
        unsafe { base.add(a.entities_offset()) as *const Entity }
    }
    unsafe fn get<'w>(p: Self::Ptr, row: usize) -> Self::Item<'w> {
        unsafe { *p.add(row) }
    }
}
unsafe impl ReadOnly for Entity {}

unsafe impl<T: Component> Fetch for &T {
    type Item<'w> = &'w T;
    type Ptr = *const T;
    const WRITES: bool = false;
    fn register(w: &mut World) {
        w.register::<T>();
    }
    fn access(w: &World, f: &mut dyn FnMut(Option<u16>, bool, bool)) {
        f(w.id_of::<T>(), true, false)
    }
    unsafe fn chunk(w: &World, a: &Archetype, k: &Chunk, base: *mut u8, _: u32) -> Self::Ptr {
        unsafe { base.add(k.offset(a.col(w.id_of::<T>().unwrap()).unwrap())) as *const T }
    }
    unsafe fn get<'w>(p: Self::Ptr, row: usize) -> &'w T {
        unsafe { &*p.add(row) }
    }
}
unsafe impl<T: Component> ReadOnly for &T {}

unsafe impl<T: Component> Fetch for &mut T {
    type Item<'w> = &'w mut T;
    type Ptr = *mut T;
    const WRITES: bool = true;
    fn register(w: &mut World) {
        w.register::<T>();
    }
    fn access(w: &World, f: &mut dyn FnMut(Option<u16>, bool, bool)) {
        f(w.id_of::<T>(), true, true)
    }
    unsafe fn chunk(w: &World, a: &Archetype, k: &Chunk, base: *mut u8, version: u32) -> Self::Ptr {
        let c = a.col(w.id_of::<T>().unwrap()).unwrap();
        unsafe {
            Chunk::set_version(base, a.cols.len(), c, version);
            base.add(k.offset(c)) as *mut T
        }
    }
    unsafe fn get<'w>(p: Self::Ptr, row: usize) -> &'w mut T {
        unsafe { &mut *p.add(row) }
    }
}

unsafe impl<F: Fetch> Fetch for Option<F> {
    type Item<'w> = Option<F::Item<'w>>;
    type Ptr = Option<F::Ptr>;
    const WRITES: bool = F::WRITES;
    fn register(w: &mut World) {
        F::register(w)
    }
    fn access(w: &World, f: &mut dyn FnMut(Option<u16>, bool, bool)) {
        F::access(w, &mut |id, _, write| f(id, false, write))
    }
    unsafe fn chunk(w: &World, a: &Archetype, k: &Chunk, base: *mut u8, version: u32) -> Self::Ptr {
        let mut ok = true;
        F::access(w, &mut |id, req, _| ok &= !req || id.is_some_and(|i| a.mask.has(i)));
        ok.then(|| unsafe { F::chunk(w, a, k, base, version) })
    }
    unsafe fn get<'w>(p: Self::Ptr, row: usize) -> Self::Item<'w> {
        p.map(|p| unsafe { F::get(p, row) })
    }
}
unsafe impl<F: ReadOnly> ReadOnly for Option<F> {}

macro_rules! tuples { ($($t:ident $i:tt),+) => {
    unsafe impl<$($t: Fetch),+> Fetch for ($($t,)+) {
        type Item<'w> = ($($t::Item<'w>,)+);
        type Ptr = ($($t::Ptr,)+);
        const WRITES: bool = $($t::WRITES)||+;
        fn register(w: &mut World) { $($t::register(w);)+ }
        fn access(w: &World, f: &mut dyn FnMut(Option<u16>, bool, bool)) { $($t::access(w, f);)+ }
        unsafe fn chunk(w: &World, a: &Archetype, k: &Chunk, base: *mut u8, v: u32) -> Self::Ptr {
            unsafe { ($($t::chunk(w, a, k, base, v),)+) }
        }
        #[inline(always)]
        unsafe fn get<'w>(p: Self::Ptr, row: usize) -> Self::Item<'w> { unsafe { ($($t::get(p.$i, row),)+) } }
    }
    unsafe impl<$($t: ReadOnly),+> ReadOnly for ($($t,)+) {}
} }
tuples!(A 0);
tuples!(A 0, B 1);
tuples!(A 0, B 1, C 2);
tuples!(A 0, B 1, C 2, D 3);
tuples!(A 0, B 1, C 2, D 3, E 4);
tuples!(A 0, B 1, C 2, D 3, E 4, F 5);
tuples!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
tuples!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);

/// The chunks matched by a query. Iterate it, or use [`Query::par_for_each`].
pub struct Query<'w, F: Fetch> {
    chunks: Vec<(F::Ptr, u32)>,
    pool: &'w crate::Pool,
    _w: PhantomData<&'w mut World>,
}

struct Matcher {
    with: Mask,
    without: Mask,
    impossible: bool,
}

impl Matcher {
    fn new<F: Fetch>(w: &World) -> Self {
        let mut m = Matcher { with: Mask::default(), without: Mask::default(), impossible: false };
        let (mut seen, mut written) = (Mask::default(), Mask::default());
        F::access(w, &mut |id, req, write| {
            let Some(id) = id else {
                m.impossible |= req;
                return;
            };
            assert!(
                !(written.has(id) || write && seen.has(id)),
                "query borrows {} mutably more than once",
                w.info(id).name
            );
            seen.set(id, true);
            if write {
                written.set(id, true)
            }
            if req {
                m.with.set(id, true)
            }
        });
        m
    }
    fn matches(&self, m: &Mask) -> bool {
        !self.impossible && *m & self.with == self.with && (*m & self.without).is_empty()
    }
}

/// Builder returned by [`World::query`] and [`World::query_mut`].
pub struct QueryBuilder<'w, F: Fetch> {
    world: *mut World,
    m: Matcher,
    since: Option<(Mask, u32)>,
    _f: PhantomData<(&'w World, F)>,
}

impl<'w, F: Fetch> QueryBuilder<'w, F> {
    fn world(&self) -> &'w World {
        // SAFETY: built from a reference living for 'w. No &mut is created from this pointer
        // except in run(), after which this is no longer called.
        unsafe { &*self.world }
    }
    pub fn with<T: Component>(mut self) -> Self {
        match self.world().id_of::<T>() {
            Some(id) => self.m.with.set(id, true),
            None => self.m.impossible = true,
        }
        self
    }
    pub fn without<T: Component>(mut self) -> Self {
        if let Some(id) = self.world().id_of::<T>() {
            self.m.without.set(id, true)
        }
        self
    }
    /// Skips chunks where `T` was not written after `version`. May be combined: any match counts.
    pub fn changed<T: Component>(mut self, version: u32) -> Self {
        let s = self.since.get_or_insert((Mask::default(), version));
        // SAFETY: see world().
        if let Some(id) = unsafe { &*self.world }.id_of::<T>() {
            s.0.set(id, true)
        }
        s.1 = s.1.min(version);
        self
    }

    fn run(self) -> Query<'w, F> {
        let mut chunks = vec![];
        let wp = self.world;
        // SAFETY: if F writes, this builder came from query_mut and holds the world exclusively.
        // Matching chunks are first unshared, then only read through raw pointers.
        unsafe {
            let version = (*wp).version;
            for ai in 0..(&(*wp).archetypes).len() {
                if !self.m.matches(&(&(*wp).archetypes)[ai].mask) {
                    continue;
                }
                for ki in 0..(&(*wp).archetypes)[ai].chunks.len() {
                    if let Some((mask, since)) = &self.since {
                        let a = &(&(*wp).archetypes)[ai];
                        let n = a.cols.len();
                        if !a.cols.iter().enumerate().any(|(i, c)| mask.has(c.id) && a.chunks[ki].version(n, i) > *since) {
                            continue;
                        }
                    }
                    let base = if F::WRITES {
                        (&mut (*wp).archetypes)[ai].chunks[ki].ptr_mut()
                    } else {
                        (&(*wp).archetypes)[ai].chunks[ki].ptr() as *mut u8
                    };
                    let a = &(&(*wp).archetypes)[ai];
                    let k = &a.chunks[ki];
                    chunks.push((F::chunk(&*wp, a, k, base, version), k.len as u32));
                }
            }
            Query { chunks, pool: &(*wp).pool, _w: PhantomData }
        }
    }

    pub fn iter(self) -> Iter<'w, F> {
        let q = self.run();
        Iter { chunks: q.chunks.into_iter(), cur: None, row: 0, len: 0, _w: PhantomData }
    }
    pub fn count(self) -> usize {
        self.run().chunks.iter().map(|c| c.1 as usize).sum()
    }
    /// Fastest sequential loop.
    pub fn for_each(self, mut f: impl FnMut(F::Item<'w>)) {
        for (p, n) in self.run().chunks {
            for r in 0..n as usize {
                // SAFETY: live rows, each visited once.
                f(unsafe { F::get(p, r) })
            }
        }
    }
    /// Runs `f` for every row, spreading chunks over the worker pool.
    pub fn par_for_each(self, f: impl Fn(F::Item<'w>) + Sync) {
        struct Shared<T>(T);
        // SAFETY: pointers target disjoint chunks of Send + Sync components.
        unsafe impl<T> Sync for Shared<T> {}
        impl<T> Shared<&Vec<T>> {
            fn at(&self, i: usize) -> &T {
                &self.0[i]
            }
        }
        let q = self.run();
        let chunks = Shared(&q.chunks);
        let chunks = &chunks;
        q.pool.run(q.chunks.len(), &|i| {
            let (p, n) = *chunks.at(i);
            for r in 0..n as usize {
                // SAFETY: each chunk index is handed out once.
                f(unsafe { F::get(p, r) })
            }
        });
    }
}

impl<'w, F: Fetch> IntoIterator for QueryBuilder<'w, F> {
    type Item = F::Item<'w>;
    type IntoIter = Iter<'w, F>;
    fn into_iter(self) -> Iter<'w, F> {
        self.iter()
    }
}

pub struct Iter<'w, F: Fetch> {
    chunks: std::vec::IntoIter<(F::Ptr, u32)>,
    cur: Option<F::Ptr>,
    row: u32,
    len: u32,
    _w: PhantomData<&'w ()>,
}
impl<'w, F: Fetch> Iterator for Iter<'w, F> {
    type Item = F::Item<'w>;
    fn next(&mut self) -> Option<Self::Item> {
        while self.row >= self.len {
            let (p, n) = self.chunks.next()?;
            (self.cur, self.row, self.len) = (Some(p), 0, n);
        }
        self.row += 1;
        // SAFETY: row < len, each row yielded once.
        self.cur.map(|p| unsafe { F::get(p, self.row as usize - 1) })
    }
}

impl World {
    pub fn query<F: ReadOnly>(&self) -> QueryBuilder<'_, F> {
        QueryBuilder { world: self as *const World as *mut World, m: Matcher::new::<F>(self), since: None, _f: PhantomData }
    }
    pub fn query_mut<F: Fetch>(&mut self) -> QueryBuilder<'_, F> {
        F::register(self);
        QueryBuilder { m: Matcher::new::<F>(self), world: self, since: None, _f: PhantomData }
    }
}
