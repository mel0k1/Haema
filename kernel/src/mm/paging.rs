use core::sync::atomic::{AtomicU64, Ordering};
use x86_64::registers::control::{Cr3, Cr3Flags};
use x86_64::structures::paging::{
    Mapper, OffsetPageTable, Page, PageTable, PageTableFlags, PhysFrame, Size4KiB, Size2MiB,
};
use x86_64::{PhysAddr, VirtAddr};

use super::frame::{self, FrameAlloc};
use crate::handoff::Handoff;
use spin::Mutex;

pub struct Vm {
    pub mapper: OffsetPageTable<'static>,
}

pub static FRAMES: Mutex<Option<FrameAlloc>> = Mutex::new(None);
static KERNEL_ROOT: AtomicU64 = AtomicU64::new(0);
pub static HH: AtomicU64 = AtomicU64::new(0);
static PCIDE: AtomicU64 = AtomicU64::new(0);

pub const KERNEL_MAP_BYTES: u64 = 0x800000;

fn flags_rw() -> PageTableFlags {
    PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::GLOBAL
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
    map_kernel_image(root, kphys, kvirt, info.kernel_file_ptr(), frames, hhdm);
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

fn kread8(a: u64) -> u8 {
    unsafe { core::ptr::read(a as *const u8) }
}

fn kread16(a: u64) -> u16 {
    unsafe { core::ptr::read(a as *const u16) }
}

fn kread32(a: u64) -> u32 {
    unsafe { core::ptr::read(a as *const u32) }
}

fn kread64(a: u64) -> u64 {
    unsafe { core::ptr::read(a as *const u64) }
}

fn kernel_seg_flags(f: u32) -> PageTableFlags {
    let mut fl = PageTableFlags::PRESENT | PageTableFlags::GLOBAL;
    if f & 2 != 0 {
        fl |= PageTableFlags::WRITABLE;
    }
    if f & 1 == 0 {
        fl |= PageTableFlags::NO_EXECUTE;
    }
    fl
}

fn map_kernel_image(
    root: &mut PageTable,
    kphys: u64,
    kvirt: u64,
    file_ptr: u64,
    frames: &mut FrameAlloc,
    hhdm: u64,
) {
    let pages = (KERNEL_MAP_BYTES / 4096) as usize;
    let mut covered = [0u8; KERNEL_MAP_BYTES as usize / 4096];
    let mut segs = 0usize;
    let base = if kread32(file_ptr) == 0x464c457f
        && kread8(file_ptr + 4) == 2
        && kread16(file_ptr + 20) != 0
    {
        file_ptr
    } else {
        0
    };
    if base != 0 {
        let phoff = kread64(base + 32);
        let phentsize = kread16(base + 54) as u64;
        let phnum = kread16(base + 56) as u64;
        if phentsize == 56 && phnum > 0 && phnum <= 32 {
            for i in 0..phnum {
                let ph = base + phoff + i * phentsize;
                if kread32(ph) != 1 {
                    continue;
                }
                let p_va = kread64(ph + 16);
                let p_memsz = kread64(ph + 40);
                if p_memsz == 0 {
                    continue;
                }
                let flags = kernel_seg_flags(kread32(ph + 4));
                let start = p_va & !4095;
                let end = (p_va + p_memsz + 4095) & !4095;
                let mut va = start;
                while va < end {
                    if va >= kvirt && va < kvirt + KERNEL_MAP_BYTES {
                        let idx = ((va - kvirt) / 4096) as usize;
                        if covered[idx] == 0 {
                            covered[idx] = 1;
                            map_page4(root, va, kphys + (va - kvirt), flags, frames, hhdm);
                        }
                    }
                    va += 4096;
                }
                segs += 1;
            }
        }
    }
    if segs == 0 {
        for i in 0..pages {
            let va = kvirt + (i as u64) * 4096;
            map_page4(root, va, kphys + (i as u64) * 4096, flags_rw(), frames, hhdm);
        }
        crate::log::puts_raw("kernel wx fallback hdr 0x");
        crate::log::hex_raw(kread32(file_ptr) as u64);
        crate::log::rawc(b'\n');
    } else {
        for i in 0..pages {
            if covered[i] == 0 {
                let va = kvirt + (i as u64) * 4096;
                map_page4(
                    root,
                    va,
                    kphys + (i as u64) * 4096,
                    PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::GLOBAL | PageTableFlags::NO_EXECUTE,
                    frames,
                    hhdm,
                );
            }
        }
        crate::log::puts_raw("kernel wx segs ");
        crate::log::dec_raw(segs as u64);
        crate::log::rawc(b'\n');
    }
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

pub fn cr3_write_raw(v: u64) {
    unsafe { core::arch::asm!("mov cr3, {}", in(reg) v, options(nomem)) };
}

pub fn pcid_supported() -> bool {
    let c: u32;
    unsafe {
        core::arch::asm!(
            "push rbx",
            "mov eax, 1",
            "cpuid",
            "pop rbx",
            out("ecx") c,
            lateout("eax") _,
            lateout("edx") _,
            options(nomem, nostack)
        );
    }
    c & (1 << 17) != 0
}

pub fn pcid_on() -> bool {
    PCIDE.load(Ordering::Relaxed) != 0
}

pub fn enable_pcid() {
    if !pcid_supported() {
        crate::log::puts_raw("pcid: off\n");
        return;
    }
    let mut cr4: u64;
    unsafe { core::arch::asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack)) };
    if cr4 & (1 << 17) == 0 {
        cr4 |= 1 << 17;
        unsafe { core::arch::asm!("mov cr4, {}", in(reg) cr4, options(nomem)) };
    }
    PCIDE.store(1, Ordering::Relaxed);
    crate::log::puts_raw("pcid: on\n");
}

