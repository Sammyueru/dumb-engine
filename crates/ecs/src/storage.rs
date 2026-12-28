//! Archetypes and their chunks.
//!
//! A chunk is one `Arc`ed allocation: `[offset; n][version; n][entities][column 0][column 1]...`.
//! Cloning a chunk is a refcount bump and the first write to a shared chunk copies it, so a world
//! snapshot costs only the chunks that change afterwards. Chunks start small and double up to
//! [`CHUNK_BYTES`], so a one-entity archetype does not cost a whole chunk.

use crate::{ComponentInfo, Entity};
use std::sync::Arc;

pub const CHUNK_BYTES: usize = 16 * 1024;
const MIN_ROWS: usize = 4;
/// Most component types a world can know about.
pub const MAX_COMPONENTS: usize = 512;

#[repr(C, align(64))]
#[derive(Clone, Copy)]
#[doc(hidden)]
pub struct Block([u8; 64]);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
#[doc(hidden)]
pub struct Mask([u64; MAX_COMPONENTS / 64]);
impl Mask {
    pub fn has(&self, i: u16) -> bool {
        self.0[i as usize / 64] >> (i % 64) & 1 == 1
    }
    pub fn set(&mut self, i: u16, on: bool) {
        let b = 1 << (i % 64);
        if on { self.0[i as usize / 64] |= b } else { self.0[i as usize / 64] &= !b }
    }
}

impl Mask {
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|&b| b == 0)
    }
}
impl std::ops::BitAnd for Mask {
    type Output = Mask;
    fn bitand(self, o: Mask) -> Mask {
        Mask(std::array::from_fn(|i| self.0[i] & o.0[i]))
    }
}

#[derive(Clone, Copy)]
#[doc(hidden)]
pub struct Column {
    pub id: u16,
    pub size: u32,
    pub align: u32,
}

#[derive(Clone)]
#[doc(hidden)]
pub struct Chunk {
    data: Arc<[Block]>,
    pub len: u16,
    pub cap: u16,
    /// Lower bound for every column version; lets `restore` mark chunks changed without copying.
    pub touched: u32,
}

impl Chunk {
    pub fn ptr(&self) -> *const u8 {
        self.data.as_ptr() as *const u8
    }
    /// Unshares the chunk if a snapshot still references it.
    pub fn ptr_mut(&mut self) -> *mut u8 {
        // `Arc::get_mut` also locks out weak references, which is slow, and `data` never has any. Without them
        // a count of 1 means that it is ours: `&mut self` keeps others from cloning it.
        if Arc::strong_count(&self.data) != 1 {
            self.data = Arc::from(&self.data[..]);
        }
        // Sees everything that was done with a snapshot on another thread before it let go of the chunk.
        std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
        Arc::as_ptr(&self.data) as *mut u8
    }
    pub fn bytes(&self) -> usize {
        self.data.len() * 64
    }
    pub fn is_shared(&self) -> bool {
        Arc::strong_count(&self.data) > 1
    }
    /// # Safety: `col` must be a column index of the owning archetype.
    pub unsafe fn offset(&self, col: usize) -> usize {
        unsafe { *(self.ptr() as *const u32).add(col) as usize }
    }
    /// # Safety: as [`Self::offset`]; `ncols` must be the archetype's column count.
    pub unsafe fn version(&self, ncols: usize, col: usize) -> u32 {
        unsafe { *(self.ptr() as *const u32).add(ncols + col) }.max(self.touched)
    }
    /// # Safety: `base` must come from `ptr_mut` on this chunk.
    pub unsafe fn set_version(base: *mut u8, ncols: usize, col: usize, v: u32) {
        unsafe { *(base as *mut u32).add(ncols + col) = v }
    }
}

#[derive(Clone)]
#[doc(hidden)]
pub struct Archetype {
    pub mask: Mask,
    pub cols: Vec<Column>,
    pub chunks: Vec<Chunk>,
    row_bytes: usize,
}

fn align_up(v: usize, a: usize) -> usize {
    (v + a - 1) & !(a - 1)
}

impl Archetype {
    pub fn new(mask: Mask, infos: &[ComponentInfo]) -> Self {
        let mut cols: Vec<Column> = (0..infos.len() as u16)
            .filter(|&i| mask.has(i))
            .map(|id| {
                let l = infos[id as usize].layout;
                Column { id, size: l.size() as u32, align: l.align() as u32 }
            })
            .collect();
        cols.sort_by_key(|c| std::cmp::Reverse(c.align));
        let row_bytes = size_of::<Entity>() + cols.iter().map(|c| c.size as usize).sum::<usize>();
        Archetype { mask, cols, chunks: vec![], row_bytes }
    }

    pub fn col(&self, id: u16) -> Option<usize> {
        self.cols.iter().position(|c| c.id == id)
    }

