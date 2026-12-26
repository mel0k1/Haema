use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::log;

#[repr(C)]
#[allow(dead_code)]
pub struct CpuArea {
    pub user_rsp: AtomicU64,
    pub kstack: AtomicU64,
}

pub static CPU: CpuArea = CpuArea {
    user_rsp: AtomicU64::new(0),
    kstack: AtomicU64::new(0),
};

const MSR_STAR: u32 = 0xc0000081;
const MSR_LSTAR: u32 = 0xc0000082;
const MSR_SFMASK: u32 = 0xc0000084;
const MSR_EFER: u32 = 0xc0000080;
const MSR_EFER_SCE: u64 = 1;
const MSR_GS_BASE: u32 = 0xc0000101;
const MSR_KERNEL_GS: u32 = 0xc0000102;

// STAR[63:48] is a BASE, not the selector: sysret loads CS=(base+16)|3,
// SS=(base+8)|3. With base 0x23 the task gets CS=0x33, SS/DS=0x2b (Linux
// convention; our GDT keeps data at slot 5, code at slot 6).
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

pub fn set_user_gs() {
    // Pin GS to the CPU block in both rings; keep the swapgs MSR at 0 so a
    // stray swapgs cannot silently flip the base. No parity to maintain.
    wrmsr(MSR_GS_BASE, &CPU as *const CpuArea as u64);
    wrmsr(MSR_KERNEL_GS, 0);
}

pub fn enter_task(kstack_top: u64) {
    CPU.kstack.store(kstack_top, Ordering::Relaxed);
    unsafe { arch_set_rsp0(kstack_top) };
}

pub fn init() {
    let base = &CPU as *const CpuArea as u64;
    wrmsr(MSR_GS_BASE, base);
    wrmsr(MSR_KERNEL_GS, 0);
    wrmsr(MSR_STAR, (USER_STAR_BASE << 48) | (KERNEL_CS << 32));
    wrmsr(MSR_LSTAR, haema_syscall_entry as *const () as usize as u64);
    wrmsr(MSR_SFMASK, SFMASK);
    let efer = rdmsr(MSR_EFER) | MSR_EFER_SCE;
    wrmsr(MSR_EFER, efer);
    log::puts("cpu: syscall/sysret armed\n");
}

#[unsafe(naked)]
#[unsafe(no_mangle)]
pub extern "C" fn haema_syscall_entry() -> ! {
    core::arch::naked_asm!(
        // Mask the timer for the whole Ring0 window: IF is still set from
        // Ring3 here, and a tick landing mid-epilogue would park the target
        // task with a mid-frame rsp as its ctx. sysretq/iretq restore IF
        // from rflags on the way out.
        "cli",
        // GS is pinned to the CPU block in both rings, so no swapgs and no
        // parity to maintain across preemption. enter_task keeps gs:8 fresh.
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
