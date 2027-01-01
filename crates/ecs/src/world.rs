use crate::storage::{Archetype, Chunk, MAX_COMPONENTS, Mask};
use crate::{Component, ComponentInfo, Entity, Pool, Str};
use std::{collections::HashMap, sync::Arc};

const FREE: u16 = u16::MAX;

#[derive(Clone, Copy)]
pub(crate) struct Slot {
    generation: u32,
    /// Chunk index, or the next free slot when `arch == FREE`.
    pub(crate) chunk: u32,
    pub(crate) arch: u16,
    pub(crate) row: u16,
}

/// For keys that are hashes already: component and resource names.
#[derive(Clone, Copy, Default)]
struct Hashed(u64);
impl std::hash::Hasher for Hashed {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {
        unreachable!("only for u64 keys")
    }
    fn write_u64(&mut self, h: u64) {
        self.0 = h;
    }
}
type HashedMap<V> = HashMap<u64, V, std::hash::BuildHasherDefault<Hashed>>;

struct Resource {
    ptr: *mut u8,
    drop: unsafe fn(*mut u8),
    size: usize,
    name: &'static str,
}
// SAFETY: resources are required to be Send on insertion and are only reachable through World.
unsafe impl Send for Resource {}
impl Drop for Resource {
    fn drop(&mut self) {
        // SAFETY: ptr came from Box::into_raw of the type `drop` was instantiated for.
        unsafe { (self.drop)(self.ptr) }
    }
}

#[derive(Default)]
struct Strings {
    list: Vec<Arc<str>>,
    map: HashMap<Arc<str>, u32>,
}

/// Memory use of a world, for the profiler panel and tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct WorldStats {
    pub entities: usize,
    pub archetypes: usize,
    pub chunks: usize,
    pub chunk_bytes: usize,
    /// Chunks also referenced by a snapshot (their memory is not duplicated).
    pub shared_chunks: usize,
}

/// A cheap copy of all entities and components: chunks are shared until written to.
#[derive(Clone)]
pub struct Snapshot {
    slots: Arc<Vec<Slot>>,
    free: u32,
    live: u32,
    archetypes: Vec<Archetype>,
    layouts: u32,
}

/// Entities, components, resources and the string table.
pub struct World {
    /// Changes when a component's layout does, which makes older snapshots unusable.
    layouts: u32,
    pub(crate) infos: Vec<ComponentInfo>,
    by_hash: HashedMap<u16>,
    slots: Arc<Vec<Slot>>,
    free: u32,
    live: u32,
    pub(crate) archetypes: Vec<Archetype>,
    by_mask: HashMap<Mask, u16>,
    resources: HashedMap<Resource>,
    strings: Strings,
    pub(crate) version: u32,
    pub(crate) structure: u32,
    /// Its address tells worlds apart.
    pub(crate) me: Arc<()>,
    pub pool: Arc<Pool>,
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    pub fn new() -> Self {
        Self::with_pool(Arc::new(Pool::new(None)))
    }

    pub fn with_pool(pool: Arc<Pool>) -> Self {
        let mut w = World {
            layouts: 0,
            infos: vec![],
            by_hash: HashedMap::default(),
            slots: Arc::default(),
            free: u32::MAX,
            live: 0,
            archetypes: vec![],
            by_mask: HashMap::new(),
            resources: HashedMap::default(),
            strings: Strings::default(),
            version: 1,
            structure: 1,
            me: Arc::new(()),
            pool,
        };
        w.intern("");
        w
    }

    // ---- strings -------------------------------------------------------------------------------