    /// Byte offset of the entity column.
    pub fn entities_offset(&self) -> usize {
        align_up(self.cols.len() * 8, 16)
    }

    fn offsets(&self, cap: usize) -> (Vec<u32>, usize) {
        let mut at = self.entities_offset() + cap * size_of::<Entity>();
        let v = self
            .cols
            .iter()
            .map(|c| {
                at = align_up(at, c.align as usize);
                let o = at as u32;
                at += cap * c.size as usize;
                o
            })
            .collect();
        (v, at)
    }

    fn new_chunk(&self, cap: usize) -> Chunk {
        let (offs, bytes) = self.offsets(cap);
        let mut data: Arc<[Block]> = std::iter::repeat_n(Block([0; 64]), bytes.div_ceil(64)).collect();
        let base = Arc::get_mut(&mut data).unwrap().as_mut_ptr() as *mut u32;
        for (i, o) in offs.iter().enumerate() {
            // SAFETY: the header holds 2 * cols u32s and the allocation is at least that big.
            unsafe { *base.add(i) = *o };
        }
        Chunk { data, len: 0, cap: cap as u16, touched: 0 }
    }

    fn full_cap(&self) -> usize {
        let pad = self.cols.len() * 16;
        (CHUNK_BYTES.saturating_sub(self.entities_offset() + pad) / self.row_bytes).clamp(1, u16::MAX as usize)
    }

    /// Reserves a row for `e` and returns its location. Component bytes are left for the caller.
    pub fn push(&mut self, e: Entity, version: u32) -> (u32, u16) {
        let full = self.full_cap();
        match self.chunks.last() {
            Some(c) if c.len < c.cap => {}
            // Grow a lone small chunk instead of adding another.
            Some(c) if (c.cap as usize) < full => {
                let mut big = self.new_chunk((c.cap as usize * 2).min(full));
                let (src, dst, len) = (c.ptr(), big.ptr_mut(), c.len as usize);
                // SAFETY: both chunks have this archetype's columns; `len` rows fit in both.
                unsafe {
                    let eo = self.entities_offset();
                    std::ptr::copy_nonoverlapping(src.add(eo), dst.add(eo), len * size_of::<Entity>());
                    for (i, col) in self.cols.iter().enumerate() {
                        std::ptr::copy_nonoverlapping(src.add(c.offset(i)), dst.add(big.offset(i)), len * col.size as usize);
                    }
                }
                big.len = c.len;
                big.touched = c.touched;
                *self.chunks.last_mut().unwrap() = big;
            }
            Some(_) => self.chunks.push(self.new_chunk(full)),
            None => self.chunks.push(self.new_chunk(MIN_ROWS.min(full))),
        }
        let ci = self.chunks.len() - 1;
        let (eo, n) = (self.entities_offset(), self.cols.len());
        let c = &mut self.chunks[ci];
        let row = c.len;
        c.len += 1;
        let base = c.ptr_mut();
        // SAFETY: row < cap.
        unsafe {
            *(base.add(eo) as *mut Entity).add(row as usize) = e;
            for i in 0..n {
                Chunk::set_version(base, n, i, version);
            }
        }
        (ci as u32, row)
    }

    /// Removes a row, filling the hole with the archetype's last row. Returns the moved entity.
    pub fn swap_remove(&mut self, chunk: u32, row: u16, version: u32) -> Option<Entity> {
        let (eo, n) = (self.entities_offset(), self.cols.len());
        let last_i = self.chunks.len() - 1;
        let last_row = self.chunks[last_i].len - 1;
        let mut moved = None;
        if (chunk as usize, row) != (last_i, last_row) {
            let mut s = self.chunks[last_i].ptr();
            let src_offs: Vec<usize> = (0..n).map(|i| unsafe { self.chunks[last_i].offset(i) }).collect();
            let dst = &mut self.chunks[chunk as usize];
            let d = dst.ptr_mut();
            if chunk as usize == last_i {
                s = d; // ptr_mut may have reallocated it
            }
            // SAFETY: both rows are live rows of this archetype and are distinct.
            unsafe {
                let e = *(s.add(eo) as *const Entity).add(last_row as usize);
                *(d.add(eo) as *mut Entity).add(row as usize) = e;
                for (i, col) in self.cols.iter().enumerate() {
                    let sz = col.size as usize;
                    std::ptr::copy_nonoverlapping(
                        s.add(src_offs[i] + last_row as usize * sz),
                        d.add(dst.offset(i) + row as usize * sz),
                        sz,
                    );
                    Chunk::set_version(d, n, i, version);
                }
                moved = Some(e);
            }
        }
        self.chunks[last_i].len -= 1;
        if self.chunks[last_i].len == 0 {
            self.chunks.pop();
        }
        moved
    }
}
