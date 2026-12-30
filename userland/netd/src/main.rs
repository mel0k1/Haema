#![no_std]
#![no_main]

use core::panic::PanicInfo;

use haemalib::{S_KLOG, S_NET_ACCEPT, S_NET_CLOSE, S_NET_LISTEN, S_NET_RECV, S_NET_SEND, S_YIELD, dec, exit, klog, sys};

const BANNER: &[u8] = b"haema netd: echo ready\n";
const MAX_CONNS: usize = 6;

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let lid = sys(S_NET_LISTEN, 1234, 2, 0);
    if lid < 0 {
        klog(b"netd: listen failed\n");
        exit(1);
    }
    klog(b"netd: listen tcp:1234 backlog 2\n");
    let mut conns = [-1i64; MAX_CONNS];
    let mut cnum = [0u64; MAX_CONNS];
    let mut rbuf = [0u8; 512];
    let mut peer = [0u8; 8];
    let mut ncli = 0u64;
    loop {
        let h = sys(S_NET_ACCEPT, lid as u64, peer.as_mut_ptr() as u64, 0);
        if h > 0 {
            let mut slot = MAX_CONNS;
            for i in 0..MAX_CONNS {
                if conns[i] < 0 {
                    slot = i;
                    break;
                }
            }
            if slot < MAX_CONNS {
                ncli += 1;
                conns[slot] = h;
                cnum[slot] = ncli;
                sys(S_NET_SEND, h as u64, BANNER.as_ptr() as u64, BANNER.len() as u64);
                let mut b = [0u8; 64];
                let mut k = 0;
                b[..13].copy_from_slice(b"netd: client ");
                b[k + 13] = b'0' + (ncli % 10) as u8;
                k += 14;
                b[k..k + 6].copy_from_slice(b" from ");
                k += 6;
                for i in 0..4 {
                    k += dec(peer[i] as u64, &mut b[k..]);
                    if i < 3 {
                        b[k] = b'.';
                        k += 1;
                    }
                }
                b[k] = b':';
                k += 1;
                k += dec(((peer[4] as u64) << 8) | peer[5] as u64, &mut b[k..]);
                b[k] = b'\n';
                k += 1;
                sys(S_KLOG, b.as_ptr() as u64, k as u64, 0);
            } else {
                sys(S_NET_CLOSE, h as u64, 0, 0);
            }
        }
        for i in 0..MAX_CONNS {
            let c = conns[i];
            if c < 0 {
                continue;
            }
            let r = sys(S_NET_RECV, c as u64, rbuf.as_mut_ptr() as u64, 512);
            if r > 0 {
                sys(S_NET_SEND, c as u64, rbuf.as_ptr() as u64, r as u64);
            } else if r < 0 {
                sys(S_NET_CLOSE, c as u64, 0, 0);
                conns[i] = -1;
                let mut line = *b"netd: client 0 closed\n";
                line[13] = b'0' + (cnum[i] % 10) as u8;
                klog(&line);
            }
        }
        sys(S_YIELD, 0, 0, 0);
    }
}

#[panic_handler]
fn panic(_p: &PanicInfo) -> ! {
    klog(b"netd: panic\n");
    exit(2);
}
