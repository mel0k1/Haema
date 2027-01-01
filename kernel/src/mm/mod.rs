pub mod frame;
pub mod heap;
pub mod paging;

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

use x86_64::structures::paging::PageTableFlags;

use crate::handoff::Handoff;
use crate::log;

pub const HEAP_BASE: u64 = 0xffff_c900_0000_0000;
pub const HEAP_PAGES: u64 = 16384;
pub const STACK_BASE: u64 = 0xffff_a800_0000_0000;

pub const USER_CODE_BASE: u64 = 0x0000_0000_4000_0000;
pub const USER_STACK_BASE: u64 = 0x0000_0000_6000_0000;
pub const USER_TOP: u64 = 0x0000_0000_6800_0000;
pub const PAGE_IN_BASE: u64 = 0x0000_0000_5000_0000;
pub const PAGE_IN_SLOTS: u64 = 64;
pub const USER_WINDOW: u64 = 0x0000_0000_0100_0000;
pub const USTACK_PAGES: u64 = 16;

static NEXT_STACK: AtomicU64 = AtomicU64::new(STACK_BASE);
static STACK_FREE: spin::Mutex<Vec<u64>> = spin::Mutex::new(Vec::new());
static HHDM: AtomicU64 = AtomicU64::new(0);
static VM: spin::Mutex<Option<paging::Vm>> = spin::Mutex::new(None);
static CUR_ROOT: AtomicU64 = AtomicU64::new(0);
static ROOT_PCIDS: spin::Mutex<Vec<(u64, u64)>> = spin::Mutex::new(Vec::new());
static PCID_NEXT: AtomicU64 = AtomicU64::new(2);
const SHARED_CAP: usize = 32;

#[derive(Clone, Copy)]
pub struct SharedMap {
    s: u64,
    r: u64,
    va: u64,
    pages: u64,
    phys: [u64; 8],
}

impl SharedMap {
    const fn zero() -> Self {
        SharedMap {
            s: 0,
            r: 0,
            va: 0,
            pages: 0,
            phys: [0; 8],
        }
    }
}

static SHARED_MAPS: spin::Mutex<(usize, [SharedMap; SHARED_CAP])> =
    spin::Mutex::new((0, [const { SharedMap::zero() }; SHARED_CAP]));

pub const WINDOW_VA: u64 = 0xffff_b000_0000_0000;
pub const WINDOW_PAGES: usize = 32;
pub const WINDOW_RUN_PAGES: u64 = 4;
pub const WINDOW_RUN_BYTES: u64 = WINDOW_RUN_PAGES * 4096;
pub const WINDOW_RUNS: u64 = WINDOW_PAGES as u64 / WINDOW_RUN_PAGES;
static WINDOW_FRAMES: spin::Mutex<Option<[u64; WINDOW_PAGES]>> = spin::Mutex::new(None);
static WINDOW_ROOT: AtomicU64 = AtomicU64::new(0);

pub fn window_run_for(mbox: u64) -> u64 {
    if mbox == 0 {
        return 0;
    }
    ((mbox - 1) % WINDOW_RUNS) * WINDOW_RUN_BYTES
}

