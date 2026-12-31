use core::sync::atomic::{AtomicU64, Ordering};

use crate::handoff::{Handoff, ModuleInfo};
use crate::halt;
use crate::log;
use crate::mem;
use crate::mm;
use crate::sched;
use crate::syscall::{self, CAP_IPC, CAP_KLOG, CAP_NET, CAP_VFS};

static MOD_COUNT: AtomicU64 = AtomicU64::new(0);
static MOD_TABLE: AtomicU64 = AtomicU64::new(0);

const ELF_MAGIC: u32 = 0x464c457f;
const PT_LOAD: u32 = 1;
const ET_EXEC: u16 = 2;
const EM_X64: u16 = 62;
const PH_SIZE: u64 = 56;

unsafe fn rd8(p: *const u8, off: u64) -> u8 {
    unsafe { core::ptr::read_unaligned(p.add(off as usize)) }
}

unsafe fn rd16(p: *const u8, off: u64) -> u16 {
    unsafe { core::ptr::read_unaligned(p.add(off as usize) as *const u16) }
}

unsafe fn rd32(p: *const u8, off: u64) -> u32 {
    unsafe { core::ptr::read_unaligned(p.add(off as usize) as *const u32) }
}

unsafe fn rd64(p: *const u8, off: u64) -> u64 {
    unsafe { core::ptr::read_unaligned(p.add(off as usize) as *const u64) }
}


pub fn module_bytes(i: u64) -> Option<alloc::vec::Vec<u8>> {
    if i >= MOD_COUNT.load(Ordering::Relaxed) {
        return None;
    }
    let m = module(i);
    if m.size == 0 {
        return None;
    }
    let img = m.addr as *const u8;
    let mut out = alloc::vec::Vec::with_capacity(m.size as usize);
    unsafe {
        for k in 0..m.size {
            out.push(core::ptr::read(img.add(k as usize)));
        }
    }
    Some(out)
}

pub fn init(info: &Handoff) {
    let count = info.modules_len();
    MOD_COUNT.store(count, Ordering::Relaxed);
    MOD_TABLE.store(info.modules_ptr_value(), Ordering::Relaxed);
    log::puts("elf: modules ");
    log::dec64(count);
    log::putc(b'\n');
}

fn module(i: u64) -> ModuleInfo {
    crate::handoff::module_snap(i as usize)
}

pub fn spawn_all() {
    let n = MOD_COUNT.load(Ordering::Relaxed);
    if n < 2 {
        log::puts("elf: need vfsd and hello modules\n");
        halt();
    }
    let vfsd = spawn_image(0, CAP_IPC | CAP_KLOG | CAP_VFS);
    let hello = spawn_image(1, CAP_IPC | CAP_VFS | CAP_KLOG | syscall::CAP_IO);
    let klogd = if n > 2 { spawn_image(2, CAP_KLOG | CAP_IPC) } else { 0 };
    let kjournal = if n > 3 { spawn_image(3, CAP_IPC | CAP_VFS | CAP_KLOG) } else { 0 };
    if n > 5 {
        spawn_image(5, CAP_IPC | CAP_KLOG | CAP_NET);
    }
    if n > 6 {
        spawn_image(6, CAP_IPC | CAP_KLOG | CAP_NET);
    }
    if n > 7 {
        spawn_image(7, CAP_KLOG);
    }

    log::puts("elf: vfsd task ");
    log::dec64(vfsd);
    log::puts(" hello task ");
    log::dec64(hello);
    log::puts(" klogd task ");
    log::dec64(klogd);
    log::puts(" kjournal task ");
    log::dec64(kjournal);
    log::putc(b'\n');
    log::puts("elf: tasks ");
    log::dec64(sched::task_count());
    log::putc(b'\n');
}

fn die(msg: &str) -> ! {
    log::puts("elf: ");
    log::puts(msg);
    log::putc(b'\n');
    halt();
}

const MOD_NAMES: [&[u8]; 8] = [
    b"vfsd",
    b"hello",
    b"klogd",
    b"kjournal",
    b"journal",
    b"netc",
    b"netd",
    b"crash",
];

