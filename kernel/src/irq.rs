use core::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, Ordering};

use crate::log;
use crate::mm;
use crate::sched;

unsafe extern "C" {
    #[link_name = "arch.in8"]
    fn in8(port: u16) -> u8;
}

pub static TICKS: AtomicU64 = AtomicU64::new(0);

static LAPIC: AtomicPtr<u32> = AtomicPtr::new(core::ptr::null_mut());
static IOAPIC: AtomicPtr<u32> = AtomicPtr::new(core::ptr::null_mut());

const LAPIC_VA: u64 = 0xffff_c000_0000_0000;
const IOAPIC_VA: u64 = 0xffff_c000_0000_1000;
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

fn ioapic_write(reg: u32, val: u32) {
    let base = IOAPIC.load(Ordering::Relaxed);
    if base.is_null() {
        return;
    }
    unsafe {
        base.add(0).write_volatile(reg);
        base.add(4).write_volatile(val);
    }
}

fn ioapic_read(reg: u32) -> u32 {
    let base = IOAPIC.load(Ordering::Relaxed);
    if base.is_null() {
        return 0;
    }
    unsafe {
        base.add(0).write_volatile(reg);
        base.add(4).read_volatile()
    }
}

fn route(gsi: u32, vec: u32) {
    ioapic_write(0x10 + 2 * gsi, vec);
    ioapic_write(0x11 + 2 * gsi, 0);
}

pub fn route_lvl(gsi: u32, vec: u32) {
    ioapic_write(0x10 + 2 * gsi, vec);
    ioapic_write(0x11 + 2 * gsi, 0xa000);
}

pub fn apic_init() {
    let base = rdmsr(MSR_APIC_BASE) & 0xffff_f000;
    mm::map_mmio(LAPIC_VA, base);
    mm::map_mmio(IOAPIC_VA, 0xfec00000);
    let lapic = LAPIC_VA as *mut u32;
    unsafe {
        lapic.add(0x3c).write_volatile(0x100 | 0x3f);
        lapic.add(0xc8).write_volatile(0x10000);
        lapic.add(0xd4).write_volatile(0x10000);
    }
    LAPIC.store(lapic, Ordering::Relaxed);
    IOAPIC.store(IOAPIC_VA as *mut u32, Ordering::Relaxed);
    let ver = ioapic_read(1);
    log::puts("apic: ioapic version ");
    log::hex64(ver as u64);
    log::putc(b'\n');
    route(2, TIMER as u32);
    route(1, KEYBOARD as u32);
}

pub static AP_LAPIC_IDS: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];

pub fn apic_ap_init() {
    let lapic = LAPIC.load(Ordering::Relaxed);
    if lapic.is_null() {
        return;
    }
    unsafe { lapic.add(0x3c).write_volatile(0x100 | 0x3f) };
    log::puts("apic: ap armed\n");
}

pub fn ipi_send(apic_id: u32, vec: u32) {
    let lapic = LAPIC.load(Ordering::Relaxed);
    if lapic.is_null() {
        return;
    }
    unsafe {
        lapic.add(0xc4).write_volatile(apic_id << 24);
        lapic.add(0xc0).write_volatile(vec | 0x4000);
    }
}

pub fn ipi_flush(apic_id: u32) {
    let lapic = LAPIC.load(Ordering::Relaxed);
    if lapic.is_null() {
        return;
    }
    unsafe {
        lapic.add(0xc4).write_volatile(apic_id << 24);
        lapic.add(0xc0).write_volatile(IPI_FLUSH as u32 | 0x4000);
    }
}

pub fn ipi_count() -> u64 {
    IPI_COUNT.load(Ordering::Acquire)
}

