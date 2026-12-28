use x86_64::registers::control::Cr3;
use x86_64::structures::paging::{
    Mapper, OffsetPageTable, Page, PageTable, PageTableFlags, PhysFrame, Size4KiB,
};
use x86_64::{PhysAddr, VirtAddr};

use super::frame::{self, FrameAlloc};
use crate::handoff::Handoff;

pub struct Vm {
    pub mapper: OffsetPageTable<'static>,
    pub frames: FrameAlloc,
}

pub fn init(info: &Handoff) -> Vm {
    let hhdm = info.hhdm_offset();
    let (l4_frame, _) = Cr3::read();
    let l4_phys = l4_frame.start_address().as_u64();
    let l4: &'static mut PageTable =
        unsafe { &mut *((l4_phys + hhdm) as *mut PageTable) };
    let mapper = unsafe { OffsetPageTable::new(l4, VirtAddr::new(hhdm)) };
    let frames = FrameAlloc::new(info);
    frame::reserve_tables(l4_phys, hhdm);
    Vm { mapper, frames }
}

impl Vm {
    pub fn map_range(&mut self, base: u64, pages: u64, flags: PageTableFlags) {
        for i in 0..pages {
            let page: Page<Size4KiB> = Page::containing_address(VirtAddr::new(base + i * 4096));
            let frame = match self.frames.alloc() {
                Some(a) => PhysFrame::containing_address(PhysAddr::new(a)),
                None => panic!("out of frames"),
            };
            unsafe { self.mapper.map_to(page, frame, flags, &mut self.frames) }
                .expect("map_to failed")
                .flush();
        }
    }

    pub fn remap(&mut self, va: u64, phys: u64) {
        self.unmap_page(va);
        self.map_frame(
            va,
            phys,
            PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_CACHE,
        );
    }

    pub fn map_frame(&mut self, va: u64, phys: u64, flags: PageTableFlags) {
        let page: Page<Size4KiB> = Page::containing_address(VirtAddr::new(va));
        let frame = PhysFrame::containing_address(PhysAddr::new(phys));
        let existing = unsafe { self.mapper.translate_page(page).ok() };
        if existing == Some(frame) {
            let _ = unsafe { self.mapper.update_flags(page, flags) };
            return;
        }
        if existing.is_some() {
            self.unmap_page(va);
        }
        unsafe { self.mapper.map_to(page, frame, flags, &mut self.frames) }
            .expect("map_frame failed")
            .flush();
    }

    pub fn translate_va(&mut self, va: u64) -> u64 {
        let page: Page<Size4KiB> = Page::containing_address(VirtAddr::new(va));
        unsafe { self.mapper.translate_page(page).map(|f| f.start_address().as_u64()).unwrap_or(0) }
    }

    pub fn unmap_page(&mut self, va: u64) {
        let page: Page<Size4KiB> = Page::containing_address(VirtAddr::new(va));
        unsafe {
            if let Ok((_, flush)) = self.mapper.unmap(page) {
                flush.flush();
            }
        }
    }
}
