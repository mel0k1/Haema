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
const SYS_NET_TIME: u64 = 22;
const SYS_NET_PING: u64 = 26;
const DST_IP_GW: u64 = 0x0000_0A00_0202;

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
    let r1 = conn_round();
    let r2 = conn_round();
    if r1 == 0 && r2 == 0 {
        klog("netc: two conns ok\n");
        let payload = b"haema-icmp";
        let t0 = sys(SYS_NET_TIME, 0, 0, 0);
        let n = sys(SYS_NET_PING, DST_IP_GW, payload.as_ptr() as u64, payload.len() as u64);
        let t1 = sys(SYS_NET_TIME, 0, 0, 0);
        if n == payload.len() as i64 {
            let mut ob = [0u8; 64];
            let mut op = 0usize;
            for ch in b"netc: ping ok " {
                ob[op] = *ch;
                op += 1;
            }
            op += dec((t1 - t0) as u64, &mut ob[op..]);
            for ch in b" ticks\n" {
                ob[op] = *ch;
                op += 1;
            }
            sys(SYS_KLOG, ob.as_ptr() as u64, op as u64, 0);
        } else {
            klog("netc: ping failed\n");
            exit(1);
        }
        exit(0);
    }
    exit(1);
}

fn conn_round() -> i64 {
    klog("netc: connect 10.0.2.2:9999\n");
    let h = sys(SYS_NET_CONNECT, DST_IP, DST_PORT, 0);
    if h < 0 {
        klog("netc: connect failed\n");
        return -1i64;
    }
    let t0 = sys(SYS_NET_TIME, 0, 0, 0);
    loop {
        let st = sys(SYS_NET_STATE, h as u64, 0, 0);
        if st == 3 {
            break;
        }
        if st == 0 {
            klog("netc: closed during connect\n");
            return -1i64;
        }
        if sys(SYS_NET_TIME, 0, 0, 0) - t0 > 400 {
            klog("netc: connect timeout\n");
            return -1i64;
        }
        sys(SYS_YIELD, 0, 0, 0);
    }
    klog("netc: established\n");
    let mut n = 0i64;
    let t0 = sys(SYS_NET_TIME, 0, 0, 0);
    while (n as usize) < PAYLOAD.len() {
        n = sys(SYS_NET_SEND, h as u64, PAYLOAD.as_ptr() as u64, PAYLOAD.len() as u64);
        if n < 0 {
            klog("netc: send failed\n");
            return -1i64;
        }
        if sys(SYS_NET_TIME, 0, 0, 0) - t0 > 400 {
            klog("netc: send timeout\n");
            return -1i64;
        }
        if (n as usize) < PAYLOAD.len() {
            sys(SYS_YIELD, 0, 0, 0);
        }
    }
    let mut rbuf = [0u8; 128];
    let mut got = 0usize;
    let mut found = false;
    let t0 = sys(SYS_NET_TIME, 0, 0, 0);
    while sys(SYS_NET_TIME, 0, 0, 0) - t0 <= 400 {
        let r = sys(SYS_NET_RECV, h as u64, rbuf.as_mut_ptr() as u64, 128);
        if r < 0 {
            if found {
                break;
            }
            klog("netc: recv eof\n");
            return -1i64;
        }
        if r > 0 {
            got += r as usize;
            if got > rbuf.len() {
                break;
            }
            for i in 0..=(got - PAYLOAD.len().min(got)) {
                if got - i >= PAYLOAD.len() && rbuf[i..i + PAYLOAD.len()] == *PAYLOAD {
                    found = true;
                    break;
                }
            }
            if found {
                break;
            }
        }
        sys(SYS_YIELD, 0, 0, 0);
    }
    if !found {
        klog("netc: recv timeout\n");
        return -1i64;
    }
    klog("netc: echo ok ");
    let mut b = [0u8; 8];
    let n = dec(got as u64, &mut b);
    sys(SYS_KLOG, b.as_ptr() as u64, n as u64, 0);
    klog(" bytes\n");
    sys(SYS_NET_CLOSE, h as u64, 0, 0);
    0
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
