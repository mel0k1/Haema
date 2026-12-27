#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

const SYS_EXIT: u64 = 7;
const SYS_KLOG: u64 = 8;
const SYS_KLOG_READ: u64 = 9;
const SYS_YIELD: u64 = 4;
const SYS_SEND: u64 = 6;
const SYS_WHOIS: u64 = 10;

/// Journal mailbox service id for S_WHOIS.
const WHO_JOURNAL: u64 = 2;

/// Wire tags matching haema.protocol (5-word frames, kernel ipc::Message).
const WIRE_BATCH: u64 = 0xa11ce_ba7c;
const WIRE_DATA: u64 = 0xda7a_0001;
const WIRE_IDLE: u64 = 0x1d1e_1d1e;
const CHUNK: usize = 32;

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

fn pack64(b: &[u8], at: usize) -> u64 {
    let mut w = 0u64;
    for j in 0..8 {
        let byte = if at + j < b.len() { b[at + j] } else { 0 };
        w |= (byte as u64) << (j * 8);
    }
    w
}

/// Sends one batch as a header frame plus ceil(len/32) data frames. Every
/// frame is retried until the mailbox ring accepts it, so a batch is never
/// torn: the receiver sees whole batches only, in send order.
fn send_frames(mbox: u64, batch_no: u64, data: &[u8]) {
    let n = ((data.len() + CHUNK - 1) / CHUNK) as u64;
    let h = [WIRE_BATCH, batch_no, data.len() as u64, n, 0];
    while sys(SYS_SEND, mbox, h.as_ptr() as u64, 0) < 0 {
        sys(SYS_YIELD, 0, 0, 0);
    }
    let mut off = 0usize;
    while off < data.len() {
        let f = [
            WIRE_DATA,
            pack64(data, off),
            pack64(data, off + 8),
            pack64(data, off + 16),
            pack64(data, off + 24),
        ];
        while sys(SYS_SEND, mbox, f.as_ptr() as u64, 0) < 0 {
            sys(SYS_YIELD, 0, 0, 0);
        }
        off += CHUNK;
    }
}

fn run() -> ! {
    klog(b"klogd: ring reader up\n");
    let mut buf = [0u8; 512];
    let mut drained: u64 = 0;
    let mut batches: u64 = 0;
    let mut journaled: u64 = 0;
    let mut was_busy = false;
    let mut idle_reads: u64 = 0;
    let mut mbox: u64 = 0;
    loop {
        if mbox == 0 {
            let w = sys(SYS_WHOIS, WHO_JOURNAL, 0, 0);
            if w <= 0 {
                sys(SYS_YIELD, 0, 0, 0);
                continue;
            }
            mbox = w as u64;
            klog(b"klogd: journal mailbox found\n");
        }
        let n = sys(SYS_KLOG_READ, buf.as_mut_ptr() as u64, 512, 0);
        if n <= 0 {
            // ring drained: tell the journal when it is time to snapshot,
            // after a short debounce so a writer mid-burst is not cut off
            if was_busy {
                idle_reads += 1;
                if idle_reads >= 16 {
                    let h = [WIRE_IDLE, 0, 0, 0, 0];
                    while sys(SYS_SEND, mbox, h.as_ptr() as u64, 0) < 0 {
                        sys(SYS_YIELD, 0, 0, 0);
                    }
                    was_busy = false;
                    idle_reads = 0;
                }
            }
            sys(SYS_YIELD, 0, 0, 0);
            continue;
        }
        idle_reads = 0;
        was_busy = true;
        drained += n as u64;
        batches += 1;
        send_frames(mbox, batches, &buf[..n as usize]);
        // pace the burst: give the receiver a slice between batches so the
        // kernel pending-stash never overflows and tears a batch
        sys(SYS_YIELD, 0, 0, 0);
        journaled += n as u64;
        if batches % 100 == 1 {
            klog(b"klogd: drained ");
            put_dec(drained);
            klog(b" bytes, journaled ");
            put_dec(journaled);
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
