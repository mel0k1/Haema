use x86_64::registers::control::{Cr3, Cr3Flags};
use x86_64::structures::paging::{
    Mapper, OffsetPageTable, Page, PageTable, PageTableFlags, PhysFrame, Size4KiB, Size2MiB,
};
use x86_64::{PhysAddr, VirtAddr};

use super::frame::{self, FrameAlloc};
use crate::handoff::Handoff;

pub struct Vm {
    pub mapper: OffsetPageTable<'static>,
    pub frames: FrameAlloc,
}

pub const KERNEL_MAP_BYTES: u64 = 0x800000;

fn flags_rw() -> PageTableFlags {
    PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::GLOBAL
}

fn flags_rwx() -> PageTableFlags {
    flags_rw()
}

fn flags_hhdm() -> PageTableFlags {
    flags_rw() | PageTableFlags::NO_EXECUTE
}

pub fn build_root(info: &Handoff, frames: &mut FrameAlloc, hhdm: u64) -> u64 {
    let l4_phys = frames.alloc().expect("root l4");
    unsafe { core::ptr::write_bytes((l4_phys + hhdm) as *mut PageTable, 0, 1) };
    let root = unsafe { &mut *((l4_phys + hhdm) as *mut PageTable) };
    let kphys = info.kernel_phys();
    let kvirt = info.kernel_virt();
    for i in 0..(KERNEL_MAP_BYTES / 4096) {
        map_page4(root, kvirt + i * 4096, kphys + i * 4096, flags_rwx(), frames, hhdm);
    }
    for i in 0..16u64 {
        let va = current_stack_va() - i * 4096;
        let Some(phys) = raw_translate(info, hhdm, va) else {
            continue;
        };
        map_page4(root, va & !0xfff, phys & !0xfff, flags_rw(), frames, hhdm);
    }
    for i in 0..512u64 {
        map_huge2m(root, hhdm + i * 0x20_0000, i * 0x20_0000, flags_hhdm(), frames, hhdm);
    }
    l4_phys
}

fn current_stack_va() -> u64 {
    let probe: u64 = 0;
    (&probe as *const u64) as u64
}

fn ensure_child(
    parent: &mut PageTable,
    idx: usize,
    flags: PageTableFlags,
    frames: &mut FrameAlloc,
    hhdm: u64,
) -> &'static mut PageTable {
    let entry = &mut parent[idx];
    if entry.flags().contains(PageTableFlags::PRESENT) {
        let phys = entry.addr().as_u64();
        return unsafe { &mut *((phys + hhdm) as *mut PageTable) };
    }
    let phys = frames.alloc().expect("table frame");
    unsafe { core::ptr::write_bytes((phys + hhdm) as *mut PageTable, 0, 1) };
    entry.set_addr(PhysAddr::new(phys), flags);
    unsafe { &mut *((phys + hhdm) as *mut PageTable) }
}

fn map_page4(
    root: &mut PageTable,
    va: u64,
    phys: u64,
    flags: PageTableFlags,
    frames: &mut FrameAlloc,
    hhdm: u64,
) {
    let p = Page::containing_address(VirtAddr::new(va));
    let l3 = ensure_child(root, p.p4_index().into(), flags_rw(), frames, hhdm);
    let l2 = ensure_child(l3, p.p3_index().into(), flags_rw(), frames, hhdm);
    let l1 = ensure_child(l2, p.p2_index().into(), flags_rw(), frames, hhdm);
    l1[p.p1_index()].set_addr(PhysAddr::new(phys), flags);
}

fn map_huge2m(
    root: &mut PageTable,
    va: u64,
    phys: u64,
    flags: PageTableFlags,
    frames: &mut FrameAlloc,
    hhdm: u64,
) {
    let p = Page::<Size2MiB>::containing_address(VirtAddr::new(va));
    let l3 = ensure_child(root, p.p4_index().into(), flags_rw(), frames, hhdm);
    let l2 = ensure_child(l3, p.p3_index().into(), flags_rw(), frames, hhdm);
    let entry = &mut l2[p.p2_index()];
    entry.set_addr(PhysAddr::new(phys), flags | PageTableFlags::HUGE_PAGE);
}

fn raw_translate(_info: &Handoff, hhdm: u64, va: u64) -> Option<u64> {
    let old = Cr3::read().0.start_address().as_u64();
    let i4 = ((va >> 39) & 0x1ff) as usize;
    let i3 = ((va >> 30) & 0x1ff) as usize;
    let i2 = ((va >> 21) & 0x1ff) as usize;
    let i1 = ((va >> 12) & 0x1ff) as usize;
    let read = |phys: u64, idx: usize| -> Option<(u64, bool)> {
        let e = &unsafe { ((phys + hhdm) as *const PageTable).as_ref()? }[idx];
        if !e.flags().contains(PageTableFlags::PRESENT) {
            return None;
        }
        Some((e.addr().as_u64(), e.flags().contains(PageTableFlags::HUGE_PAGE)))
    };
    let (l3, huge) = read(old, i4)?;
    if huge {
        return Some((l3 & !0x3fff_ffff) + (va & 0x3fff_ffff));
    }
    let (l2, huge) = read(l3, i3)?;
    if huge {
        return Some((l2 & !0x1f_ffff) + (va & 0x1f_ffff));
    }
    let (l1, huge) = read(l2, i2)?;
    if huge {
        return Some((l1 & !0xfff) + (va & 0xfff));
    }
    let (l0, _) = read(l1, i1)?;
    Some(l0 + (va & 0xfff))
}

pub fn switch_cr3(new_l4: u64) {
    let frame = PhysFrame::<Size4KiB>::containing_address(PhysAddr::new(new_l4));
    unsafe { Cr3::write(frame, Cr3Flags::empty()) };
}

pub fn init(info: &Handoff) -> Vm {
    let hhdm = info.hhdm_offset();
    crate::handoff::snapshot(info);
    let mut frames = FrameAlloc::new(info);
    let new_l4 = build_root(info, &mut frames, hhdm);
    switch_cr3(new_l4);
    frame::reserve_tables(new_l4, hhdm);
    for i in 0..crate::handoff::modules_snap_len() as usize {
        let m = crate::handoff::module_snap(i);
        let phys = if m.addr >= hhdm { m.addr - hhdm } else { m.addr };
        frame::reserve_range(phys, m.size);
    }
    let l4: &'static mut PageTable =
        unsafe { &mut *((new_l4 + hhdm) as *mut PageTable) };
    let mapper = unsafe { OffsetPageTable::new(l4, VirtAddr::new(hhdm)) };
    Vm { mapper, frames }
}

impl Vm {
    pub fn map_range(&mut self, base: u64, pages: u64, flags: PageTableFlags) {
        for i in 0..pages {
            let page: Page<Size4KiB> = Page::containing_address(VirtAddr::new(base + i * 4096));
            if unsafe { self.mapper.translate_page(page) }.is_ok() {
                let _ = unsafe { self.mapper.update_flags(page, flags) };
                continue;
            }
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
