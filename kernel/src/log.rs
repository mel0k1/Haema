unsafe extern "C" {
    #[link_name = "arch.write"]
    fn serial_write(byte: u8);
}

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicUsize, Ordering};

const RING_CAP: usize = 16384;

/// Lock-free log ring: one writer (kernel log calls) and one reader (klogd
/// via S_KLOG_READ). Indices grow monotonically; a slot belongs to whichever
/// side currently owns its index, so plain buffer access is race-free and
/// UnsafeCell suffices. If the writer laps the reader, the reader may observe
/// overwritten bytes — same overwrite semantics as before, klogd drains
/// faster than the kernel logs.
struct Ring {
    buf: UnsafeCell<[u8; RING_CAP]>,
    head: AtomicUsize,
    tail: AtomicUsize,
}

unsafe impl Sync for Ring {}

static RING: Ring = Ring {
    buf: UnsafeCell::new([0; RING_CAP]),
    head: AtomicUsize::new(0),
    tail: AtomicUsize::new(0),
};

pub fn ring_read(dst: *mut u8, max: usize) -> usize {
    let mut n = 0;
    while n < max {
        let tail = RING.tail.load(Ordering::Relaxed);
        if tail == RING.head.load(Ordering::Relaxed) {
            break;
        }
        unsafe { dst.add(n).write((*RING.buf.get())[tail % RING_CAP]) };
        RING.tail.store(tail.wrapping_add(1), Ordering::Relaxed);
        n += 1;
    }
    n
}

pub fn putc(b: u8) {
    unsafe { serial_write(b) }
    let head = RING.head.load(Ordering::Relaxed);
    unsafe { (*RING.buf.get())[head % RING_CAP] = b };
    RING.head.store(head.wrapping_add(1), Ordering::Relaxed);
}

pub fn puts(s: &str) {
    for b in s.as_bytes() {
        putc(*b);
    }
}

const HEX: &[u8; 16] = b"0123456789abcdef";

pub fn hex64(v: u64) {
    for i in 0..16 {
        let s = 60 - i * 4;
        putc(HEX[((v >> s) & 0xf) as usize]);
    }
}

pub fn dec64(mut v: u64) {
    if v == 0 {
        putc(b'0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    for b in &buf[i..] {
        putc(*b);
    }
}