fn forward_tick() {
    let mut i = 1usize;
    while i < 8 {
        let id = AP_LAPIC_IDS[i].load(Ordering::Relaxed);
        if id != 0 {
            if FIRST_FWD.fetch_or(1, Ordering::AcqRel) == 0 {
                let mut msg: [u8; 32] = [0; 32];
                let mut mp = 0usize;
                for ch in b"apic: fwd id " {
                    msg[mp] = *ch;
                    mp += 1;
                }
                mp += log::dec_buf(id as u64, &mut msg[mp..]);
                msg[mp] = b'\n';
                mp += 1;
                log::puts(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
            }
            ipi_send(id, TIMER_LOCAL as u32);
        }
        i += 1;
    }
}

pub fn local_ticks() -> u64 {
    LT[1].load(Ordering::Acquire)
}

fn lapic_eoi() {
    let lapic = LAPIC.load(Ordering::Relaxed);
    if !lapic.is_null() {
        unsafe { lapic.add(0x2c).write_volatile(0) };
    }
}

pub fn test_timer() {
    apic_init();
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

pub const NETV: u64 = 34;
const TIMER: u64 = 32;
const KEYBOARD: u64 = 33;
pub const TIMER_LOCAL: u64 = 48;
static FIRST_FWD: AtomicU64 = AtomicU64::new(0);
static UNKNOWN_SEEN: AtomicU64 = AtomicU64::new(0);
static LT_DUMPED: AtomicU64 = AtomicU64::new(0);
static LT_RECV: AtomicU64 = AtomicU64::new(0);

fn lapic_id_now() -> u64 {
    let lapic = LAPIC.load(Ordering::Relaxed);
    if lapic.is_null() {
        return 0;
    }
    unsafe { ((lapic.add(8).read_volatile() >> 24) & 0xff) as u64 }
}
static LT: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
const IPI_FLUSH: u64 = 49;
const YIELD: u64 = 64;
static IPI_COUNT: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn haema_irq(frame: *mut u64) -> u64 {
    let vector = unsafe { *frame.add(16) };
    match vector {
        TIMER => {
            TICKS.fetch_add(1, Ordering::Relaxed);
            crate::net::poll();
            lapic_eoi();
            forward_tick();
            let t = TICKS.load(Ordering::Relaxed);
            if t % 500 == 0 && LT_DUMPED.load(Ordering::Relaxed) != t {
                LT_DUMPED.store(t, Ordering::Relaxed);
                let mut msg: [u8; 32] = [0; 32];
                let mut mp = 0usize;
                for ch in b"apic: lt " {
                    msg[mp] = *ch;
                    mp += 1;
                }
                mp += log::dec_buf(LT[0].load(Ordering::Relaxed), &mut msg[mp..]);
                for ch in b"/" {
                    msg[mp] = *ch;
                    mp += 1;
                }
                mp += log::dec_buf(LT[1].load(Ordering::Relaxed), &mut msg[mp..]);
                msg[mp] = b'\n';
                mp += 1;
                log::puts(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
            }
            sched::tick(frame)
        }
        TIMER_LOCAL => {
            lapic_eoi();
            let ci = crate::cpu::cur_idx() as usize;
            LT[ci].fetch_add(1, Ordering::Relaxed);
            let bit = 1u64 << ci;
            if LT_RECV.fetch_or(bit, Ordering::AcqRel) & bit == 0 {
                let id = lapic_id_now();
                let mut msg: [u8; 48] = [0; 48];
                let mut mp = 0usize;
                for ch in b"apic: recv cpu " {
                    msg[mp] = *ch;
                    mp += 1;
                }
                mp += log::dec_buf(ci as u64, &mut msg[mp..]);
                for ch in b" id " {
                    msg[mp] = *ch;
                    mp += 1;
                }
                mp += log::dec_buf(id, &mut msg[mp..]);
                msg[mp] = b'\n';
                mp += 1;
                log::puts(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
            }
            sched::tick(frame)
        }
        IPI_FLUSH => {
            let root = crate::cpu::cur_root();
            if root != 0 {
                crate::mm::paging::cr3_write_raw(root);
            }
            lapic_eoi();
            IPI_COUNT.fetch_add(1, Ordering::AcqRel);
            0
        }
        KEYBOARD => {
            lapic_eoi();
            let code = unsafe { in8(0x60) };
            keyboard(code);
            0
        }
        NETV => {
            crate::net::irq_handler();
            lapic_eoi();
            0
        }
        YIELD => sched::yield_handler(frame),
        _ => {
            if UNKNOWN_SEEN.fetch_or(1, Ordering::AcqRel) == 0 {
                let mut msg: [u8; 32] = [0; 32];
                let mut mp = 0usize;
                for ch in b"irq: vec " {
                    msg[mp] = *ch;
                    mp += 1;
                }
                mp += log::dec_buf(vector as u64, &mut msg[mp..]);
                msg[mp] = b'\n';
                mp += 1;
                log::puts(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
            }
            lapic_eoi();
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
