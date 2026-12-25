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
    let mut i = 0u64;
    while i < info.memmap_len() {
        let e = info.entry(i as usize);
        log::puts("mm 0x");
        log::hex64(e.base);
        log::putc(b' ');
        log::hex64(e.length);
        log::putc(b' ');
        log::hex64(e.kind);
        log::putc(b'\n');
        i += 1;
    }
    let mut sp: u64 = 0;
    unsafe { core::arch::asm!("mov {}, rsp", out(reg) sp) };
    log::puts("rsp1=0x");
    log::hex64(sp);
    log::putc(b'\n');
    let mut vm = paging::init(info);
    vm.map_range(
        HEAP_BASE,
        HEAP_PAGES,
        PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_EXECUTE,
    );
    heap::Heap::init(HEAP_BASE, HEAP_PAGES * 4096);
    *VM.lock() = Some(vm);
    log::puts("vm: heap mapped\n");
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
