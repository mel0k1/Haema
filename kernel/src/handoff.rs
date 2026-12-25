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

pub const MEMMAP_USABLE: u64 = 0;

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
        unsafe {
            let p = self.modules_ptr as *const ModuleInfo;
            core::ptr::read(p.add(i))
        }
    }

    pub fn entry(&self, i: usize) -> MemmapEntry {
        unsafe {
            let p = self.memmap_ptr as *const *const MemmapEntry;
            core::ptr::read(core::ptr::read(p.add(i)))
        }
    }
}