    pub fn intern(&mut self, s: &str) -> Str {
        if let Some(&i) = self.strings.map.get(s) {
            return Str(i);
        }
        let a: Arc<str> = s.into();
        let i = self.strings.list.len() as u32;
        self.strings.list.push(a.clone());
        self.strings.map.insert(a, i);
        Str(i)
    }
    pub fn str(&self, s: Str) -> &str {
        self.strings.list.get(s.0 as usize).map_or("", |s| s)
    }
    /// Makes every string that says `old` say `new`, in snapshots as well: for files that move.
    pub fn rename_str(&mut self, old: &str, new: &str) {
        if let Some(i) = self.strings.map.remove(old) {
            let a: Arc<str> = new.into();
            self.strings.list[i as usize] = a.clone();
            self.strings.map.insert(a, i);
        }
    }
    pub fn asset(&mut self, path: &str) -> crate::Asset {
        crate::Asset(self.intern(path))
    }

    // ---- change tracking -----------------------------------------------------------------------

    /// Current change version. Chunks written from now on are stamped with it.
    pub fn version(&self) -> u32 {
        self.version
    }
    /// Starts a new change version. The schedule does this before every system.
    pub fn advance(&mut self) -> u32 {
        self.version += 1;
        self.version
    }
    /// Changes whenever an entity is created, destroyed or changes its set of components.
    pub fn structure_version(&self) -> u32 {
        self.structure
    }
    /// True if any chunk containing `T` was written after `since`.
    pub fn changed_since<T: Component>(&self, since: u32) -> bool {
        let Some(id) = self.id_of::<T>() else { return false };
        self.archetypes.iter().any(|a| {
            // SAFETY: col is a valid column of `a`.
            a.col(id).is_some_and(|c| a.chunks.iter().any(|k| unsafe { k.version(a.cols.len(), c) } > since))
        })
    }

    /// Entities with the component `id`, from chunks where it was written after `since`.
    pub fn changed_entities(&self, id: u16, since: u32) -> Vec<Entity> {
        let mut out = vec![];
        for a in &self.archetypes {
            let Some(c) = a.col(id) else { continue };
            for k in &a.chunks {
                // SAFETY: col is a valid column of `a`, and every chunk has `len` entities at that offset.
                unsafe {
                    if k.version(a.cols.len(), c) > since {
                        out.extend_from_slice(std::slice::from_raw_parts(k.ptr().add(a.entities_offset()) as *const Entity, k.len as usize));
                    }
                }
            }
        }
        out
    }

    // ---- component registry --------------------------------------------------------------------

    pub fn register<T: Component>(&mut self) -> u16 {
        match self.by_hash.get(&T::HASH) {
            Some(&id) => {
                let i = &self.infos[id as usize];
                assert!(
                    i.layout == std::alloc::Layout::new::<T>(),
                    "component {:?} is already registered with a different layout; put one of them in a namespace",
                    T::NAME
                );
                id
            }
            None => self.register_info(T::info()),
        }
    }

    /// Registers a component described at runtime. Re-registering a name with a new shape (hot
    /// reload) migrates existing data, keeping fields whose name and kind still match.
    pub fn register_info(&mut self, info: ComponentInfo) -> u16 {
        assert!(info.layout.align() <= 64 && info.layout.size() <= 4096, "{}: component too large", info.name);
        assert!(info.default.len() == info.layout.size());
        assert!(crate::valid_name(info.name), "{:?} is not a usable component name", info.name);
        for f in info.fields {
            assert!(f.offset + f.kind.size() <= info.layout.size() && f.offset % f.kind.align() == 0, "{}.{}", info.name, f.name);
        }
        let hash = crate::hash_name(info.name);
        if let Some(&id) = self.by_hash.get(&hash) {
            let old = &self.infos[id as usize];
            assert!(old.name == info.name, "component name hash collision: {} / {}", old.name, info.name);
            let krate = |i: &ComponentInfo| i.module.split("::").next().unwrap_or("");
            assert!(
                old.module.is_empty() || info.module.is_empty() || krate(old) == krate(&info),
                "both {} and {} define a component {:?}; put one of them in a namespace",
                krate(old),
                krate(&info),
                info.name
            );
            if old.same_shape(&info) {
                self.infos[id as usize] = info;
            } else {
                self.migrate(id, info);
            }
            return id;
        }
        let id = self.infos.len();
        assert!(id < MAX_COMPONENTS, "too many component types (max {MAX_COMPONENTS})");
        self.infos.push(info);
        self.by_hash.insert(hash, id as u16);
        id as u16
    }

