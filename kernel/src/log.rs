unsafe extern "C" {
    #[link_name = "arch.write"]
    fn serial_write(byte: u8);
}

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use x86_64::instructions::interrupts;

static UART_LOCK: AtomicBool = AtomicBool::new(false);
static KLOG_LOCK: AtomicBool = AtomicBool::new(false);

const RING_CAP: usize = 16384;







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
    while KLOG_LOCK.swap(true, Ordering::Acquire) {
        core::hint::spin_loop();
    }
    unsafe { serial_write(b) }
    let head = RING.head.load(Ordering::Relaxed);
    unsafe { (*RING.buf.get())[head % RING_CAP] = b };
    RING.head.store(head.wrapping_add(1), Ordering::Relaxed);
    KLOG_LOCK.store(false, Ordering::Release);
}

pub fn rawc(b: u8) {
    unsafe { serial_write(b) }
}

pub fn puts_raw(s: &str) {
    for b in s.as_bytes() {
        rawc(*b);
    }
}

pub fn dec_raw(mut v: u64) {
    if v == 0 {
        rawc(b'0');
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
        rawc(*b);
    }
}

pub fn hex_raw(v: u64) {
    const D: [u8; 16] = *b"0123456789abcdef";
    let mut buf = [0u8; 16];
    let mut i = buf.len();
    let mut x = v;
    loop {
        i -= 1;
        buf[i] = D[(x & 0xf) as usize];
        x >>= 4;
        if x == 0 {
            break;
        }
    }
    for b in &buf[i..] {
        rawc(*b);
    }
}

pub fn puts_atomic(bytes: &[u8]) {
    let enabled = interrupts::are_enabled();
    interrupts::disable();
    while UART_LOCK.swap(true, Ordering::Acquire) {
        core::hint::spin_loop();
    }
    for b in bytes {
        putc(*b);
    }
    UART_LOCK.store(false, Ordering::Release);
    if enabled {
        interrupts::enable();
    }
}

pub fn puts(s: &str) {
    let enabled = interrupts::are_enabled();
    interrupts::disable();
    while UART_LOCK.swap(true, Ordering::Acquire) {
        core::hint::spin_loop();
    }
    for b in s.as_bytes() {
        putc(*b);
    }
    UART_LOCK.store(false, Ordering::Release);
    if enabled {
        interrupts::enable();
    }
}

const HEX: &[u8; 16] = b"0123456789abcdef";

pub fn hex64(v: u64) {
    for i in 0..16 {
        let s = 60 - i * 4;
        putc(HEX[((v >> s) & 0xf) as usize]);
    }
}

pub fn hex_buf(v: u64, buf: &mut [u8]) -> usize {
    let mut i = buf.len();
    let mut x = v;
    if x == 0 {
        i -= 1;
        buf[i] = b'0';
        buf.copy_within(i.., 0);
        return buf.len() - i;
    }
    while x > 0 {
        i -= 1;
        buf[i] = HEX[(x & 0xf) as usize];
        x >>= 4;
    }
    buf.copy_within(i.., 0);
    buf.len() - i
}

pub fn dec_buf(mut v: u64, buf: &mut [u8]) -> usize {
    let mut i = buf.len();
    if v == 0 {
        i -= 1;
        buf[i] = b'0';
        return buf.len() - i;
    }
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    buf.copy_within(i.., 0);
    buf.len() - i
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
