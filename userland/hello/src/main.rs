#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

const SYS_OPEN: u64 = 0;
const SYS_READ: u64 = 1;
const SYS_WRITE: u64 = 2;
const SYS_CLOSE: u64 = 3;
const SYS_EXIT: u64 = 7;
const SYS_KLOG: u64 = 8;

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

fn exit(code: u64) -> ! {
    sys(SYS_EXIT, code, 0, 0);
    loop {
        core::hint::spin_loop();
    }
}

#[panic_handler]
fn pd(_i: &PanicInfo) -> ! {
    loop {}
}

#[link_section = ".text.start"]
#[no_mangle]
extern "C" fn _start() -> ! {
    run()
}

fn run() -> ! {
    let mut buf = [0u8; 256];
    let h = sys(SYS_OPEN, b"/etc/motd".as_ptr() as u64, 9, 0);
    if h < 0 {
        klog(b"hello: open motd failed\n");
        exit(1);
    }
    let n = sys(SYS_READ, h as u64, buf.as_mut_ptr() as u64, 200);
    sys(SYS_CLOSE, h as u64, 0, 0);
    if n < 0 {
        klog(b"hello: read motd failed\n");
        exit(2);
    }
    let c = sys(SYS_OPEN, b"/dev/console".as_ptr() as u64, 12, 0);
    if c < 0 {
        klog(b"hello: open console failed\n");
        exit(3);
    }
    sys(SYS_WRITE, c as u64, buf.as_ptr() as u64, n as u64);
    sys(
        SYS_WRITE,
        c as u64,
        b"hello: ring 3 syscall ok\n".as_ptr() as u64,
        25,
    );
    sys(SYS_CLOSE, c as u64, 0, 0);
    exit(0);
}
