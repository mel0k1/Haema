#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

const SYS_KLOG: u64 = 8;
const SYS_YIELD: u64 = 4;
const SYS_EXIT: u64 = 7;

fn sys(n: u64, a1: u64, a2: u64, a3: u64) -> i64 {
    let ret: i64;
    unsafe {
        asm!(
            "syscall",
            inlateout("rax") n => ret,
            in("rdi") a1,
            in("rsi") a2,
            in("rdx") a3,
            out("r10") _,
            out("r8") _,
            out("r9") _,
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack)
        );
    }
    ret
}

fn klog(s: &[u8]) {
    sys(SYS_KLOG, s.as_ptr() as u64, s.len() as u64, 0);
}

#[panic_handler]
fn panic(_i: &PanicInfo) -> ! {
    sys(SYS_EXIT, 1, 0, 0);
    loop {
        sys(SYS_YIELD, 0, 0, 0);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    klog(b"crash: boot, faulting on purpose\n");
    let dead = 0x18 as *const u64;
    let _x = unsafe { dead.read_volatile() };
    loop {
        sys(SYS_YIELD, 0, 0, 0);
    }
}
