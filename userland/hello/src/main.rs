#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

const SYS_OPEN: u64 = 0;
const SYS_READ: u64 = 1;
const SYS_WRITE: u64 = 2;
const SYS_CLOSE: u64 = 3;
const SYS_YIELD: u64 = 4;
const SYS_SEND: u64 = 6;
const SYS_EXIT: u64 = 7;
const SYS_KLOG: u64 = 8;
const SYS_WHOIS: u64 = 10;

/// Wire tags matching haema.protocol (5-word frames, kernel ipc::Message).
const WIRE_TX: u64 = 0x7e1a_b1e7;
const WIRE_DATA: u64 = 0xda7a_0001;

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

fn pack64(b: &[u8], at: usize) -> u64 {
    let mut w = 0u64;
    for j in 0..8 {
        let byte = if at + j < b.len() { b[at + j] } else { 0 };
        w |= (byte as u64) << (j * 8);
    }
    w
}

/// Sends one record transaction ("event=boot-ok", "app=hello") to the
/// kjournal mailbox over IPC, retrying until the journal task is up and the
/// mailbox accepts every frame.
fn send_record_tx() {
    let payload = b"event=boot-ok\napp=hello\n";
    let n = ((payload.len() + 31) / 32) as u64;
    let h = [WIRE_TX, 1, payload.len() as u64, n, 0];
    let mbox = loop {
        let w = sys(SYS_WHOIS, 2, 0, 0);
        if w > 0 {
            break w as u64;
        }
        sys(SYS_YIELD, 0, 0, 0);
    };
    while sys(SYS_SEND, mbox, h.as_ptr() as u64, 0) < 0 {
        sys(SYS_YIELD, 0, 0, 0);
    }
    let f = [
        WIRE_DATA,
        pack64(payload, 0),
        pack64(payload, 8),
        pack64(payload, 16),
        pack64(payload, 24),
    ];
    while sys(SYS_SEND, mbox, f.as_ptr() as u64, 0) < 0 {
        sys(SYS_YIELD, 0, 0, 0);
    }
    klog(b"hello: record tx sent\n");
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
    // journal stress: 300 extra lines so the wasm snapshot outgrows the old
    // 8 KiB cap and exercises the expanded snapshot/persist chain
    let mut i: u64 = 0;
    while i < 300 {
        let mut s = *b"hello: stress line 000\n";
        s[19] = b'0' + ((i / 100) % 10) as u8;
        s[20] = b'0' + ((i / 10) % 10) as u8;
        s[21] = b'0' + (i % 10) as u8;
        klog(&s);
        i += 1;
    }
    sys(SYS_CLOSE, c as u64, 0, 0);
    send_record_tx();
    exit(0);
}