pub fn init(info: &Handoff) {
    let mut vm = paging::init(info);
    vm.map_range(
        HEAP_BASE,
        HEAP_PAGES,
        PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_EXECUTE,
    );
    vm.map_range(
        STACK_BASE,
        4096,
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
    let mut frames = paging::FRAMES.lock();
    let frames = frames.as_mut().expect("frames");
    let n0 = frames.free_count();
    let a = frames.alloc();
    let b = frames.alloc();
    let c = frames.alloc();
    let n1 = frames.free_count();
    match (a, b, c) {
        (Some(a), Some(b), Some(c)) if a != b && b != c && n1 + 3 == n0 => {
            frames.free(a);
            frames.free(b);
            frames.free(c);
            let n2 = frames.free_count();
            if n2 == n0 {
                log::puts("mm: frame alloc free ok\n");
            } else {
                log::puts("mm: frame free accounting failed\n");
            }
        }
        _ => log::puts("mm: frame alloc failed\n"),
    }
    log::puts("mm: free frames ");
    log::dec64(frames.free_count());
    log::putc(b'\n');
    let mut v = alloc::vec::Vec::new();
    let mut dup = false;
    for _ in 0..2000 {
        match frames.alloc() {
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
        frames.free(f);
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
    bench_cr3();
}

fn bench_cr3() {
    let root = paging::kernel_root();
    let frame = root & !0xfff;
    let n = 1000u64;
    let t0 = paging::rdtsc();
    let mut i = 0u64;
    while i < n {
        paging::cr3_write_raw(frame);
        i += 1;
    }
    let t1 = paging::rdtsc();
    log::puts_raw("bench cr3 flush ");
    log::dec_raw((t1 - t0) / n);
    log::puts_raw(" cyc\n");
    if paging::pcid_on() {
        let pcid = pcid_of(root);
        let t2 = paging::rdtsc();
        let mut j = 0u64;
        while j < n {
            paging::cr3_write_tagged(frame, pcid);
            j += 1;
        }
        let t3 = paging::rdtsc();
        log::puts_raw("bench cr3 tagged ");
        log::dec_raw((t3 - t2) / n);
        log::puts_raw(" cyc\n");
    }
}

pub fn alloc_stack(pages: u64) -> u64 {
    {
        let mut f = STACK_FREE.lock();
        if let Some(top) = f.pop() {
            let base = top - pages * 4096;
            unsafe { core::ptr::write_bytes(base as *mut u8, 0, (pages * 4096) as usize) };
            log::puts("stack: reuse\n");
            return base;
        }
    }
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

pub fn free_stack(top: u64) {
    if top >= STACK_BASE {
        STACK_FREE.lock().push(top);
    }
}

pub fn hhdm() -> u64 {
    VM.lock().as_ref().map(|_| HHDM.load(Ordering::Relaxed)).unwrap_or(0)
}

pub fn alloc_frame() -> Option<u64> {
    let mut frames = paging::FRAMES.lock();
    frames.as_mut().expect("frames").alloc()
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

pub fn hhdm_off() -> u64 {
    paging::HH.load(Ordering::Relaxed)
}

pub fn new_user_root() -> u64 {
    let root = paging::new_user_root();
    if paging::pcid_on() {
        let mut m = ROOT_PCIDS.lock();
        if PCID_NEXT.load(Ordering::Relaxed) >= 4095 {
            paging::invpcid_all();
            PCID_NEXT.store(2, Ordering::Relaxed);
            m.clear();
        }
        let pcid = PCID_NEXT.fetch_add(1, Ordering::Relaxed);
        m.push((root, pcid));
    }
    root
}

fn pcid_of(root: u64) -> u64 {
    ROOT_PCIDS
        .lock()
        .iter()
        .find(|(r, _)| *r == root)
        .map(|(_, p)| *p)
        .unwrap_or(1)
}

pub fn fork_tree(root: u64) -> u64 {
    let child = paging::new_user_root();
    paging::fork_user_tree(root, child);
    paging::switch_cr3(root);
    child
}

pub fn map_user_at_root(root: u64, va: u64, pages: u64, exec: bool) {
    paging::map_range_at_user(root, va, pages, exec);
}

pub fn translate_at(root: u64, va: u64) -> u64 {
    paging::translate_at(root, va)
}

pub fn load_root(root: u64) {
    let prev = CUR_ROOT.swap(root, Ordering::Relaxed);
    if prev != root {
        if paging::pcid_on() {
            paging::cr3_write_tagged(root, pcid_of(root));
        } else {
            paging::switch_cr3(root);
        }
    }
}

pub fn current_root() -> u64 {
    CUR_ROOT.load(Ordering::Relaxed)
}

pub fn map_phys_at_user(root: u64, va: u64, phys: u64) {
    paging::map_phys_at_user(root, va, phys);
}

pub fn cow_resolve(root: u64, va: u64) -> bool {
    paging::cow_resolve(root, va)
}

pub fn shared_page_map(sender: u64, recv: u64, va: u64, phys: &[u64; 8]) {
    let mut maps = SHARED_MAPS.lock();
    let mut i = 0;
    while i < maps.0 {
        if maps.1[i].r == recv && maps.1[i].va == va {
            let last = maps.0 - 1;
            maps.1[i] = maps.1[last];
            maps.0 -= 1;
        } else {
            i += 1;
        }
    }
    if maps.0 < SHARED_CAP {
        let n = maps.0;
        let mut e = SharedMap::zero();
        e.s = sender;
        e.r = recv;
        e.va = va;
        e.pages = 8;
        e.phys = *phys;
        maps.1[n] = e;
        maps.0 += 1;
    }
}

pub fn shared_page_apply(recv: u64, slot: u64, phys0: u64) -> bool {
    let va = PAGE_IN_BASE + slot * 4096;
    let maps = SHARED_MAPS.lock();
    let mut i = 0;
    while i < maps.0 {
        if maps.1[i].r == recv && maps.1[i].va == va && maps.1[i].phys[0] == phys0 {
            let e = maps.1[i];
            drop(maps);
            let mut k = 0usize;
            while k < 8 {
                if e.phys[k] == 0 {
                    break;
                }
                paging::map_phys_at_user(recv, va + (k as u64) * 4096, e.phys[k]);
                k += 1;
            }
            return true;
        }
        i += 1;
    }
    crate::log::puts_raw("smap: deny recv=");
    crate::log::hex_raw(recv);
    crate::log::puts_raw(" slot=");
    crate::log::dec_raw(slot);
    crate::log::puts_raw(" phys0=");
    crate::log::hex_raw(phys0);
    crate::log::puts_raw(" n=");
    crate::log::dec_raw(maps.0 as u64);
    let mut j = 0usize;
    while j < maps.0 {
        crate::log::puts_raw(" [");
        crate::log::dec_raw(j as u64);
        crate::log::puts_raw("] s=");
        crate::log::hex_raw(maps.1[j].s);
        crate::log::puts_raw(" r=");
        crate::log::hex_raw(maps.1[j].r);
        crate::log::puts_raw(" va=");
        crate::log::hex_raw(maps.1[j].va);
        crate::log::puts_raw(" p0=");
        crate::log::hex_raw(maps.1[j].phys[0]);
        j += 1;
    }
    crate::log::puts_raw("\n");
    false
}

pub fn shared_len() -> u64 {
    SHARED_MAPS.lock().0 as u64
}



pub fn free_user_tree(root: u64) {
    let mut skip: [u64; 256] = [0; 256];
    let mut ns = 0usize;
    {
        let mut maps = SHARED_MAPS.lock();
        let mut i = 0;
        while i < maps.0 {
            let e = maps.1[i];
            if e.s == root {
                let mut k = 0usize;
                while k < 8 && ns < 256 {
                    if e.phys[k] == 0 {
                        break;
                    }
                    skip[ns] = e.phys[k];
                    ns += 1;
                    k += 1;
                }
                maps.1[i].s = e.r;
                i += 1;
            } else if e.r == root {
                let last = maps.0 - 1;
                maps.1[i] = maps.1[last];
                maps.0 -= 1;
            } else {
                i += 1;
            }
        }
    }
    paging::free_user_tree(root, &skip[..ns]);
    if paging::pcid_on() {
        ROOT_PCIDS.lock().retain(|(r, _)| *r != root);
    }
}

pub fn window_init(root: u64) {
    let mut arr = [0u64; WINDOW_PAGES];
    {
        let mut frames = paging::FRAMES.lock();
        let frames = frames.as_mut().expect("frames");
        let mut i = 0usize;
        while i < WINDOW_PAGES {
            arr[i] = frames.alloc().expect("window frame");
            i += 1;
        }
    }
    let mut i = 0usize;
    while i < WINDOW_PAGES {
        paging::map_phys_at_user(root, WINDOW_VA + (i as u64) * 4096, arr[i]);
        i += 1;
    }
    *WINDOW_FRAMES.lock() = Some(arr);
    WINDOW_ROOT.store(root, Ordering::Relaxed);
}

pub fn window_teardown(root: u64) {
    if WINDOW_ROOT.load(Ordering::Relaxed) != root {
        return;
    }
    let mut frames = paging::FRAMES.lock();
    let frames = frames.as_mut().expect("frames");
    let fr = WINDOW_FRAMES.lock();
    if let Some(arr) = fr.as_ref() {
        let mut i = 0usize;
        while i < arr.len() {
            frames.free(arr[i]);
            i += 1;
        }
    }
    drop(fr);
    *WINDOW_FRAMES.lock() = None;
    WINDOW_ROOT.store(0, Ordering::Relaxed);
}

pub fn window_put(client: u64, len: u64, off: u64) {
    let hh = hhdm_off();
    let fr = WINDOW_FRAMES.lock();
    let Some(frames) = fr.as_ref() else {
        return;
    };
    let mut done = 0u64;
    let mut i = (off / 4096) as usize;
    while i < WINDOW_PAGES {
        if done >= len {
            break;
        }
        let left = len - done;
        let n = if left >= 4096 { 4096 } else { left };
        unsafe {
            core::ptr::copy_nonoverlapping(
                (client + done) as *const u8,
                (frames[i] + hh) as *mut u8,
                n as usize,
            );
        }
        done += n;
        i += 1;
    }
}

pub fn window_get(client: u64, len: u64, off: u64) {
    let hh = hhdm_off();
    let fr = WINDOW_FRAMES.lock();
    let Some(frames) = fr.as_ref() else {
        return;
    };
    let mut done = 0u64;
    let mut i = (off / 4096) as usize;
    while i < WINDOW_PAGES {
        if done >= len {
            break;
        }
        let left = len - done;
        let n = if left >= 4096 { 4096 } else { left };
        unsafe {
            core::ptr::copy_nonoverlapping(
                (frames[i] + hh) as *const u8,
                (client + done) as *mut u8,
                n as usize,
            );
        }
        done += n;
        i += 1;
    }
}

pub fn user_range_ok(ptr: u64, len: u64) -> bool {
    ptr >= USER_CODE_BASE
        && ptr < USER_TOP
        && len < USER_TOP - USER_CODE_BASE
        && ptr + len <= USER_TOP
}