pub fn cr3_write_tagged(frame: u64, pcid: u64) {
    cr3_write_raw(frame | (pcid & 0xfff) | (1u64 << 63));
}

pub fn invpcid_all() {
    let desc = [0u64, 0u64];
    unsafe {
        core::arch::asm!(
            "mov rax, 2",
            "invpcid rax, [rcx]",
            in("rcx") desc.as_ptr() as u64,
            options(nostack)
        );
    }
}


pub fn set_leaf_at(root: u64, va: u64, phys: u64, flags: PageTableFlags) {
    let hh = HH.load(Ordering::Relaxed);
    let i4 = ((va >> 39) & 0x1ff) as usize;
    let i3 = ((va >> 30) & 0x1ff) as usize;
    let i2 = ((va >> 21) & 0x1ff) as usize;
    let i1 = ((va >> 12) & 0x1ff) as usize;
    let read = |p: u64, idx: usize| -> Option<u64> {
        let e = unsafe { ((p + hh) as *const u64).add(idx).read_volatile() };
        if e & 1 == 0 {
            return None;
        }
        Some(e & 0x000f_ffff_ffff_f000)
    };
    let Some(l3) = read(root, i4) else {
        return;
    };
    let Some(l2) = read(l3, i3) else {
        return;
    };
    let Some(l1) = read(l2, i2) else {
        return;
    };
    unsafe { ((l1 + hh) as *mut u64).add(i1).write_volatile(phys | flags.bits()) };
}

pub fn unmap_page_at(root: u64, va: u64) {
    let hh = HH.load(Ordering::Relaxed);
    let i4 = ((va >> 39) & 0x1ff) as usize;
    let i3 = ((va >> 30) & 0x1ff) as usize;
    let i2 = ((va >> 21) & 0x1ff) as usize;
    let i1 = ((va >> 12) & 0x1ff) as usize;
    let read = |phys: u64, idx: usize| -> Option<u64> {
        let e = unsafe { ((phys + hh) as *const u64).add(idx).read_volatile() };
        if e & 1 == 0 {
            return None;
        }
        Some(e & 0x000f_ffff_ffff_f000)
    };
    let Some(l3) = read(root, i4) else {
        return;
    };
    let Some(l2) = read(l3, i3) else {
        return;
    };
    let Some(l1) = read(l2, i2) else {
        return;
    };
    unsafe { ((l1 + hh) as *mut u64).add(i1).write_volatile(0) };
}

pub fn rdtsc() -> u64 {
    let lo: u32;
    let hi: u32;
    unsafe { core::arch::asm!("rdtsc", out("eax") lo, out("edx") hi, options(nomem, nostack)) };
    ((hi as u64) << 32) | lo as u64
}

pub fn kernel_root() -> u64 {
    KERNEL_ROOT.load(Ordering::Relaxed)
}