    fn migrate(&mut self, id: u16, info: ComponentInfo) {
        self.layouts += 1;
        let old = self.infos[id as usize].clone();
        let mut saved = vec![];
        for a in &self.archetypes {
            let Some(c) = a.col(id) else { continue };
            for k in &a.chunks {
                for r in 0..k.len as usize {
                    // SAFETY: r is a live row, c a valid column.
                    unsafe {
                        let e = *(k.ptr().add(a.entities_offset()) as *const Entity).add(r);
                        let p = k.ptr().add(k.offset(c) + r * old.layout.size());
                        saved.push((e, std::slice::from_raw_parts(p, old.layout.size()).to_vec()));
                    }
                }
            }
        }
        for (e, _) in &saved {
            self.remove_id(*e, id);
        }
        // The archetypes that had it are now empty; drop them from lookup so they are rebuilt.
        self.by_mask.retain(|m, _| !m.has(id));
        for a in &mut self.archetypes {
            if a.mask.has(id) {
                *a = Archetype::new(Mask::default(), &[]);
            }
        }
        for (e, bytes) in saved {
            let mut v = info.default.clone();
            for f in info.fields {
                if let Some(o) = old.fields.iter().find(|o| o.name == f.name && o.kind == f.kind) {
                    let n = f.kind.size();
                    v[f.offset..f.offset + n].copy_from_slice(&bytes[o.offset..o.offset + n]);
                }
            }
            self.infos[id as usize] = info.clone();
            self.insert_raw(e, id, &v);
        }
        self.infos[id as usize] = info;
    }

    pub fn id_of<T: Component>(&self) -> Option<u16> {
        self.by_hash.get(&T::HASH).copied()
    }
    pub fn id_by_name(&self, name: &str) -> Option<u16> {
        self.id_by_hash(crate::hash_name(name))
    }
    pub fn id_by_hash(&self, hash: u64) -> Option<u16> {
        self.by_hash.get(&hash).copied()
    }
    pub fn info(&self, id: u16) -> &ComponentInfo {
        &self.infos[id as usize]
    }
    /// Goes up when a component gets other fields. Until then, positions of fields can be kept.
    pub fn layouts(&self) -> u32 {
        self.layouts
    }
    pub fn component_count(&self) -> u16 {
        self.infos.len() as u16
    }

    // ---- entities ------------------------------------------------------------------------------

    pub(crate) fn slot(&self, e: Entity) -> Option<Slot> {
        self.slots.get(e.index as usize).copied().filter(|s| s.arch != FREE && s.generation == e.generation)
    }
    pub fn contains(&self, e: Entity) -> bool {
        self.slot(e).is_some()
    }
    /// The live entity with this index, if there is one.
    pub fn entity_at(&self, index: u32) -> Option<Entity> {
        self.slots.get(index as usize).filter(|s| s.arch != FREE).map(|s| Entity { index, generation: s.generation })
    }
    pub fn len(&self) -> usize {
        self.live as usize
    }
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    fn arch_for(&mut self, mask: Mask) -> u16 {
        if let Some(&a) = self.by_mask.get(&mask) {
            return a;
        }
        assert!(self.archetypes.len() < FREE as usize);
        self.archetypes.push(Archetype::new(mask, &self.infos));
        let a = (self.archetypes.len() - 1) as u16;
        self.by_mask.insert(mask, a);
        a
    }

    fn alloc_slot(&mut self) -> Entity {
        let slots = Arc::make_mut(&mut self.slots);
        self.live += 1;
        self.structure += 1;
        if self.free != u32::MAX {
            let index = self.free;
            let s = &mut slots[index as usize];
            self.free = s.chunk;
            Entity { index, generation: s.generation }
        } else {
            slots.push(Slot { generation: 1, chunk: 0, arch: FREE, row: 0 });
            Entity { index: slots.len() as u32 - 1, generation: 1 }
        }
    }

