use core::alloc::{GlobalAlloc, Layout};

use spin::Mutex;

pub struct Heap {
    inner: Mutex<Bump>,
}

struct Bump {
    base: u64,
    end: u64,
}

#[global_allocator]
static HEAP: Heap = Heap {
    inner: Mutex::new(Bump { base: 0, end: 0 }),
};

impl Heap {
    pub fn init(base: u64, size: u64) {
        let mut b = HEAP.inner.lock();
        b.base = base;
        b.end = base + size;
    }
}

unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let mut b = self.inner.lock();
        if b.base == 0 {
            return core::ptr::null_mut();
        }
        let align = (layout.align() as u64).max(16);
        let start = (b.base + align - 1) & !(align - 1);
        let next = start + layout.size() as u64;
        if next > b.end {
            return core::ptr::null_mut();
        }
        b.base = next;
        start as *mut u8
    }

    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: Layout) {}
}
