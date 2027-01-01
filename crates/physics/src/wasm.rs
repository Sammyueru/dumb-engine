//! Memory for the C library in `wasm/`, which the web has none of. A header before each block keeps its
//! size and alignment, since `free` gets neither.

use std::alloc::{Layout, alloc, dealloc};

const HEADER: usize = 16;

/// SAFETY: C calls these like malloc and free. The header holds the layout that `alloc` was given, and
/// is placed so that the block after it keeps the alignment that was asked for.
#[unsafe(no_mangle)]
unsafe extern "C" fn dumb_wasm_alloc(size: usize, align: usize) -> *mut u8 {
    let align = align.max(HEADER).next_power_of_two();
    let Some(total) = size.checked_add(align) else { return std::ptr::null_mut() };
    let Ok(layout) = Layout::from_size_align(total, align) else { return std::ptr::null_mut() };
    // SAFETY: the layout is not empty.
    let base = unsafe { alloc(layout) };
    if base.is_null() {
        return base;
    }
    // SAFETY: align >= HEADER, so both words fit in front of the block, inside the allocation.
    unsafe {
        let p = base.add(align);
        p.cast::<usize>().sub(1).write(total);
        p.cast::<usize>().sub(2).write(align);
        p
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dumb_wasm_free(p: *mut u8) {
    if p.is_null() {
        return;
    }
    // SAFETY: p came from dumb_wasm_alloc, which wrote both words in front of it.
    unsafe {
        let (total, align) = (p.cast::<usize>().sub(1).read(), p.cast::<usize>().sub(2).read());
        dealloc(p.sub(align), Layout::from_size_align_unchecked(total, align));
    }
}
