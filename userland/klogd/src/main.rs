#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

const SYS_EXIT: u64 = 7;
const SYS_KLOG: u64 = 8;
const SYS_KLOG_READ: u64 = 9;
const SYS_YIELD: u64 = 4;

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
    klog(b"klogd: ring reader up\n");
    let mut buf = [0u8; 512];
    let mut drained: u64 = 0;
    let mut batches: u64 = 0;
    loop {
        let n = sys(SYS_KLOG_READ, buf.as_mut_ptr() as u64, 512, 0);
        if n <= 0 {
            sys(SYS_YIELD, 0, 0, 0);
            continue;
        }
        drained += n as u64;
        batches += 1;
        if batches % 100 == 1 {
            klog(b"klogd: drained ");
            put_dec(drained);
            klog(b" bytes\n");
        }
    }
}

fn put_dec(mut v: u64) {
    let mut d = [0u8; 20];
    let mut i = d.len();
    if v == 0 {
        klog(b"0");
        return;
    }
    while v > 0 {
        i -= 1;
        d[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    klog(&d[i..]);
}
