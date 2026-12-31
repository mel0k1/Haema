#![no_std]
#![no_main]

use core::panic::PanicInfo;

use haemalib::{CAP_IO, CAP_NET, S_CAP_GRANT, S_CAP_REVOKE, S_CLOSE, S_FORK, S_OPEN, S_PAGE_SEND, S_PORT_IN, S_PORT_OUT, S_READ, S_RECV, S_SEND, S_WHOIS, S_WRITE, S_YIELD, WIRE_DATA, WIRE_LITMUS, WIRE_TX, dec, exit, klog, pack64, sys};

#[repr(C, align(4096))]
struct TxPage([u8; 4096]);

static mut TXP: TxPage = TxPage([0; 4096]);

fn page_test() {
    unsafe {
        let p = core::ptr::addr_of_mut!(TXP.0) as *mut u8;
        let payload = b"PAGEhello to kjournal via page ipc\n";
        core::ptr::copy_nonoverlapping(payload.as_ptr(), p, payload.len());
    }
    let mbox = loop {
        let nm = b"kjournal";
        let w = sys(S_WHOIS, nm.as_ptr() as u64, nm.len() as u64, 0);
        if w > 0 {
            break w as u64;
        }
        sys(S_YIELD, 0, 0, 0);
    };
    let ptr = unsafe { core::ptr::addr_of!(TXP.0) as *const u8 as u64 };
    let r = sys(S_PAGE_SEND, mbox, ptr, 1);
    if r == 0 {
        klog(b"hello: page sent\n");
    } else {
        klog(b"hello: page send failed\n");
        exit(10);
    }
}


fn fork_test() {
    let pid = sys(S_FORK, 0, 0, 0);
    if pid == 0 {
        klog(b"hello: fork child ok\n");
        exit(21);
    } else if pid > 0 {
        klog(b"hello: fork parent ok\n");
    } else {
        klog(b"hello: fork failed\n");
        exit(11);
    }
}

fn litmus_test() {
    let mbox = loop {
        let nm = b"kjournal";
        let w = sys(S_WHOIS, nm.as_ptr() as u64, nm.len() as u64, 0);
        if w > 0 {
            break w as u64;
        }
        sys(S_YIELD, 0, 0, 0);
    };
    let own = loop {
        let nm = b"hello";
        let w = sys(S_WHOIS, nm.as_ptr() as u64, nm.len() as u64, 0);
        if w > 0 {
            break w as u64;
        }
        sys(S_YIELD, 0, 0, 0);
    };
    let mut m = [0u64; 5];
    let mut got = 0u64;
    let mut ordered = true;
    let n = 500u64;
    let mut i = 0u64;
    while i < n {
        let h = [WIRE_LITMUS, i, 0, 0, own];
        while sys(S_SEND, mbox, h.as_ptr() as u64, 0) < 0 {
            sys(S_YIELD, 0, 0, 0);
        }
        let mut got_back = false;
        while !got_back {
            match sys(S_RECV, m.as_mut_ptr() as u64, 0, 0) {
                0 => {
                    if m[0] == WIRE_LITMUS {
                        if m[1] != i {
                            ordered = false;
                        }
                        got += 1;
                        got_back = true;
                    }
                }
                _ => {
                    sys(S_YIELD, 0, 0, 0);
                }
            }
        }
        i += 1;
    }
    if got == n && ordered {
        klog(b"hello: litmus ok 500\n");
    } else {
        klog(b"hello: litmus bad\n");
        exit(12);
    }
}

fn send_record_tx() {
    let payload = b"event=boot-ok\napp=hello\n";
    let n = ((payload.len() + 31) / 32) as u64;
    let h = [WIRE_TX, 1, payload.len() as u64, n, 0];
    let mbox = loop {
        let nm = b"kjournal";
        let w = sys(S_WHOIS, nm.as_ptr() as u64, nm.len() as u64, 0);
        if w > 0 {
            break w as u64;
        }
        sys(S_YIELD, 0, 0, 0);
    };
    while sys(S_SEND, mbox, h.as_ptr() as u64, 0) < 0 {
        sys(S_YIELD, 0, 0, 0);
    }
    let f = [
        WIRE_DATA,
        pack64(payload, 0),
        pack64(payload, 8),
        pack64(payload, 16),
        pack64(payload, 24),
    ];
    while sys(S_SEND, mbox, f.as_ptr() as u64, 0) < 0 {
        sys(S_YIELD, 0, 0, 0);
    }
    klog(b"hello: record tx sent\n");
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
    let h = sys(S_OPEN, b"/etc/motd".as_ptr() as u64, 9, 0);
    if h < 0 {
        let mut nb = [0u8; 20];
        let nn = dec((0i64 - h) as u64, &mut nb);
        klog(b"hello: open motd err ");
        klog(&nb[..nn]);
        klog(b"\n");
        exit(1);
    }
    let n = sys(S_READ, h as u64, buf.as_mut_ptr() as u64, 200);
    sys(S_CLOSE, h as u64, 0, 0);
    if n < 0 {
        klog(b"hello: read motd failed\n");
        exit(2);
    }
    let c = sys(S_OPEN, b"/dev/console".as_ptr() as u64, 12, 0);
    if c < 0 {
        klog(b"hello: open console failed\n");
        exit(3);
    }
    sys(S_WRITE, c as u64, buf.as_ptr() as u64, n as u64);
    sys(
        S_WRITE,
        c as u64,
        b"hello: ring 3 syscall ok\n".as_ptr() as u64,
        25,
    );
    
    
    let mut i: u64 = 0;
    while i < 300 {
        let mut s = *b"hello: stress line 000\n";
        s[19] = b'0' + ((i / 100) % 10) as u8;
        s[20] = b'0' + ((i / 10) % 10) as u8;
        s[21] = b'0' + (i % 10) as u8;
        klog(&s);
        i += 1;
    }
    sys(S_CLOSE, c as u64, 0, 0);
    let stale = sys(S_READ, h as u64, buf.as_mut_ptr() as u64, 8);
    if stale >= 0 {
        klog(b"hello: stale fd accepted\n");
        exit(6);
    }
    klog(b"hello: stale fd rejected\n");
    let g = sys(S_PORT_IN, 0x80, 0, 0);
    if g < 0 {
        klog(b"hello: port 0x80 denied\n");
        exit(4);
    }
    sys(S_PORT_OUT, 0x80, 0x42, 0);
    let leak = sys(S_PORT_IN, 0x3f8, 0, 0);
    if leak >= 0 {
        klog(b"hello: com1 grant leaked\n");
        exit(5);
    }
    klog(b"hello: port grant enforced\n");
    let own = loop {
        let nm = b"hello";
        let w = sys(S_WHOIS, nm.as_ptr() as u64, nm.len() as u64, 0);
        if w > 0 {
            break w as u64;
        }
        sys(S_YIELD, 0, 0, 0);
    };
    let capped = sys(S_CAP_GRANT, own, CAP_NET, 0);
    if capped == 0 {
        klog(b"hello: grant leaked\n");
        exit(7);
    }
    klog(b"hello: grant capped ok\n");
    let off = sys(S_CAP_REVOKE, own, CAP_IO, 0);
    if off < 0 {
        klog(b"hello: cap revoke failed\n");
        exit(8);
    }
    let still = sys(S_PORT_IN, 0x80, 0, 0);
    if still >= 0 {
        klog(b"hello: revoke ignored\n");
        exit(9);
    }
    klog(b"hello: cap revoke ok\n");
    page_test();
    fork_test();
    litmus_test();
    send_record_tx();
    exit(0);
}
