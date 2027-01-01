use core::arch::asm;
use core::sync::atomic::AtomicU64;

use crate::log;

#[repr(C, align(16))]
pub struct TssData {
    pub r0: u32,
    pub rsp0: u64,
    pub rsp1: u64,
    pub rsp2: u64,
    pub r1: u64,
    pub ist: [u64; 7],
    pub r2: u64,
    pub iopb: u16,
}

impl TssData {
    pub const fn new() -> Self {
        TssData {
            r0: 0,
            rsp0: 0,
            rsp1: 0,
            rsp2: 0,
            r1: 0,
            ist: [0; 7],
            r2: 0,
            iopb: 103,
        }
    }
}

#[repr(C)]
#[allow(dead_code)]
pub struct CpuArea {
    pub user_rsp: AtomicU64,
    pub kstack: AtomicU64,
    pub cur: AtomicU64,
    pub idx: u64,
    pub rsp0: AtomicU64,
    pub root: AtomicU64,
}

impl CpuArea {
    pub const fn new() -> Self {
        CpuArea {
            user_rsp: AtomicU64::new(0),
            kstack: AtomicU64::new(0),
            cur: AtomicU64::new(0),
            idx: 0,
            rsp0: AtomicU64::new(0),
            root: AtomicU64::new(0),
        }
    }
}

pub static CPUS: [CpuArea; 8] = [const { CpuArea::new() }; 8];

const MSR_STAR: u32 = 0xc0000081;
const MSR_LSTAR: u32 = 0xc0000082;
const MSR_SFMASK: u32 = 0xc0000084;
const MSR_EFER: u32 = 0xc0000080;
const MSR_EFER_SCE: u64 = 1;
const MSR_GS_BASE: u32 = 0xc0000101;
const MSR_KERNEL_GS: u32 = 0xc0000102;




const USER_STAR_BASE: u64 = 0x23;
const KERNEL_CS: u64 = 0x08;
const SFMASK: u64 = 0x44700;

unsafe extern "C" {
    #[link_name = "arch.set_rsp0"]
    fn arch_set_rsp0(v: u64);
}

fn rdmsr(msr: u32) -> u64 {
    let lo: u32;
    let hi: u32;
    unsafe {
        asm!(
            "rdmsr",
            in("ecx") msr,
            out("rax") lo,
            out("rdx") hi,
            options(nomem, nostack)
        );
    }
    ((hi as u64) << 32) | lo as u64
}

fn wrmsr(msr: u32, v: u64) {
    unsafe {
        asm!(
            "wrmsr",
            in("ecx") msr,
            in("rax") v & 0xffff_ffff,
            in("rdx") v >> 32,
            options(nomem, nostack, preserves_flags)
        );
    }
}

pub fn init() {
    let base = &CPUS[0] as *const CpuArea as u64;
    wrmsr(MSR_GS_BASE, base);
    wrmsr(MSR_KERNEL_GS, 0);
    wrmsr(MSR_STAR, (USER_STAR_BASE << 48) | (KERNEL_CS << 32));
    wrmsr(MSR_LSTAR, haema_syscall_entry as *const () as usize as u64);
    wrmsr(MSR_SFMASK, SFMASK);
    let efer = rdmsr(MSR_EFER) | MSR_EFER_SCE;
    wrmsr(MSR_EFER, efer);
    set_root(crate::mm::paging::kernel_root());
    log::puts("cpu: syscall/sysret armed\n");
}

pub fn ap_init(idx: u64) {
    let base = &CPUS[idx as usize] as *const CpuArea as u64;
    wrmsr(MSR_GS_BASE, base);
    wrmsr(MSR_KERNEL_GS, 0);
    wrmsr(MSR_STAR, (USER_STAR_BASE << 48) | (KERNEL_CS << 32));
    wrmsr(MSR_LSTAR, haema_syscall_entry as *const () as usize as u64);
    wrmsr(MSR_SFMASK, SFMASK);
    let efer = rdmsr(MSR_EFER) | MSR_EFER_SCE;
    wrmsr(MSR_EFER, efer);
}

