use core::sync::atomic::{AtomicU64, Ordering};

use crate::handoff::Handoff;
use crate::log;

static mut IDTR: [u64; 2] = [0, 0];
static mut GDTR: [u64; 2] = [0, 0];
static GDT: AtomicU64 = AtomicU64::new(0);

pub fn start(info: &Handoff) {
    unsafe {
        let idtr = core::ptr::addr_of_mut!(IDTR);
        (*idtr)[0] = 1039;
        (*idtr)[1] = info.idt_ptr();
        let gdtr = core::ptr::addr_of_mut!(GDTR);
        (*gdtr)[0] = 55;
        (*gdtr)[1] = info.gdt_ptr();
    }
    let resp = info.smp_cpus_ptr();
    if resp == 0 {
        log::puts_raw("smp: none\n");
        return;
    }
    let count = unsafe { ((resp + 16) as *const u64).read_volatile() };
    let cpus = unsafe { ((resp + 24) as *const u64).read_volatile() };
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
        "mov rax, offset {idtr}",
        "lidt [rax]",
        "mov rax, offset {gdtr}",
        "lgdt [rax]",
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
        "call {entry}",
        idtr = sym IDTR,
        gdtr = sym GDTR,
        entry = sym crate::smp::ap_entry_real
    );
}

extern "C" fn ap_entry_real(cpu_ptr: u64) -> ! {
    log::puts_raw("smp: ap enter\n");
    let idx = 1 + unsafe { ((cpu_ptr + 24) as *const u64).read_volatile() };
    crate::cpu::ap_init(idx);
    log::puts_raw("smp: ap gs\n");
    crate::mm::load_root(crate::mm::paging::kernel_root());
    crate::cpu::set_idx(idx);
    crate::cpu::set_cur(0);
    crate::cpu::ap_tables(unsafe { ((cpu_ptr + 24) as *const u64).read_volatile() });
    log::puts_raw("smp: ap online\n");
    crate::sched::ap_loop();
}
