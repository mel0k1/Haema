use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::log;

#[repr(C)]
#[allow(dead_code)]
pub struct CpuArea {
    pub user_rsp: AtomicU64,
    pub kstack: AtomicU64,
    pub cur: AtomicU64,
}

impl CpuArea {
    pub const fn new() -> Self {
        CpuArea {
            user_rsp: AtomicU64::new(0),
            kstack: AtomicU64::new(0),
            cur: AtomicU64::new(0),
        }
    }
}

pub static CPUS: [CpuArea; 8] = [const { CpuArea::new() }; 8];
static CUR_IDX: AtomicU64 = AtomicU64::new(0);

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
    ap_init(0);
    wrmsr(MSR_STAR, (USER_STAR_BASE << 48) | (KERNEL_CS << 32));
    wrmsr(MSR_LSTAR, haema_syscall_entry as *const () as usize as u64);
    wrmsr(MSR_SFMASK, SFMASK);
    let efer = rdmsr(MSR_EFER) | MSR_EFER_SCE;
    wrmsr(MSR_EFER, efer);
    log::puts("cpu: syscall/sysret armed\n");
}

pub fn ap_init(idx: u64) {
    CUR_IDX.store(idx, Ordering::Relaxed);
    let base = &CPUS[idx as usize] as *const CpuArea as u64;
    wrmsr(MSR_GS_BASE, base);
    wrmsr(MSR_KERNEL_GS, 0);
}

pub fn cur_idx() -> u64 {
    CUR_IDX.load(Ordering::Relaxed)
}

pub fn cur_id() -> u64 {
    CPUS[CUR_IDX.load(Ordering::Relaxed) as usize]
        .cur
        .load(Ordering::Relaxed)
}

pub fn set_cur(id: u64) {
    CPUS[CUR_IDX.load(Ordering::Relaxed) as usize]
        .cur
        .store(id, Ordering::Relaxed);
}

pub fn enter_task(kstack: u64) {
    let i = CUR_IDX.load(Ordering::Relaxed) as usize;
    CPUS[i].kstack.store(kstack, Ordering::Relaxed);
    if i == 0 {
        unsafe { arch_set_rsp0(kstack) };
    }
}

pub fn ap_gdt() {
    static mut GDT_AP: [u64; 8] = [
        0,
        0x00af9a000000ffff,
        0x00cf92000000ffff,
        0,
        0,
        0x0040f3000000ffff,
        0x0020f3000000ffff,
        0,
    ];
    unsafe {
        let p = core::ptr::addr_of!(GDT_AP) as *const u64;
        let gd = [7u64, p as u64];
        core::arch::asm!(
            "lgdt (%rax)",
            "pushq $0x08",
            "leaq 9f(%rip), %rax",
            "pushq %rax",
            "lretq",
            "9:",
            "movw $0x10, %ax",
            "movw %ax, %ds",
            "movw %ax, %es",
            "movw %ax, %ss",
            in("rax") gd.as_ptr() as u64,
            options(nostack, att_syntax)
        );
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