pub fn init(info: &Handoff) -> Vm {
    let hhdm = info.hhdm_offset();
    crate::handoff::snapshot(info);
    let mut frames = FrameAlloc::new(info);
    let new_l4 = build_root(info, &mut frames, hhdm);
    switch_cr3(new_l4);
    enable_pcid();
    frame::reserve_tables(new_l4, hhdm);
    for i in 0..crate::handoff::modules_snap_len() as usize {
        let m = crate::handoff::module_snap(i);
        let phys = if m.addr >= hhdm { m.addr - hhdm } else { m.addr };
        frame::reserve_range(phys, m.size);
    }
    *FRAMES.lock() = Some(frames);
    KERNEL_ROOT.store(new_l4, Ordering::Relaxed);
    HH.store(hhdm, Ordering::Relaxed);
    let l4: &'static mut PageTable =
        unsafe { &mut *((new_l4 + hhdm) as *mut PageTable) };
    let mapper = unsafe { OffsetPageTable::new(l4, VirtAddr::new(hhdm)) };
    Vm { mapper }
}

impl Vm {
    pub fn map_range(&mut self, base: u64, pages: u64, flags: PageTableFlags) {
        for i in 0..pages {
            let page: Page<Size4KiB> = Page::containing_address(VirtAddr::new(base + i * 4096));
            if unsafe { self.mapper.translate_page(page) }.is_ok() {
                let _ = unsafe { self.mapper.update_flags(page, flags) };
                continue;
            }
            let frame = {
                let mut frames = FRAMES.lock();
                let frames = frames.as_mut().expect("frames");
                match frames.alloc() {
                    Some(a) => PhysFrame::containing_address(PhysAddr::new(a)),
                    None => panic!("out of frames"),
                }
            };
            unsafe {
                let mut frames = FRAMES.lock();
                let frames = frames.as_mut().expect("frames");
                self.mapper.map_to(page, frame, flags, frames)
            }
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
        unsafe {
            let mut frames = FRAMES.lock();
            let frames = frames.as_mut().expect("frames");
            self.mapper.map_to(page, frame, flags, frames)
        }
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


pub fn hhdm_off() -> u64 {
    HH.load(Ordering::Relaxed)
}

pub fn new_user_root() -> u64 {
    let hh = HH.load(Ordering::Relaxed);
    let mut frames = FRAMES.lock();
    let frames = frames.as_mut().expect("frames");
    let l4 = frames.alloc().expect("user root frame");
    unsafe { core::ptr::write_bytes((l4 + hh) as *mut PageTable, 0, 1) };
    let kroot = KERNEL_ROOT.load(Ordering::Relaxed);
    let src = unsafe { &*((kroot + hh) as *const PageTable) };
    let dst = unsafe { &mut *((l4 + hh) as *mut PageTable) };
    let mut i = 256usize;
    while i < 512 {
        let e = &src[i];
        let entry = &mut dst[i];
        entry.set_addr(e.addr(), e.flags());
        i += 1;
    }
    l4
}

pub fn map_range_at_user(root: u64, va: u64, pages: u64, exec: bool) {
    let hh = HH.load(Ordering::Relaxed);
    let mut frames = FRAMES.lock();
    let frames = frames.as_mut().expect("frames");
    let utf = PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::USER_ACCESSIBLE;
    let leaf = if exec {
        PageTableFlags::PRESENT | PageTableFlags::USER_ACCESSIBLE
    } else {
        utf | PageTableFlags::NO_EXECUTE
    };
    let l4 = (root + hh) as *mut PageTable;
    let mut i = 0u64;
    while i < pages {
        let page = Page::containing_address(VirtAddr::new(va + i * 4096));
        let l3 = ensure_child(unsafe { &mut *l4 }, page.p4_index().into(), utf, frames, hh);
        let l2 = ensure_child(l3, page.p3_index().into(), utf, frames, hh);
        let l1 = ensure_child(l2, page.p2_index().into(), utf, frames, hh);
        let frame = frames.alloc().expect("user frame");
        l1[page.p1_index()].set_addr(PhysAddr::new(frame), leaf);
        i += 1;
    }
}

pub fn map_phys_at_user(root: u64, va: u64, phys: u64) {
    let hh = HH.load(Ordering::Relaxed);
    let mut frames = FRAMES.lock();
    let frames = frames.as_mut().expect("frames");
    let utf = PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::USER_ACCESSIBLE | PageTableFlags::NO_EXECUTE;
    let page = Page::containing_address(VirtAddr::new(va));
    let l4 = (root + hh) as *mut PageTable;
    let l3 = ensure_child(unsafe { &mut *l4 }, page.p4_index().into(), utf, frames, hh);
    let l2 = ensure_child(l3, page.p3_index().into(), utf, frames, hh);
    let l1 = ensure_child(l2, page.p2_index().into(), utf, frames, hh);
    l1[page.p1_index()].set_addr(PhysAddr::new(phys), utf);
}

pub fn translate_at(root: u64, va: u64) -> u64 {
    let hh = HH.load(Ordering::Relaxed);
    let i4 = ((va >> 39) & 0x1ff) as usize;
    let i3 = ((va >> 30) & 0x1ff) as usize;
    let i2 = ((va >> 21) & 0x1ff) as usize;
    let i1 = ((va >> 12) & 0x1ff) as usize;
    let read = |phys: u64, idx: usize| -> Option<(u64, bool)> {
        let e = &unsafe { ((phys + hh) as *const PageTable).as_ref()? }[idx];
        if !e.flags().contains(PageTableFlags::PRESENT) {
            return None;
        }
        Some((e.addr().as_u64(), e.flags().contains(PageTableFlags::HUGE_PAGE)))
    };
    let walk = |root: u64| -> Option<u64> {
        let (l3, huge) = read(root, i4)?;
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
    };
    walk(root).unwrap_or(0)
}

pub fn fork_user_tree(src: u64, dst: u64) {
    let hh = HH.load(Ordering::Relaxed);
    let mut frames = FRAMES.lock();
    let frames = frames.as_mut().expect("frames");
    let s4 = unsafe { &mut *((src + hh) as *mut PageTable) };
    let d4 = unsafe { &mut *((dst + hh) as *mut PageTable) };
    let mut i4 = 0usize;
    while i4 < 256 {
        let e4 = &s4[i4];
        if e4.flags().contains(PageTableFlags::PRESENT)
            && !e4.flags().contains(PageTableFlags::HUGE_PAGE)
        {
            let flags4 = e4.flags();
            let l3s = e4.addr().as_u64();
            let l3d = ensure_child(d4, i4, flags4, frames, hh);
            let s3 = unsafe { &mut *((l3s + hh) as *mut PageTable) };
            let mut i3 = 0usize;
            while i3 < 512 {
                let e3 = &s3[i3];
                if e3.flags().contains(PageTableFlags::PRESENT)
                    && !e3.flags().contains(PageTableFlags::HUGE_PAGE)
                {
                    let flags3 = e3.flags();
                    let l2s = e3.addr().as_u64();
                    let l2d = ensure_child(l3d, i3, flags3, frames, hh);
                    let s2 = unsafe { &mut *((l2s + hh) as *mut PageTable) };
                    let mut i2 = 0usize;
                    while i2 < 512 {
                        let e2 = &s2[i2];
                        if e2.flags().contains(PageTableFlags::PRESENT)
                            && !e2.flags().contains(PageTableFlags::HUGE_PAGE)
                        {
                            let flags2 = e2.flags();
                            let l1s = e2.addr().as_u64();
                            let l1d = ensure_child(l2d, i2, flags2, frames, hh);
                            let s1 = unsafe { &mut *((l1s + hh) as *mut PageTable) };
                            let mut i1 = 0usize;
                            while i1 < 512 {
                                let e1 = &s1[i1];
                                if e1.flags().contains(PageTableFlags::PRESENT) {
                                    let flags1 = e1.flags();
                                    let old = e1.addr().as_u64();
                                    if flags1.contains(PageTableFlags::WRITABLE) {
                                        let ro = flags1 & !PageTableFlags::WRITABLE;
                                        cow_add(old, flags1.bits());
                                        s1[i1].set_flags(ro);
                                        l1d[i1].set_addr(PhysAddr::new(old), ro);
                                    } else {
                                        cow_add(old, flags1.bits());
                                        l1d[i1].set_addr(PhysAddr::new(old), flags1);
                                    }
                                }
                                i1 += 1;
                            }
                        }
                        i2 += 1;
                    }
                }
                i3 += 1;
            }
        }
        i4 += 1;
    }
}

const COW_CAP: usize = 1024;
static COW: spin::Mutex<(usize, [(u64, u64, u64); COW_CAP])> =
    spin::Mutex::new((0, [(0, 0, 0); COW_CAP]));

fn cow_add(frame: u64, flags: u64) {
    let mut cow = COW.lock();
    let mut i = 0;
    while i < cow.0 {
        if cow.1[i].0 == frame {
            cow.1[i].1 += 1;
            return;
        }
        i += 1;
    }
    if cow.0 < COW_CAP {
        let n = cow.0;
        cow.1[n] = (frame, 2, flags);
        cow.0 += 1;
    }
}

fn cow_dec(frame: u64) -> bool {
    let mut cow = COW.lock();
    let mut i = 0;
    while i < cow.0 {
        if cow.1[i].0 == frame {
            cow.1[i].1 -= 1;
            if cow.1[i].1 == 0 {
            let last = cow.0 - 1;
            cow.1[i] = cow.1[last];
            cow.0 -= 1;
            return false;
        }
            return true;
        }
        i += 1;
    }
    false
}

pub fn cow_resolve(root: u64, va: u64) -> bool {
    let hh = HH.load(Ordering::Relaxed);
    let phys = translate_at(root, va) & !4095;
    if phys == 0 {
        return false;
    }
    let mut cow = COW.lock();
    let mut i = 0;
    let mut found = false;
    while i < cow.0 {
        if cow.1[i].0 == phys {
            found = true;
            break;
        }
        i += 1;
    }
    if !found {
        return false;
    }
    let flags = PageTableFlags::from_bits_truncate(cow.1[i].2);
    if !flags.contains(PageTableFlags::WRITABLE) {
        return false;
    }
    let mut frames = FRAMES.lock();
    let frames = frames.as_mut().expect("frames");
    if cow.1[i].1 > 1 {
        let neu = frames.alloc().expect("cow frame");
        unsafe {
            core::ptr::copy_nonoverlapping((phys + hh) as *const u8, (neu + hh) as *mut u8, 4096)
        };
        set_leaf_at(root, va, neu, flags);
        cow.1[i].1 -= 1;
    } else {
        set_leaf_at(root, va, phys, flags);
        let last = cow.0 - 1;
        cow.1[i] = cow.1[last];
        cow.0 -= 1;
    }
    true
}

pub fn free_user_tree(root: u64, skip: &[u64]) {
    let hh = HH.load(Ordering::Relaxed);
    let mut frames = FRAMES.lock();
    let frames = frames.as_mut().expect("frames");
    let l4 = unsafe { &mut *((root + hh) as *mut PageTable) };
    let mut i4 = 0usize;
    while i4 < 256 {
        let e4 = &l4[i4];
        if e4.flags().contains(PageTableFlags::PRESENT) {
            let l3p = e4.addr().as_u64();
            let l3 = unsafe { &mut *((l3p + hh) as *mut PageTable) };
            let mut i3 = 0usize;
            while i3 < 512 {
                let e3 = &l3[i3];
                if e3.flags().contains(PageTableFlags::PRESENT)
                    && !e3.flags().contains(PageTableFlags::HUGE_PAGE)
                {
                    let l2p = e3.addr().as_u64();
                    let l2 = unsafe { &mut *((l2p + hh) as *mut PageTable) };
                    let mut i2 = 0usize;
                    while i2 < 512 {
                        let e2 = &l2[i2];
                        if e2.flags().contains(PageTableFlags::PRESENT)
                            && !e2.flags().contains(PageTableFlags::HUGE_PAGE)
                        {
                            let l1p = e2.addr().as_u64();
                            let l1 = unsafe { &mut *((l1p + hh) as *mut PageTable) };
                            let mut i1 = 0usize;
                            while i1 < 512 {
                                let e1 = &l1[i1];
                                if e1.flags().contains(PageTableFlags::PRESENT) {
                                    let p = e1.addr().as_u64();
                                    if !skip.contains(&p) && !cow_dec(p) {
                                        frames.free(p);
                                    }
                                }
                                i1 += 1;
                            }
                            frames.free(l1p);
                        }
                        i2 += 1;
                    }
                    frames.free(l2p);
                }
                i3 += 1;
            }
            frames.free(l3p);
        }
        i4 += 1;
    }
    frames.free(root);
}