    fn place(&mut self, e: Entity, arch: u16) -> (u32, u16) {
        let (chunk, row) = self.archetypes[arch as usize].push(e, self.version);
        Arc::make_mut(&mut self.slots)[e.index as usize] = Slot { generation: e.generation, chunk, arch, row };
        (chunk, row)
    }

    fn unplace(&mut self, s: Slot) {
        if let Some(m) = self.archetypes[s.arch as usize].swap_remove(s.chunk, s.row, self.version) {
            let ms = &mut Arc::make_mut(&mut self.slots)[m.index as usize];
            (ms.chunk, ms.row) = (s.chunk, s.row);
        }
    }

    /// Creates an entity from a component or a tuple of components.
    pub fn spawn<B: Bundle>(&mut self, b: B) -> Entity {
        let mut mask = Mask::default();
        B::ids(self, &mut |id| mask.set(id, true));
        let arch = self.arch_for(mask);
        let e = self.alloc_slot();
        let (chunk, row) = self.place(e, arch);
        // SAFETY: the archetype has exactly the bundle's columns; rows are uninitialised POD.
        unsafe { b.write(self, arch, chunk, row) };
        e
    }

    /// Creates an entity with default values for the given component ids.
    pub fn spawn_ids(&mut self, ids: &[u16]) -> Entity {
        let mut mask = Mask::default();
        ids.iter().for_each(|&i| mask.set(i, true));
        let arch = self.arch_for(mask);
        let e = self.alloc_slot();
        let (chunk, row) = self.place(e, arch);
        for &id in ids {
            // SAFETY: column exists, row is live, default has the component's size.
            unsafe {
                let p = self.cell(arch, chunk, row, id);
                let d = &self.infos[id as usize].default;
                std::ptr::copy_nonoverlapping(d.as_ptr(), p, d.len());
            }
        }
        e
    }

    pub fn despawn(&mut self, e: Entity) -> bool {
        let Some(s) = self.slot(e) else { return false };
        self.unplace(s);
        let free = self.free;
        Arc::make_mut(&mut self.slots)[e.index as usize] =
            Slot { generation: e.generation.wrapping_add(1), chunk: free, arch: FREE, row: 0 };
        self.free = e.index;
        self.live -= 1;
        self.structure += 1;
        true
    }

    /// # Safety: the location must be live and the archetype must have component `id`.
    pub(crate) unsafe fn cell(&mut self, arch: u16, chunk: u32, row: u16, id: u16) -> *mut u8 {
        let version = self.version;
        let a = &mut self.archetypes[arch as usize];
        let n = a.cols.len();
        let c = a.col(id).unwrap();
        let size = a.cols[c].size as usize;
        let k = &mut a.chunks[chunk as usize];
        unsafe {
            let base = k.ptr_mut();
            Chunk::set_version(base, n, c, version);
            base.add(k.offset(c) + row as usize * size)
        }
    }

