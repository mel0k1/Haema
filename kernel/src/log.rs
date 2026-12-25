unsafe extern "C" {
    #[link_name = "arch.write"]
    fn serial_write(byte: u8);
}

use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

const RING_CAP: usize = 4096;
static RING: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());
static RING_HEAD: AtomicUsize = AtomicUsize::new(0);
static RING_TAIL: AtomicUsize = AtomicUsize::new(0);

pub fn ring_init(base: *mut u8) {
    RING.store(base, Ordering::Relaxed);
}

pub fn ring_read(dst: *mut u8, max: usize) -> usize {
    let base = RING.load(Ordering::Relaxed);
    if base.is_null() {
        return 0;
    }
    let mut n = 0;
    while n < max {
        let tail = RING_TAIL.load(Ordering::Relaxed);
        if tail == RING_HEAD.load(Ordering::Relaxed) {
            break;
        }
        unsafe { dst.add(n).write(*base.add(tail % RING_CAP)) };
        RING_TAIL.store(tail.wrapping_add(1), Ordering::Relaxed);
        n += 1;
    }
    n
}

pub fn putc(b: u8) {
    unsafe { serial_write(b) }
    let base = RING.load(Ordering::Relaxed);
    if !base.is_null() {
        let head = RING_HEAD.load(Ordering::Relaxed);
        unsafe { base.add(head % RING_CAP).write(b) };
        RING_HEAD.store(head.wrapping_add(1), Ordering::Relaxed);
    }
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
