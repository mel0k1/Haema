use x86_64::registers::control::Cr3;
use x86_64::structures::paging::{
    Mapper, OffsetPageTable, Page, PageTable, PageTableFlags, PhysFrame, Size4KiB,
};
use x86_64::{PhysAddr, VirtAddr};

use super::frame::FrameAlloc;
use crate::handoff::Handoff;

pub struct Vm {
    pub mapper: OffsetPageTable<'static>,
    pub frames: FrameAlloc,
}

pub fn init(info: &Handoff) -> Vm {
    let mut sp: u64 = 0;
    unsafe { core::arch::asm!("mov {}, rsp", out(reg) sp) };
    crate::log::puts("rsp2=0x");
    crate::log::hex64(sp);
    crate::log::putc(b'\n');
    let hhdm = info.hhdm_offset();
    let (l4_frame, _) = Cr3::read();
    let l4_phys = l4_frame.start_address().as_u64();
    let l4: &'static mut PageTable =
        unsafe { &mut *((l4_phys + hhdm) as *mut PageTable) };
    let mapper = unsafe { OffsetPageTable::new(l4, VirtAddr::new(hhdm)) };
    let mut sp2: u64 = 0;
    unsafe { core::arch::asm!("mov {}, rsp", out(reg) sp2) };
    crate::log::puts("rsp3=0x");
    crate::log::hex64(sp2);
    crate::log::putc(b'\n');
    let frames = FrameAlloc::new(info);
    Vm { mapper, frames }
}

impl Vm {
    pub fn map_range(&mut self, base: u64, pages: u64, flags: PageTableFlags) {
        for i in 0..pages {
            let page: Page<Size4KiB> = Page::containing_address(VirtAddr::new(base + i * 4096));
            let frame = match self.frames.alloc() {
                Some(a) => {
                    if i < 8 {
                        crate::log::puts("fr ");
                        crate::log::hex64(i);
                        crate::log::putc(b' ');
                        crate::log::hex64(a);
                        crate::log::putc(b'\n');
                    }
                    PhysFrame::containing_address(PhysAddr::new(a))
                }
                None => panic!("out of frames"),
            };
            unsafe { self.mapper.map_to(page, frame, flags, &mut self.frames) }
                .expect("map_to failed")
                .flush();
        }
    }
}
