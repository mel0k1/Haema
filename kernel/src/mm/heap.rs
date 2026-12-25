use core::alloc::{GlobalAlloc, Layout};

use linked_list_allocator::LockedHeap;

#[global_allocator]
static HEAP: LockedHeap = LockedHeap::empty();

pub fn init(base: u64, size: u64) {
    unsafe { HEAP.lock().init(base as *mut u8, size as usize) };
}

pub fn used() -> usize {
    HEAP.lock().used()
}

pub fn free() -> usize {
    HEAP.lock().free()
}

pub fn probe(layout: Layout) -> *mut u8 {
    unsafe { GlobalAlloc::alloc(&HEAP, layout) }
}

pub fn unprobe(ptr: *mut u8, layout: Layout) {
    unsafe { GlobalAlloc::dealloc(&HEAP, ptr, layout) }
}
