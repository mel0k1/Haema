use x86_64::structures::paging::{FrameAllocator, PhysFrame, Size4KiB};
use x86_64::PhysAddr;

use crate::handoff::{Handoff, MEMMAP_USABLE};

#[derive(Clone, Copy)]
struct Region {
    base: u64,
    end: u64,
}

const MAX_REGIONS: usize = 16;

pub struct FrameAlloc {
    regions: [Option<Region>; MAX_REGIONS],
    count: usize,
    index: usize,
    cursor: u64,
}

impl FrameAlloc {
    pub fn new(info: &Handoff) -> FrameAlloc {
        let mut fa = FrameAlloc {
            regions: [None; MAX_REGIONS],
            count: 0,
            index: 0,
            cursor: 0,
        };
        for i in 0..info.memmap_len() {
            let e = info.entry(i as usize);
            if e.kind != MEMMAP_USABLE {
                continue;
            }
            let mut base = e.base.max(0x100000);
            let kphys = info.kernel_phys();
            if e.base <= kphys && e.base + e.length > kphys {
                base = base.max(kphys + 0x800000);
            }
            let base = (base + 4095) & !4095u64;
            let end = (e.base + e.length) & !4095u64;
            if base < end && fa.count < MAX_REGIONS {
                fa.regions[fa.count] = Some(Region { base, end });
                fa.count += 1;
            }
        }
        if fa.count > 0 {
            fa.cursor = fa.regions[0].unwrap().base;
        }
        fa
    }

    pub fn alloc(&mut self) -> Option<u64> {
        while self.index < self.count {
            let r = self.regions[self.index].unwrap();
            let f = (self.cursor + 4095) & !4095u64;
            if f + 4096 <= r.end {
                self.cursor = f + 4096;
                return Some(f);
            }
            self.index += 1;
            if self.index < self.count {
                self.cursor = self.regions[self.index].unwrap().base;
            }
        }
        None
    }
}

unsafe impl FrameAllocator<Size4KiB> for FrameAlloc {
    fn allocate_frame(&mut self) -> Option<PhysFrame<Size4KiB>> {
        self.alloc()
            .map(|a| PhysFrame::containing_address(PhysAddr::new(a)))
    }
}