pub(crate) fn spawn_image(idx: u64, caps: u64) -> u64 {
    log::puts("elf: image ");
    log::dec64(idx);
    log::putc(b'\n');
    let m = module(idx);
    if m.size < 64 {
        die("module too small");
    }
    let img = m.addr as *const u8;
    unsafe {
        if rd32(img, 0) != ELF_MAGIC {
            die("bad elf magic");
        }
        if rd8(img, 4) != 2 || rd8(img, 5) != 1 {
            die("not elf64 le");
        }
        if rd16(img, 16) != ET_EXEC || rd16(img, 18) != EM_X64 {
            die("not exec x86_64");
        }
    }
    log::puts("elf: header ok\n");
    let entry = unsafe { rd64(img, 24) };
    let phoff = unsafe { rd64(img, 32) };
    let phentsize = unsafe { rd16(img, 54) } as u64;
    let phnum = unsafe { rd16(img, 56) } as u64;
    if phentsize != PH_SIZE || phnum == 0 || phnum > 16 {
        die("bad program headers");
    }
    let root = mm::new_user_root();
    log::puts("elf: root ok\n");
    let mut mapped_until = 0u64;
    for i in 0..phnum {
        let ph = unsafe { img.add((phoff + i * PH_SIZE) as usize) };
        let p_type = unsafe { rd32(ph, 0) };
        if p_type != PT_LOAD {
            continue;
        }
        let p_flags = unsafe { rd32(ph, 4) };
        let p_off = unsafe { rd64(ph, 8) };
        let p_va = unsafe { rd64(ph, 16) };
        let p_filesz = unsafe { rd64(ph, 32) };
        let p_memsz = unsafe { rd64(ph, 40) };
        if p_memsz == 0 {
            continue;
        }
        let start_page = p_va & !4095;
        let end_page = (p_va + p_memsz + 4095) & !4095;
        if p_off + p_filesz > m.size {
            die("segment beyond module");
        }
        let exec = p_flags & 1 != 0;
        if end_page > mapped_until {
            let from = if start_page > mapped_until {
                start_page
            } else {
                mapped_until
            };
            mm::map_user_at_root(root, from, (end_page - from) / 4096, exec);
            mapped_until = end_page;
        }
        let hh = mm::hhdm_off();
        let fstart = p_va;
        let fend = p_va + p_filesz;
        let mend = p_va + p_memsz;
        let mut page = start_page;
        while page < end_page {
            let phys = mm::translate_at(root, page);
            let dst = (phys + hh) as *mut u8;
            if page + 4096 > fstart && page < fend {
                let s0 = if fstart > page { (fstart - page) as usize } else { 0 };
                let s1 = if fend < page + 4096 { (fend - page) as usize } else { 4096 };
                let src_off = (p_off + (page + s0 as u64 - fstart)) as usize;
                unsafe {
                    mem::memcpy(
                        dst.add(s0) as *mut core::ffi::c_void,
                        img.add(src_off) as *const core::ffi::c_void,
                        s1 - s0,
                    )
                };
            }
            let z0 = if fend > page {
                if fend < page + 4096 { (fend - page) as usize } else { 4096 }
            } else {
                0
            };
            let z1 = if mend < page + 4096 { (mend - page) as usize } else { 4096 };
            if z1 > z0 {
                unsafe { mem::memset(dst.add(z0) as *mut core::ffi::c_void, 0, z1 - z0) };
            }
            page += 4096;
        }
    }
    log::puts("elf: segs copied\n");
    let ustack = mm::USER_STACK_BASE;
    mm::map_user_at_root(root, ustack, mm::USTACK_PAGES, false);
    if idx == 0 {
        log::puts("elf: window init\n");
        mm::window_init(root);
        log::puts("elf: window ok\n");
    }
    log::puts("elf: task root=");
    log::hex64(root);
    log::puts(" entry_t=");
    log::hex64(mm::translate_at(root, entry & !4095));
    log::puts(" stack_t=");
    log::hex64(mm::translate_at(root, ustack));
    log::putc(b'\n');
    let id = sched::spawn_user(entry, ustack + mm::USTACK_PAGES * 4096, caps, idx, root);
    if idx < MOD_NAMES.len() as u64 {
        crate::registry::register(
            MOD_NAMES[idx as usize],
            sched::task_mbox(id),
            sched::task_caps(id),
        );
    }
    id
}
