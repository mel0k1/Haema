use core::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

use crate::log;
use crate::mm;
use crate::sched;

unsafe extern "C" {
    #[link_name = "arch.out8"]
    fn out8(port: u16, val: u8);
    #[link_name = "arch.in8"]
    fn in8(port: u16) -> u8;
}

pub static TICKS: AtomicU64 = AtomicU64::new(0);

static LAPIC: AtomicPtr<u32> = AtomicPtr::new(core::ptr::null_mut());

const LAPIC_VA: u64 = 0xffff_c000_0000_0000;
const MSR_APIC_BASE: u32 = 0x1b;

fn rdmsr(msr: u32) -> u64 {
    let lo: u32;
    let hi: u32;
    unsafe {
        core::arch::asm!(
            "rdmsr",
            in("ecx") msr,
            out("rax") lo,
            out("rdx") hi,
            options(nomem, nostack)
        );
    }
    ((hi as u64) << 32) | lo as u64
}

pub fn virtual_wire() {
    let base = rdmsr(MSR_APIC_BASE) & 0xffff_f000;
    mm::map_mmio(LAPIC_VA, base);
    let lapic = LAPIC_VA as *mut u32;
    unsafe {
        lapic.add(0x3c).write_volatile(0x1ff);
        lapic.add(0xc8).write_volatile(0x10000);
        lapic.add(0xd4).write_volatile(0x700);
    }
    LAPIC.store(lapic, Ordering::Relaxed);
}

fn lapic_eoi() {
    let lapic = LAPIC.load(Ordering::Relaxed);
    if !lapic.is_null() {
        unsafe { lapic.add(0x2c).write_volatile(0) };
    }
}

pub fn test_timer() {
    virtual_wire();
    unsafe { core::arch::asm!("sti", options(nomem, nostack)) };
    let mut spins: u64 = 0;
    while TICKS.load(Ordering::Relaxed) < 5 && spins < 800_000_000 {
        spins += 1;
        core::hint::spin_loop();
    }
    unsafe { core::arch::asm!("cli", options(nomem, nostack)) };
    log::puts("timer ticks ");
    log::dec64(TICKS.load(Ordering::Relaxed));
    log::putc(b'\n');
}

const TIMER: u64 = 32;
const KEYBOARD: u64 = 33;
const YIELD: u64 = 64;
const PIC_CMD: u16 = 0x20;
const PIC_CMD2: u16 = 0xa0;

#[unsafe(no_mangle)]
pub extern "C" fn haema_irq(frame: *mut u64) -> u64 {
    let vector = unsafe { *frame.add(16) };
    match vector {
        TIMER => {
            TICKS.fetch_add(1, Ordering::Relaxed);
            lapic_eoi();
            unsafe { out8(PIC_CMD, 0x20) };
            sched::tick(frame)
        }
        KEYBOARD => {
            lapic_eoi();
            let code = unsafe { in8(0x60) };
            unsafe { out8(PIC_CMD, 0x20) };
            keyboard(code);
            0
        }
        YIELD => sched::yield_handler(frame),
        _ => {
            lapic_eoi();
            if vector >= 40 {
                unsafe { out8(PIC_CMD2, 0x20) };
            }
            unsafe { out8(PIC_CMD, 0x20) };
            0
        }
    }
}

fn keyboard(code: u8) {
    if code >= 0x80 {
        return;
    }
    if let Some(c) = to_ascii(code) {
        log::putc(c);
    }
}

fn to_ascii(code: u8) -> Option<u8> {
    match code {
        0x02..=0x0a => Some(b'1' + (code - 0x02)),
        0x0b => Some(b'0'),
        0x0c => Some(b'-'),
        0x0d => Some(b'='),
        0x0e => Some(0x08),
        0x0f => Some(b'\t'),
        0x10..=0x19 => Some(b'q' + (code - 0x10)),
        0x1a => Some(b'['),
        0x1b => Some(b']'),
        0x1c => Some(b'\n'),
        0x1e..=0x26 => Some(b'a' + (code - 0x1e)),
        0x27 => Some(b';'),
        0x28 => Some(b'\''),
        0x29 => Some(b'`'),
        0x2b => Some(b'\\'),
        0x2c..=0x32 => Some(b'z' + (code - 0x2c)),
        0x33 => Some(b','),
        0x34 => Some(b'.'),
        0x35 => Some(b'/'),
        0x39 => Some(b' '),
        _ => None,
    }
}
