#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

const SYS_YIELD: u64 = 4;
const SYS_EXIT: u64 = 7;
const SYS_KLOG: u64 = 8;
const SYS_NET_CONNECT: u64 = 17;
const SYS_NET_STATE: u64 = 18;
const SYS_NET_SEND: u64 = 19;
const SYS_NET_RECV: u64 = 20;
const SYS_NET_CLOSE: u64 = 21;

const DST_IP: u64 = 0x0000_0A00_0202;
const DST_PORT: u64 = 9999;
const PAYLOAD: &[u8] = b"haema-netc-42\n";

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

fn klog(s: &str) {
    sys(SYS_KLOG, s.as_ptr() as u64, s.len() as u64, 0);
}

fn dec(mut v: u64, buf: &mut [u8]) -> usize {
    if v == 0 {
        buf[0] = b'0';
        return 1;
    }
    let mut i = buf.len();
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    let n = buf.len() - i;
    buf.copy_within(i.., 0);
    n
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    klog("netc: connect 10.0.2.2:9999\n");
    let h = sys(SYS_NET_CONNECT, DST_IP, DST_PORT, 0);
    if h < 0 {
        klog("netc: connect failed\n");
        exit(1);
    }
    let mut spins = 0;
    loop {
        let st = sys(SYS_NET_STATE, h as u64, 0, 0);
        if st == 3 {
            break;
        }
        if st == 0 {
            klog("netc: closed during connect\n");
            exit(1);
        }
        spins += 1;
        if spins > 60000 {
            klog("netc: connect timeout\n");
            exit(1);
        }
        sys(SYS_YIELD, 0, 0, 0);
    }
    klog("netc: established\n");
    let mut n = 0i64;
    let mut spins = 0;
    while (n as usize) < PAYLOAD.len() {
        n = sys(SYS_NET_SEND, h as u64, PAYLOAD.as_ptr() as u64, PAYLOAD.len() as u64);
        if n < 0 {
            klog("netc: send failed\n");
            exit(1);
        }
        spins += 1;
        if spins > 60000 {
            klog("netc: send timeout\n");
            exit(1);
        }
        if (n as usize) < PAYLOAD.len() {
            sys(SYS_YIELD, 0, 0, 0);
        }
    }
    let mut rbuf = [0u8; 64];
    let mut got = 0usize;
    spins = 0;
    while got < PAYLOAD.len() {
        let r = sys(SYS_NET_RECV, h as u64, rbuf.as_mut_ptr() as u64, 64);
        if r < 0 {
            klog("netc: recv eof\n");
            exit(1);
        }
        if r > 0 {
            got += r as usize;
        }
        spins += 1;
        if spins > 60000 {
            klog("netc: recv timeout\n");
            exit(1);
        }
        if got < PAYLOAD.len() {
            sys(SYS_YIELD, 0, 0, 0);
        }
    }
    let ok = rbuf[..PAYLOAD.len()] == *PAYLOAD;
    if ok {
        klog("netc: echo ok ");
        let mut b = [0u8; 8];
        let n = dec(got as u64, &mut b);
        sys(SYS_KLOG, b.as_ptr() as u64, n as u64, 0);
        klog(" bytes\n");
    } else {
        klog("netc: echo mismatch\n");
    }
    sys(SYS_NET_CLOSE, h as u64, 0, 0);
    if ok {
        exit(0);
    }
    exit(1);
}

fn exit(code: u64) -> ! {
    sys(SYS_EXIT, code, 0, 0);
    loop {
        sys(SYS_YIELD, 0, 0, 0);
        core::hint::spin_loop();
    }
}

#[panic_handler]
fn panic(_p: &PanicInfo) -> ! {
    sys(SYS_EXIT, 2, 0, 0);
    loop {
        core::hint::spin_loop();
    }
}
