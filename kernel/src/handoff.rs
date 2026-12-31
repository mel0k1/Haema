#[repr(C)]
#[derive(Clone, Copy)]
pub struct Handoff {
    hhdm_offset: u64,
    kernel_phys: u64,
    kernel_virt: u64,
    fb_addr: u64,
    fb_width: u64,
    fb_height: u64,
    fb_pitch: u64,
    fb_bpp: u64,
    memmap_ptr: u64,
    memmap_len: u64,
    modules_ptr: u64,
    modules_len: u64,
    grants_ptr: u64,
    grants_len: u64,
    kernel_file_ptr: u64,
    kernel_file_size: u64,
    smp_cpus_ptr: u64,
    smp_cpu_count: u64,
    smp_aps: u64,
    idt_ptr: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemmapEntry {
    pub base: u64,
    pub length: u64,
    pub kind: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ModuleInfo {
    pub addr: u64,
    pub size: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PortGrant {
    pub base: u16,
    pub length: u16,
    pub holder: u32,
}

pub const MEMMAP_USABLE: u64 = 0;
pub const HOLDER_RESERVED: u32 = 2;

const MEMMAP_CAP: usize = 64;
const MODULES_CAP: usize = 16;
const GRANTS_CAP: usize = 32;

static mut MEMMAP_SNAP: [MemmapEntry; MEMMAP_CAP] =
    [MemmapEntry { base: 0, length: 0, kind: 0 }; MEMMAP_CAP];
static mut MODULES_SNAP: [ModuleInfo; MODULES_CAP] = [ModuleInfo { addr: 0, size: 0 }; MODULES_CAP];
static mut GRANTS_SNAP: [PortGrant; GRANTS_CAP] =
    [PortGrant { base: 0, length: 0, holder: 0 }; GRANTS_CAP];
static MEMMAP_SNAP_LEN: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static MODULES_SNAP_LEN: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static GRANTS_SNAP_LEN: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

pub fn snapshot(h: &Handoff) {
    unsafe {
        let mm_len = (h.memmap_len as usize).min(MEMMAP_CAP);
        for i in 0..mm_len {
            MEMMAP_SNAP[i] = core::ptr::read(core::ptr::read(
                (h.memmap_ptr as *const *const MemmapEntry).add(i),
            ));
        }
        MEMMAP_SNAP_LEN.store(mm_len as u64, core::sync::atomic::Ordering::Relaxed);
        let md_len = (h.modules_len as usize).min(MODULES_CAP);
        for i in 0..md_len {
            MODULES_SNAP[i] =
                core::ptr::read((h.modules_ptr as *const ModuleInfo).add(i));
        }
        MODULES_SNAP_LEN.store(md_len as u64, core::sync::atomic::Ordering::Relaxed);
        let gr_len = (h.grants_len as usize).min(GRANTS_CAP);
        for i in 0..gr_len {
            GRANTS_SNAP[i] =
                core::ptr::read((h.grants_ptr as *const PortGrant).add(i));
        }
        GRANTS_SNAP_LEN.store(gr_len as u64, core::sync::atomic::Ordering::Relaxed);
    }
}

pub fn port_for_user(port: u16) -> bool {
    let n = GRANTS_SNAP_LEN.load(core::sync::atomic::Ordering::Relaxed) as usize;
    unsafe {
        for i in 0..n {
            let g = core::ptr::read(core::ptr::addr_of!(GRANTS_SNAP[i]));
            if port >= g.base && port < g.base.wrapping_add(g.length) {
                return g.holder == HOLDER_RESERVED;
            }
        }
    }
    false
}

pub fn memmap_snap_len() -> u64 {
    MEMMAP_SNAP_LEN.load(core::sync::atomic::Ordering::Relaxed)
}

pub fn modules_snap_len() -> u64 {
    MODULES_SNAP_LEN.load(core::sync::atomic::Ordering::Relaxed)
}

pub fn module_snap(i: usize) -> ModuleInfo {
    unsafe { core::ptr::read(core::ptr::addr_of!(MODULES_SNAP[i])) }
}

impl Handoff {
    pub unsafe fn read(h: *const Handoff) -> Handoff {
        unsafe { core::ptr::read(h) }
    }

    pub fn hhdm_offset(&self) -> u64 {
        self.hhdm_offset
    }

    pub fn kernel_phys(&self) -> u64 {
        self.kernel_phys
    }

    pub fn kernel_virt(&self) -> u64 {
        self.kernel_virt
    }

    pub fn kernel_file_ptr(&self) -> u64 {
        self.kernel_file_ptr
    }

    pub fn smp_cpus_ptr(&self) -> u64 {
        self.smp_cpus_ptr
    }

    pub fn smp_cpu_count(&self) -> u64 {
        self.smp_cpu_count
    }

    pub fn idt_ptr(&self) -> u64 {
        self.idt_ptr
    }

    pub fn fb_addr(&self) -> u64 {
        self.fb_addr
    }

    pub fn fb_width(&self) -> u64 {
        self.fb_width
    }

    pub fn fb_height(&self) -> u64 {
        self.fb_height
    }

    pub fn fb_bpp(&self) -> u64 {
        self.fb_bpp
    }

    pub fn memmap_len(&self) -> u64 {
        self.memmap_len
    }

    pub fn modules_len(&self) -> u64 {
        self.modules_len
    }

    pub fn modules_ptr_value(&self) -> u64 {
        self.modules_ptr
    }

    pub fn module(&self, i: usize) -> ModuleInfo {
        unsafe { core::ptr::read(core::ptr::addr_of!(MODULES_SNAP[i])) }
    }

    pub fn entry(&self, i: usize) -> MemmapEntry {
        unsafe { core::ptr::read(core::ptr::addr_of!(MEMMAP_SNAP[i])) }
    }
}