pub fn ap_tables(gdt_va: u64) {
    unsafe {
        core::arch::asm!(
            "lgdt [rax]",
            "ltr cx",
            "mov ax, 0x10",
            "mov ds, ax",
            "mov es, ax",
            "mov ss, ax",
            in("rax") gdt_va,
            in("cx") 0x18u64,
            options(nostack)
        );
    }
}

pub fn cur_idx() -> u64 {
    let v: u64;
    unsafe {
        core::arch::asm!("mov {}, qword ptr gs:24", out(reg) v, options(nomem, nostack));
    }
    v
}

pub fn cur_id() -> u64 {
    let v: u64;
    unsafe {
        core::arch::asm!("mov {}, qword ptr gs:16", out(reg) v, options(nomem, nostack));
    }
    v
}

pub fn set_cur(id: u64) {
    unsafe {
        core::arch::asm!("mov qword ptr gs:16, {}", in(reg) id, options(nomem, nostack));
    }
}

pub fn set_idx(idx: u64) {
    unsafe {
        core::arch::asm!("mov qword ptr gs:24, {}", in(reg) idx, options(nomem, nostack));
    }
}

pub fn cur_root() -> u64 {
    let v: u64;
    unsafe {
        core::arch::asm!("mov {}, qword ptr gs:40", out(reg) v, options(nomem, nostack));
    }
    v
}

pub fn set_root(v: u64) {
    unsafe {
        core::arch::asm!("mov qword ptr gs:40, {}", in(reg) v, options(nomem, nostack));
    }
}

pub fn set_irq_stack(kstack: u64) {
    unsafe {
        core::arch::asm!("mov qword ptr gs:8, {}", in(reg) kstack, options(nomem, nostack));
    }
    if cur_idx() == 0 {
        unsafe { arch_set_rsp0(kstack) };
    } else {
        let rp: u64;
        unsafe {
            core::arch::asm!("mov {}, qword ptr gs:32", out(reg) rp, options(nomem, nostack));
        }
        unsafe { (rp as *mut u64).write_volatile(kstack) };
    }
}

pub fn enter_task(kstack: u64) {
    unsafe {
        core::arch::asm!("mov qword ptr gs:8, {}", in(reg) kstack, options(nomem, nostack));
    }
}


#[unsafe(naked)]
#[unsafe(no_mangle)]
pub extern "C" fn haema_syscall_entry() -> ! {
    core::arch::naked_asm!(
        
        
        
        
        "cli",
        
        
        "mov qword ptr gs:0, rsp",
        "mov rsp, gs:8",
        "push qword ptr 0x2b",
        "push qword ptr gs:0",
        "push r11",
        "push qword ptr 0x33",
        "push rcx",
        "push qword ptr 0x80",
        "push rax",
        "push rbx",
        "push rcx",
        "push rdx",
        "push rsi",
        "push rdi",
        "push rbp",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "push qword ptr 0",
        "mov rdi, rsp",
        "call haema_syscall",
        "test rax, rax",
        "jnz 1f",
        "add rsp, 8",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rbp",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "pop rbx",
        "pop rax",
        "mov cx, 0x2b",
        "mov ds, cx",
        "mov es, cx",
        "mov rcx, [rsp+8]",
        "mov r11, [rsp+24]",
        "mov rsp, [rsp+32]",
        "sysretq",
        "1:",
        "and rax, -16",
        "mov rsp, rax",
        "add rsp, 8",
        "mov rax, [rsp+136]",
        "test al, 3",
        "jz 2f",
        "mov ax, 0x2b",
        "mov ds, ax",
        "mov es, ax",
        "2:",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rbp",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "pop rbx",
        "pop rax",
        "add rsp, 8",
        "iretq",
    );
}
