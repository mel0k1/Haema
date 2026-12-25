pub mod frame;
pub mod heap;
pub mod paging;

use core::sync::atomic::{AtomicU64, Ordering};

use x86_64::structures::paging::PageTableFlags;

use crate::handoff::Handoff;
use crate::log;

pub const HEAP_BASE: u64 = 0xffff_c900_0000_0000;
pub const HEAP_PAGES: u64 = 1024;
const STACK_BASE: u64 = 0xffff_a800_0000_0000;

static NEXT_STACK: AtomicU64 = AtomicU64::new(STACK_BASE);
static VM: spin::Mutex<Option<paging::Vm>> = spin::Mutex::new(None);

pub fn init(info: &Handoff) {
    let mut vm = paging::init(info);
    vm.map_range(
        HEAP_BASE,
        HEAP_PAGES,
        PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_EXECUTE,
    );
    heap::init(HEAP_BASE, HEAP_PAGES * 4096);
    *VM.lock() = Some(vm);
    log::puts("vm: heap mapped\n");
}

pub fn selftest() {
    let mut vm = VM.lock();
    let vm = vm.as_mut().unwrap();
    let a = vm.frames.alloc();
    let b = vm.frames.alloc();
    let c = vm.frames.alloc();
    if let (Some(a), Some(b), Some(c)) = (a, b, c) {
        vm.frames.free(b);
        let b2 = vm.frames.alloc();
        match b2 {
            Some(n) if n == b => log::puts("mm: frame reuse ok\n"),
            _ => log::puts("mm: frame reuse failed\n"),
        }
        vm.frames.free(a);
        vm.frames.free(c);
    }
    log::puts("mm: free frames ");
    log::dec64(vm.frames.free_count());
    log::putc(b'\n');
    drop(vm);
    let before = heap::used();
    let p = heap::probe(core::alloc::Layout::from_size_align(4096, 16).unwrap());
    let after = heap::used();
    if !p.is_null() && after > before {
        heap::unprobe(p, core::alloc::Layout::from_size_align(4096, 16).unwrap());
        log::puts("mm: heap release ok\n");
    } else {
        log::puts("mm: heap probe failed\n");
    }
}

pub fn alloc_stack(pages: u64) -> u64 {
    let base = NEXT_STACK.fetch_add(pages * 4096, Ordering::Relaxed);
    VM.lock()
        .as_mut()
        .unwrap()
        .map_range(
            base,
            pages,
            PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_EXECUTE,
        );
    base
}
