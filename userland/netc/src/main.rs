#![no_std]
#![no_main]

use core::panic::PanicInfo;

use haemalib::{S_KLOG, S_NET_CLOSE, S_NET_CONNECT, S_NET_PING, S_NET_RECV, S_NET_SEND, S_NET_STATE, S_NET_TIME, S_YIELD, dec, exit, klog, sys};

const DST_IP_GW: u64 = 0x0000_0A00_0202;

const DST_IP: u64 = 0x0000_0A00_0202;
const DST_PORT: u64 = 9999;
const PAYLOAD: &[u8] = b"haema-netc-42\n";

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let r1 = conn_round();
    let r2 = conn_round();
    if r1 == 0 && r2 == 0 {
        klog(b"netc: two conns ok\n");
        let payload = b"haema-icmp";
        let t0 = sys(S_NET_TIME, 0, 0, 0);
        let n = sys(S_NET_PING, DST_IP_GW, payload.as_ptr() as u64, payload.len() as u64);
        let t1 = sys(S_NET_TIME, 0, 0, 0);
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
            sys(S_KLOG, ob.as_ptr() as u64, op as u64, 0);
        } else {
            klog(b"netc: ping failed\n");
            exit(1);
        }
        exit(0);
    }
    exit(1);
}

fn conn_round() -> i64 {
    klog(b"netc: connect 10.0.2.2:9999\n");
    let h = sys(S_NET_CONNECT, DST_IP, DST_PORT, 0);
    if h < 0 {
        klog(b"netc: connect failed\n");
        return -1i64;
    }
    let t0 = sys(S_NET_TIME, 0, 0, 0);
    loop {
        let st = sys(S_NET_STATE, h as u64, 0, 0);
        if st == 3 {
            break;
        }
        if st == 0 {
            klog(b"netc: closed during connect\n");
            return -1i64;
        }
        if sys(S_NET_TIME, 0, 0, 0) - t0 > 400 {
            klog(b"netc: connect timeout\n");
            return -1i64;
        }
        sys(S_YIELD, 0, 0, 0);
    }
    klog(b"netc: established\n");
    let mut n = 0i64;
    let t0 = sys(S_NET_TIME, 0, 0, 0);
    while (n as usize) < PAYLOAD.len() {
        n = sys(S_NET_SEND, h as u64, PAYLOAD.as_ptr() as u64, PAYLOAD.len() as u64);
        if n < 0 {
            klog(b"netc: send failed\n");
            return -1i64;
        }
        if sys(S_NET_TIME, 0, 0, 0) - t0 > 400 {
            klog(b"netc: send timeout\n");
            return -1i64;
        }
        if (n as usize) < PAYLOAD.len() {
            sys(S_YIELD, 0, 0, 0);
        }
    }
    let mut rbuf = [0u8; 128];
    let mut got = 0usize;
    let mut found = false;
    let t0 = sys(S_NET_TIME, 0, 0, 0);
    while sys(S_NET_TIME, 0, 0, 0) - t0 <= 400 {
        let r = sys(S_NET_RECV, h as u64, rbuf.as_mut_ptr() as u64, 128);
        if r < 0 {
            if found {
                break;
            }
            klog(b"netc: recv eof\n");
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
        sys(S_YIELD, 0, 0, 0);
    }
    if !found {
        klog(b"netc: recv timeout\n");
        return -1i64;
    }
    klog(b"netc: echo ok ");
    let mut b = [0u8; 8];
    let n = dec(got as u64, &mut b);
    sys(S_KLOG, b.as_ptr() as u64, n as u64, 0);
    klog(b" bytes\n");
    sys(S_NET_CLOSE, h as u64, 0, 0);
    0
}


#[panic_handler]
fn panic(_p: &PanicInfo) -> ! {
    exit(2)
}
