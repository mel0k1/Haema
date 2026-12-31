use core::sync::atomic::{AtomicU64, Ordering};

use crate::handoff::Handoff;
use crate::log;

static IDT: AtomicU64 = AtomicU64::new(0);
static GDT: AtomicU64 = AtomicU64::new(0);

pub fn start(info: &Handoff) {
    IDT.store(info.idt_ptr(), Ordering::Relaxed);
    GDT.store(info.gdt_ptr(), Ordering::Relaxed);
    let resp = info.smp_cpus_ptr();
    if resp == 0 {
        log::puts_raw("smp: none\n");
        return;
    }
    let q8 = unsafe { ((resp + 8) as *const u64).read_volatile() };
    let q16 = unsafe { ((resp + 16) as *const u64).read_volatile() };
    let q24 = unsafe { ((resp + 24) as *const u64).read_volatile() };
    let q32 = unsafe { ((resp + 32) as *const u64).read_volatile() };
    let q40 = unsafe { ((resp + 40) as *const u64).read_volatile() };
    let mut msg: [u8; 96] = [0; 96];
    let mut mp = 0usize;
    for ch in b"smp: resp=" {
        msg[mp] = *ch;
        mp += 1;
    }
    for q in [q8, q16, q24, q32, q40] {
        log::hex_raw(q);
        for ch in b" " {
            msg[mp] = *ch;
            mp += 1;
        }
    }
    msg[mp] = b'\n';
    mp += 1;
    log::puts_raw(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
    let mut count = q24;
    let mut cpus = q32;
    if count == 0 || cpus == 0 {
        count = q16;
        cpus = q24;
    }
    if cpus == 0 || count == 0 {
        log::puts_raw("smp: none\n");
        return;
    }
    let mut aps = 0u64;
    let mut i = 0u64;
    while i < count {
        let c = unsafe { ((cpus + i * 8) as *const u64).read_volatile() };
        if c == 0 {
            i += 1;
            continue;
        }
        let lapic = unsafe { ((c + 4) as *const u32).read_volatile() };
        if lapic != 0 {
            aps += 1;
        }
        i += 1;
    }
    let mut msg: [u8; 32] = [0; 32];
    let mut mp = 0usize;
    for ch in b"smp: aps " {
        msg[mp] = *ch;
        mp += 1;
    }
    mp += crate::sched::put_dec_buf(aps, &mut msg[mp..]);
    msg[mp] = b'\n';
    mp += 1;
    log::puts_raw(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
}

#[unsafe(naked)]
#[unsafe(no_mangle)]
pub extern "C" fn haema_ap_entry(cpu_ptr: u64) -> ! {
    core::arch::naked_asm!(
        "cli",
        "mov dx, 0x3f8",
        "mov al, 65",
        "out dx, al",
        "mov al, 80",
        "out dx, al",
        "mov al, 49",
        "out dx, al",
        "mov al, 10",
        "out dx, al",
        "movabs rax, {entry}",
        "jmp rax",
        entry = sym crate::smp::ap_entry_real
    );
}

extern "C" fn ap_entry_real(cpu_ptr: u64) -> ! {
    log::puts_raw("smp: ap enter\n");
    let idx = 1 + unsafe { ((cpu_ptr + 24) as *const u64).read_volatile() };
    crate::cpu::ap_init(idx, unsafe { ((cpu_ptr + 24) as *const u64).read_volatile() });
    log::puts_raw("smp: ap gs\n");
    unsafe {
        core::arch::asm!(
            "lidt [rax]",
            in("rax") IDT.load(Ordering::Relaxed),
            options(nomem, nostack)
        )
    };
    log::puts_raw("smp: ap idt\n");
    crate::mm::load_root(crate::mm::paging::kernel_root());
    crate::cpu::set_idx(idx);
    crate::cpu::set_cur(0);
    log::puts_raw("smp: ap online\n");
    crate::sched::ap_loop();
}