    /// Moves `e` to the archetype with `mask`, copying the components both have.
    fn relocate(&mut self, e: Entity, s: Slot, mask: Mask) {
        let dst = self.arch_for(mask);
        let (chunk, row) = self.archetypes[dst as usize].push(e, self.version);
        let [src, dst_a] = self.archetypes.get_disjoint_mut([s.arch as usize, dst as usize]).unwrap();
        let sk = &src.chunks[s.chunk as usize];
        let dk = &mut dst_a.chunks[chunk as usize];
        let d = dk.ptr_mut();
        for (i, col) in src.cols.iter().enumerate() {
            if let Some(j) = dst_a.cols.iter().position(|c| c.id == col.id) {
                let sz = col.size as usize;
                // SAFETY: both cells are live and `sz` bytes.
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        sk.ptr().add(sk.offset(i) + s.row as usize * sz),
                        d.add(dk.offset(j) + row as usize * sz),
                        sz,
                    )
                };
            }
        }
        self.unplace(s);
        Arc::make_mut(&mut self.slots)[e.index as usize] = Slot { generation: e.generation, chunk, arch: dst, row };
        self.structure += 1;
    }

    // ---- components ----------------------------------------------------------------------------

    pub fn insert<T: Component>(&mut self, e: Entity, v: T) -> bool {
        let id = self.register::<T>();
        // SAFETY: T is Copy; the slice covers exactly its bytes.
        self.insert_raw(e, id, unsafe { std::slice::from_raw_parts(&v as *const T as *const u8, size_of::<T>()) })
    }

    /// Adds or overwrites a component from raw bytes. False if the entity is gone.
    pub fn insert_raw(&mut self, e: Entity, id: u16, bytes: &[u8]) -> bool {
        assert_eq!(bytes.len(), self.infos[id as usize].layout.size());
        let Some(mut s) = self.slot(e) else { return false };
        let mut mask = self.archetypes[s.arch as usize].mask;
        if !mask.has(id) {
            mask.set(id, true);
            self.relocate(e, s, mask);
            s = self.slot(e).unwrap();
        }
        // SAFETY: the entity now has `id`; length checked above.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.cell(s.arch, s.chunk, s.row, id), bytes.len()) };
        true
    }

    pub fn remove<T: Component>(&mut self, e: Entity) -> bool {
        self.id_of::<T>().is_some_and(|id| self.remove_id(e, id))
    }
    pub fn remove_id(&mut self, e: Entity, id: u16) -> bool {
        let Some(s) = self.slot(e) else { return false };
        let mut mask = self.archetypes[s.arch as usize].mask;
        if !mask.has(id) {
            return false;
        }
        mask.set(id, false);
        self.relocate(e, s, mask);
        true
    }

    pub fn has<T: Component>(&self, e: Entity) -> bool {
        self.id_of::<T>().is_some_and(|id| self.has_id(e, id))
    }
    pub fn has_id(&self, e: Entity, id: u16) -> bool {
        self.slot(e).is_some_and(|s| self.archetypes[s.arch as usize].mask.has(id))
    }

    pub fn get<T: Component>(&self, e: Entity) -> Option<&T> {
        // SAFETY: register() guarantees the layout for T's id matches T.
        self.id_of::<T>().and_then(|id| self.get_raw(e, id)).map(|b| unsafe { &*(b.as_ptr() as *const T) })
    }
    pub fn get_mut<T: Component>(&mut self, e: Entity) -> Option<&mut T> {
        let id = self.id_of::<T>()?;
        // SAFETY: as in get(); &mut self guarantees exclusivity.
        self.get_raw_mut(e, id).map(|b| unsafe { &mut *(b.as_mut_ptr() as *mut T) })
    }

    pub fn get_raw(&self, e: Entity, id: u16) -> Option<&[u8]> {
        let s = self.slot(e)?;
        let a = &self.archetypes[s.arch as usize];
        let c = a.col(id)?;
        let k = &a.chunks[s.chunk as usize];
        let n = a.cols[c].size as usize;
        // SAFETY: live row, valid column.
        Some(unsafe { std::slice::from_raw_parts(k.ptr().add(k.offset(c) + s.row as usize * n), n) })
    }
    pub fn get_raw_mut(&mut self, e: Entity, id: u16) -> Option<&mut [u8]> {
        let s = self.slot(e)?;
        if !self.archetypes[s.arch as usize].mask.has(id) {
            return None;
        }
        let n = self.infos[id as usize].layout.size();
        // SAFETY: the archetype has `id`, row is live.
        Some(unsafe { std::slice::from_raw_parts_mut(self.cell(s.arch, s.chunk, s.row, id), n) })
    }

    /// Component ids on an entity, in registration order.
    pub fn components_of(&self, e: Entity) -> Vec<u16> {
        let Some(s) = self.slot(e) else { return vec![] };
        let m = self.archetypes[s.arch as usize].mask;
        (0..self.infos.len() as u16).filter(|&i| m.has(i)).collect()
    }

    pub fn entities(&self) -> Vec<Entity> {
        let mut v: Vec<Entity> = self.query::<Entity>().iter().collect();
        v.sort_unstable();
        v
    }

    /// Visits every chunk having all `ids`, passing `(rows, entities, one column pointer per id)`.
    /// This is the entry point for other languages. Columns with `write[i]` are marked changed.
    pub fn for_each_chunk(&mut self, ids: &[u16], write: &[bool], f: &mut dyn FnMut(usize, *const Entity, &[*mut u8])) {
        let version = self.version;
        for a in &mut self.archetypes {
            let Some(cols) = ids.iter().map(|&i| a.col(i)).collect::<Option<Vec<_>>>() else { continue };
            let (n, eo) = (a.cols.len(), a.entities_offset());
            for k in &mut a.chunks {
                let base = if write.contains(&true) { k.ptr_mut() } else { k.ptr() as *mut u8 };
                // SAFETY: valid columns; versions are only stamped on chunks we own exclusively.
                unsafe {
                    let ptrs: Vec<*mut u8> = cols.iter().map(|&c| base.add(k.offset(c))).collect();
                    for (i, &c) in cols.iter().enumerate() {
                        if write[i] {
                            Chunk::set_version(base, n, c, version);
                        }
                    }
                    f(k.len as usize, base.add(eo) as *const Entity, &ptrs);
                }
            }
        }
    }

    // ---- snapshots -----------------------------------------------------------------------------

    /// Captures all entities in O(chunks) without copying component data.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot { slots: self.slots.clone(), free: self.free, live: self.live, archetypes: self.archetypes.clone(), layouts: self.layouts }
    }

    /// Restores a snapshot of this world. Entity handles from that time are valid again.
    ///
    /// Does nothing and returns false if a component's layout has changed since (by hot reload): the
    /// snapshot's raw data would be misread.
    pub fn restore(&mut self, s: &Snapshot) -> bool {
        if s.layouts != self.layouts {
            return false;
        }
        self.slots = s.slots.clone();
        self.free = s.free;
        self.live = s.live;
        // Archetypes are append-only, so indices in the snapshot are a prefix of ours.
        for (i, a) in self.archetypes.iter_mut().enumerate() {
            match s.archetypes.get(i) {
                Some(o) if o.mask == a.mask => a.chunks = o.chunks.clone(),
                _ => a.chunks.clear(),
            }
        }
        self.structure += 1;
        // Stamp everything as changed: consumers cache derived data by version.
        self.version += 1;
        for k in self.archetypes.iter_mut().flat_map(|a| &mut a.chunks) {
            k.touched = self.version;
        }
        true
    }

    pub fn clear(&mut self) {
        let empty = Snapshot { slots: Arc::default(), free: u32::MAX, live: 0, archetypes: vec![], layouts: self.layouts };
        // Keep generations moving so handles into the old contents stay dead.
        let mut slots = std::mem::take(&mut self.slots);
        self.restore(&empty);
        let v = Arc::make_mut(&mut slots);
        // Backwards, so that slots are handed out in order again.
        for (i, s) in v.iter_mut().enumerate().rev() {
            let used = s.arch != FREE;
            *s = Slot { generation: s.generation.wrapping_add(used as u32), chunk: self.free, arch: FREE, row: 0 };
            self.free = i as u32;
        }
        self.slots = slots;
    }

    pub fn stats(&self) -> WorldStats {
        let mut s = WorldStats { entities: self.live as usize, archetypes: self.archetypes.len(), ..Default::default() };
        for k in self.archetypes.iter().flat_map(|a| &a.chunks) {
            s.chunks += 1;
            s.chunk_bytes += k.bytes();
            s.shared_chunks += k.is_shared() as usize;
        }
        s
    }

    // ---- resources -----------------------------------------------------------------------------

    /// Resources are keyed by type *name* rather than `TypeId`, which is not guaranteed to agree
    /// between the editor and a hot-loaded game library.
    fn res_key<T>() -> u64 {
        crate::hash_name(std::any::type_name::<T>())
    }
    pub fn insert_resource<T: Send + 'static>(&mut self, v: T) {
        unsafe fn drop_box<T>(p: *mut u8) {
            drop(unsafe { Box::from_raw(p as *mut T) })
        }
        let r = Resource {
            ptr: Box::into_raw(Box::new(v)) as *mut u8,
            drop: drop_box::<T>,
            size: size_of::<T>(),
            name: std::any::type_name::<T>(),
        };
        self.resources.insert(Self::res_key::<T>(), r);
    }
    pub fn resource<T: Send + 'static>(&self) -> Option<&T> {
        // SAFETY: name and size match what was inserted; see res_key.
        self.resources.get(&Self::res_key::<T>()).filter(|r| Self::res_ok::<T>(r)).map(|r| unsafe { &*(r.ptr as *const T) })
    }
    pub fn resource_mut<T: Send + 'static>(&mut self) -> Option<&mut T> {
        // SAFETY: as above, with exclusive access.
        self.resources.get(&Self::res_key::<T>()).filter(|r| Self::res_ok::<T>(r)).map(|r| unsafe { &mut *(r.ptr as *mut T) })
    }
    /// Gets a resource, inserting its default first if missing.
    pub fn resource_or_default<T: Send + Default + 'static>(&mut self) -> &mut T {
        if self.resource::<T>().is_none() {
            self.insert_resource(T::default());
        }
        self.resource_mut::<T>().unwrap()
    }
    /// Runs `f` with the resource temporarily taken out, so it can use the world too.
    pub fn with_resource<T: Send + 'static, R>(&mut self, f: impl FnOnce(&mut World, &mut T) -> R) -> Option<R> {
        let key = Self::res_key::<T>();
        let r = self.resources.remove(&key).filter(|r| Self::res_ok::<T>(r))?;
        // SAFETY: we own `r` for the duration of the call.
        let out = f(self, unsafe { &mut *(r.ptr as *mut T) });
        self.resources.entry(key).or_insert(r);
        Some(out)
    }
    pub fn remove_resource<T: Send + 'static>(&mut self) {
        self.resources.remove(&Self::res_key::<T>());
    }
    fn res_ok<T>(r: &Resource) -> bool {
        r.size == size_of::<T>() && r.name == std::any::type_name::<T>()
    }
}

