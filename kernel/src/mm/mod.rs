pub mod frame;
pub mod heap;
pub mod paging;

use core::sync::atomic::{AtomicU64, Ordering};

use x86_64::structures::paging::PageTableFlags;

use crate::handoff::Handoff;
use crate::log;

pub const HEAP_BASE: u64 = 0xffff_c900_0000_0000;
pub const HEAP_PAGES: u64 = 16384;
const STACK_BASE: u64 = 0xffff_a800_0000_0000;

pub const USER_CODE_BASE: u64 = 0x0000_0000_4000_0000;
pub const USER_STACK_BASE: u64 = 0x0000_0000_6000_0000;
pub const USER_TOP: u64 = 0x0000_0000_6800_0000;
pub const USER_WINDOW: u64 = 0x0000_0000_0100_0000;
pub const USTACK_PAGES: u64 = 16;

static NEXT_STACK: AtomicU64 = AtomicU64::new(STACK_BASE);
static HHDM: AtomicU64 = AtomicU64::new(0);
static NEXT_USER_WINDOW: AtomicU64 = AtomicU64::new(USER_CODE_BASE);
static NEXT_USTACK: AtomicU64 = AtomicU64::new(USER_STACK_BASE);
static VM: spin::Mutex<Option<paging::Vm>> = spin::Mutex::new(None);

pub fn init(info: &Handoff) {
    let mut vm = paging::init(info);
    vm.map_range(
        HEAP_BASE,
        HEAP_PAGES,
        PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_EXECUTE,
    );
    heap::init(HEAP_BASE, HEAP_PAGES * 4096);
    HHDM.store(info.hhdm_offset(), Ordering::Relaxed);
    *VM.lock() = Some(vm);
    log::puts("vm: heap mapped\n");
}

pub fn selftest() {
    let mut vm = VM.lock();
    let vm = vm.as_mut().unwrap();
    let n0 = vm.frames.free_count();
    let a = vm.frames.alloc();
    let b = vm.frames.alloc();
    let c = vm.frames.alloc();
    let n1 = vm.frames.free_count();
    match (a, b, c) {
        (Some(a), Some(b), Some(c)) if a != b && b != c && n1 + 3 == n0 => {
            vm.frames.free(a);
            vm.frames.free(b);
            vm.frames.free(c);
            let n2 = vm.frames.free_count();
            if n2 == n0 {
                log::puts("mm: frame alloc free ok\n");
            } else {
                log::puts("mm: frame free accounting failed\n");
            }
        }
        _ => log::puts("mm: frame alloc failed\n"),
    }
    log::puts("mm: free frames ");
    log::dec64(vm.frames.free_count());
    log::putc(b'\n');
    let mut v = alloc::vec::Vec::new();
    let mut dup = false;
    for _ in 0..2000 {
        match vm.frames.alloc() {
            Some(f) => {
                if v.contains(&f) {
                    dup = true;
                }
                v.push(f);
            }
            None => {
                dup = true;
                break;
            }
        }
    }
    if dup {
        log::puts("mm: bitmap dup\n");
    } else {
        log::puts("mm: bitmap unique ok\n");
    }
    for f in v.drain(..) {
        vm.frames.free(f);
    }
    let before = heap::used();
    log::puts("mm: h1 ");
    log::dec64(before as u64);
    log::putc(b'\n');
    let p = heap::probe(core::alloc::Layout::from_size_align(4096, 16).unwrap());
    log::puts("mm: h2\n");
    let after = heap::used();
    log::puts("mm: h3\n");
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

pub fn hhdm() -> u64 {
    VM.lock().as_ref().map(|_| HHDM.load(Ordering::Relaxed)).unwrap_or(0)
}

pub fn alloc_frame() -> Option<u64> {
    VM.lock().as_mut().unwrap().frames.alloc()
}

pub fn translate_va(va: u64) -> u64 {
    VM.lock().as_mut().unwrap().translate_va(va)
}

pub fn remap_mmio(va: u64, phys: u64) {
    VM.lock().as_mut().unwrap().remap(va, phys);
}

pub fn map_mmio(va: u64, phys: u64) {
    VM.lock().as_mut().unwrap().map_frame(
        va,
        phys,
        PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_CACHE,
    );
}

pub fn unmap_page(va: u64) {
    VM.lock().as_mut().unwrap().unmap_page(va);
}

pub fn map_user_at(va: u64, pages: u64, exec: bool) {
    let mut flags =
        PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::USER_ACCESSIBLE;
    if !exec {
        flags |= PageTableFlags::NO_EXECUTE;
    }
    VM.lock().as_mut().unwrap().map_range(va, pages, flags);
}

pub fn reserve_window() -> u64 {
    NEXT_USER_WINDOW.fetch_add(USER_WINDOW, Ordering::Relaxed)
}

pub fn alloc_ustack() -> u64 {
    let base = NEXT_USTACK.fetch_add(USTACK_PAGES * 4096, Ordering::Relaxed);
    map_user_at(base, USTACK_PAGES, false);
    base
}

pub fn user_range_ok(ptr: u64, len: u64) -> bool {
    ptr >= USER_CODE_BASE
        && ptr < USER_TOP
        && len < USER_TOP - USER_CODE_BASE
        && ptr + len <= USER_TOP
}
