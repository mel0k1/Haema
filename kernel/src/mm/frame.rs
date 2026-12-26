use core::sync::atomic::{AtomicU64, Ordering};

use x86_64::structures::paging::{FrameAllocator, PhysFrame, Size4KiB};
use x86_64::PhysAddr;

use crate::handoff::{Handoff, MEMMAP_USABLE};

const WORDS: usize = 8192;
const FRAME: u64 = 4096;
const KERNEL_RESERVE: u64 = 0x800000;

static BITS: [AtomicU64; WORDS] = [const { AtomicU64::new(0) }; WORDS];
static CURSOR: AtomicU64 = AtomicU64::new(0);
static TOP: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct Region {
    base: u64,
    end: u64,
}

const MAX_REGIONS: usize = 16;

fn mark_used(frame: u64) {
    let idx = frame / FRAME;
    if idx >= (WORDS * 64) as u64 {
        return;
    }
    BITS[(idx / 64) as usize].fetch_or(1u64 << (idx % 64), Ordering::Relaxed);
}

fn mark_free(frame: u64) {
    let idx = frame / FRAME;
    if idx >= (WORDS * 64) as u64 {
        return;
    }
    BITS[(idx / 64) as usize].fetch_and(!(1u64 << (idx % 64)), Ordering::Relaxed);
}

fn is_used(frame: u64) -> bool {
    let idx = frame / FRAME;
    if idx >= (WORDS * 64) as u64 {
        return true;
    }
    BITS[(idx / 64) as usize].load(Ordering::Relaxed) & (1u64 << (idx % 64)) != 0
}

pub struct FrameAlloc;

impl FrameAlloc {
    pub fn new(info: &Handoff) -> FrameAlloc {
        let mut regions: [Option<Region>; MAX_REGIONS] = [None; MAX_REGIONS];
        let mut count = 0usize;
        let mut top = 0u64;
        for i in 0..info.memmap_len() {
            let e = info.entry(i as usize);
            if e.kind != MEMMAP_USABLE {
                continue;
            }
            let base = ((e.base + FRAME - 1) & !(FRAME - 1)).max(FRAME);
            let end = (e.base + e.length) & !(FRAME - 1);
            if base < end && count < MAX_REGIONS {
                regions[count] = Some(Region { base, end });
                count += 1;
                if end > top {
                    top = end;
                }
            }
        }
        let usable_frames = top / FRAME;
        for w in 0..WORDS.min(((usable_frames + 63) / 64) as usize) {
            BITS[w].store(u64::MAX, Ordering::Relaxed);
        }
        let kphys = info.kernel_phys();
        for r in regions[..count].iter().flatten() {
            let mut f = r.base;
            while f < r.end {
                if f >= kphys && f < kphys + KERNEL_RESERVE {
                    f += FRAME;
                    continue;
                }
                mark_free(f);
                f += FRAME;
            }
        }
        // Reserve every frame Limine reports as not-usable (kernel, modules,
        // reclaimable boot memory): the module ELF images stay mapped in RAM
        // and are read later by elf::spawn_image, so handing those frames out
        // to stacks or user images silently corrupts both.
        for i in 0..info.memmap_len() {
            let e = info.entry(i as usize);
            if e.kind == MEMMAP_USABLE {
                continue;
            }
            let base = e.base & !(FRAME - 1);
            let end = (e.base + e.length + FRAME - 1) & !(FRAME - 1);
            let mut f = base;
            while f < end {
                mark_used(f);
                f += FRAME;
            }
        }
        TOP.store(top, Ordering::Relaxed);
        CURSOR.store(0, Ordering::Relaxed);
        FrameAlloc
    }

    pub fn alloc(&mut self) -> Option<u64> {
        let total = (TOP.load(Ordering::Relaxed) / FRAME) as usize;
        let words = total.div_ceil(64);
        let start = (CURSOR.load(Ordering::Relaxed) as usize) % words.max(1);
        for off in 0..words {
            let w = (start + off) % words;
            let mut bits = BITS[w].load(Ordering::Relaxed);
            while bits != u64::MAX {
                let bit = (!bits).trailing_zeros() as u64;
                let mask = 1u64 << bit;
                match BITS[w].compare_exchange_weak(
                    bits,
                    bits | mask,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => {
                        let idx = w as u64 * 64 + bit;
                        CURSOR.store(idx, Ordering::Relaxed);
                        return Some(idx * FRAME);
                    }
                    Err(b) => bits = b,
                }
            }
        }
        None
    }

    pub fn free(&mut self, frame: u64) {
        if frame % FRAME != 0 {
            return;
        }
        if frame < FRAME || frame >= TOP.load(Ordering::Relaxed) {
            return;
        }
        if is_used(frame) {
            mark_free(frame);
        }
    }

    pub fn free_count(&self) -> u64 {
        let total = (TOP.load(Ordering::Relaxed) / FRAME) as usize;
        let words = total.div_ceil(64);
        let mut n = 0u64;
        for w in BITS.iter().take(words) {
            n += (!w.load(Ordering::Relaxed)).count_ones() as u64;
        }
        n
    }
}

fn table_frame(e: u64) -> u64 {
    e & 0x000f_ffff_ffff_f000
}

fn walk_level(table_phys: u64, hhdm: u64, leaf_ok: bool) {
    mark_used(table_phys);
    let t = (table_phys + hhdm) as *const u64;
    for i in 0..512usize {
        let e = unsafe { core::ptr::read(t.add(i)) };
        if e & 1 == 0 {
            continue;
        }
        if e & 0x80 != 0 {
            continue;
        }
        let next = table_frame(e);
        if next == 0 {
            continue;
        }
        if leaf_ok {
            mark_used(next);
        } else {
            walk_level(next, hhdm, true);
        }
    }
}

pub fn reserve_tables(cr3: u64, hhdm: u64) {
    let l4 = (cr3 + hhdm) as *const u64;
    mark_used(cr3);
    for i in 0..512usize {
        let e = unsafe { core::ptr::read(l4.add(i)) };
        if e & 1 == 0 {
            continue;
        }
        let l3 = table_frame(e);
        if l3 == 0 {
            continue;
        }
        walk_level(l3, hhdm, false);
    }
}

unsafe impl FrameAllocator<Size4KiB> for FrameAlloc {
    fn allocate_frame(&mut self) -> Option<PhysFrame<Size4KiB>> {
        self.alloc()
            .map(|a| PhysFrame::containing_address(PhysAddr::new(a)))
    }
}