/// A component or tuple of components that can be spawned together.
pub trait Bundle {
    fn ids(w: &mut World, f: &mut dyn FnMut(u16));
    /// # Safety: the location must be live in an archetype having all of the bundle's components.
    unsafe fn write(self, w: &mut World, arch: u16, chunk: u32, row: u16);
}
impl Bundle for () {
    fn ids(_: &mut World, _: &mut dyn FnMut(u16)) {}
    unsafe fn write(self, _: &mut World, _: u16, _: u32, _: u16) {}
}
impl<T: Component> Bundle for T {
    fn ids(w: &mut World, f: &mut dyn FnMut(u16)) {
        f(w.register::<T>())
    }
    unsafe fn write(self, w: &mut World, arch: u16, chunk: u32, row: u16) {
        let id = w.id_of::<T>().unwrap();
        unsafe { (w.cell(arch, chunk, row, id) as *mut T).write(self) }
    }
}
macro_rules! bundles { ($($t:ident),+) => {
    impl<$($t: Bundle),+> Bundle for ($($t,)+) {
        fn ids(w: &mut World, f: &mut dyn FnMut(u16)) { $($t::ids(w, f);)+ }
        #[allow(non_snake_case)]
        unsafe fn write(self, w: &mut World, arch: u16, chunk: u32, row: u16) {
            let ($($t,)+) = self;
            unsafe { $($t.write(w, arch, chunk, row);)+ }
        }
    }
} }
bundles!(A);
bundles!(A, B);
bundles!(A, B, C);
bundles!(A, B, C, D);
bundles!(A, B, C, D, E);
bundles!(A, B, C, D, E, F);
bundles!(A, B, C, D, E, F, G);
bundles!(A, B, C, D, E, F, G, H);
