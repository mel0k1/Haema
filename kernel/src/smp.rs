use core::sync::atomic::{AtomicU64, Ordering};

use crate::cpu::TssData;
use crate::handoff::Handoff;
use crate::log;

static AP_ONLINE: AtomicU64 = AtomicU64::new(0);

#[repr(C, packed)]
pub struct TablePtr {
    pub limit: u16,
    pub base: u64,
}

static mut AP_IDTR: TablePtr = TablePtr {
    limit: 4095,
    base: 0,
};
static mut AP_GDTR: TablePtr = TablePtr {
    limit: 55,
    base: 0,
};
static mut AP_GDTS: [[u64; 7]; 8] = [[0; 7]; 8];
static mut AP_GDTRS: [TablePtr; 8] = [const { TablePtr { limit: 55, base: 0 } }; 8];
static mut AP_TSS: [TssData; 8] = [const { TssData::new() }; 8];

pub fn start(info: &Handoff) {
    unsafe {
        core::ptr::addr_of_mut!(AP_IDTR).write(TablePtr {
            limit: 4095,
            base: info.idt_ptr(),
        });
        core::ptr::addr_of_mut!(AP_GDTR).write(TablePtr {
            limit: 55,
            base: info.gdt_ptr(),
        });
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
    let bsp = unsafe { ((resp + 12) as *const u32).read_volatile() };
    let entries = ap_entry_table();
    let mut aps = 0usize;
    let mut i = 0u64;
    while i < count {
        let c = unsafe { ((cpus + i * 8) as *const u64).read_volatile() };
        i += 1;
        if c == 0 {
            continue;
        }
        let lapic = unsafe { ((c + 4) as *const u32).read_volatile() };
        if lapic == 0 || lapic == bsp {
            continue;
        }
        aps += 1;
    }
    let mut msg: [u8; 32] = [0; 32];
    let mut mp = 0usize;
    for ch in b"smp: aps " {
        msg[mp] = *ch;
        mp += 1;
    }
    mp += crate::sched::put_dec_buf(aps as u64, &mut msg[mp..]);
    msg[mp] = b'\n';
    mp += 1;
    log::puts_raw(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
    let mut armed = 0usize;
    i = 0;
    while i < count && armed < entries.len() {
        let c = unsafe { ((cpus + i * 8) as *const u64).read_volatile() };
        i += 1;
        if c == 0 {
            continue;
        }
        let lapic = unsafe { ((c + 4) as *const u32).read_volatile() };
        if lapic == 0 || lapic == bsp {
            continue;
        }
        let idx = armed as u64 + 1;
        unsafe { ((c + 24) as *mut u64).write_volatile(idx) };
        core::sync::atomic::fence(Ordering::Release);
        unsafe { ((c + 16) as *mut u64).write_volatile(entries[armed]) };
        crate::irq::AP_LAPIC_IDS[idx as usize].store(lapic, Ordering::Relaxed);
        armed += 1;
    }
    if armed > 0 {
        let mut spins = 0u64;
        while AP_ONLINE.load(Ordering::Relaxed) != armed as u64 && spins < 300_000_000 {
            spins += 1;
            core::hint::spin_loop();
        }
        if AP_ONLINE.load(Ordering::Relaxed) == armed as u64 {
            log::puts("smp: ap online\n");
            log::puts("smp: ap idle\n");
            ipi_selftest();
        } else {
            log::puts("smp: ap timeout\n");
        }
    }
}

fn ipi_selftest() {
    let mut k = 0u64;
    let mut i = 1usize;
    while i < 8 {
        let id = crate::irq::AP_LAPIC_IDS[i].load(Ordering::Relaxed);
        if id != 0 {
            crate::irq::ipi_flush(id);
            k += 1;
        }
        i += 1;
    }
    if k == 0 {
        return;
    }
    let mut spins = 0u64;
    while crate::irq::ipi_count() < k && spins < 400_000_000 {
        spins += 1;
        core::hint::spin_loop();
    }
    if crate::irq::ipi_count() >= k {
        log::puts("ipi: flush ok\n");
    } else {
        log::puts("ipi: timeout\n");
    }
    let id = crate::irq::AP_LAPIC_IDS[1].load(Ordering::Relaxed);
    if id != 0 {
        crate::irq::ipi_send(id, crate::irq::TIMER_LOCAL as u32);
        let mut s2 = 0u64;
        while crate::irq::local_ticks() == 0 && s2 < 400_000_000 {
            s2 += 1;
            core::hint::spin_loop();
        }
        if crate::irq::local_ticks() > 0 {
            log::puts("apic: local 1 ok\n");
        } else {
            log::puts("apic: local 0 fail\n");
        }
    }
}

macro_rules! ap_jump {
    ($n:literal, $name:ident) => {
        #[unsafe(naked)]
        pub extern "C" fn $name() -> ! {
            core::arch::naked_asm!(
                "mov edi, {n}",
                "jmp {c}",
                n = const $n,
                c = sym crate::smp::haema_ap_common
            );
        }
    };
}

ap_jump!(0, haema_ap_entry_0);
ap_jump!(1, haema_ap_entry_1);
ap_jump!(2, haema_ap_entry_2);
ap_jump!(3, haema_ap_entry_3);
ap_jump!(4, haema_ap_entry_4);
ap_jump!(5, haema_ap_entry_5);
ap_jump!(6, haema_ap_entry_6);
ap_jump!(7, haema_ap_entry_7);

fn ap_entry_table() -> [u64; 8] {
    [
        haema_ap_entry_0 as extern "C" fn() -> ! as usize as u64,
        haema_ap_entry_1 as extern "C" fn() -> ! as usize as u64,
        haema_ap_entry_2 as extern "C" fn() -> ! as usize as u64,
        haema_ap_entry_3 as extern "C" fn() -> ! as usize as u64,
        haema_ap_entry_4 as extern "C" fn() -> ! as usize as u64,
        haema_ap_entry_5 as extern "C" fn() -> ! as usize as u64,
        haema_ap_entry_6 as extern "C" fn() -> ! as usize as u64,
        haema_ap_entry_7 as extern "C" fn() -> ! as usize as u64,
    ]
}

#[unsafe(naked)]
pub extern "C" fn haema_ap_common() -> ! {
    core::arch::naked_asm!(
        "cli",
        "mov rax, offset {idtr}",
        "lidt [rax]",
        "mov rax, offset {gdtr}",
        "lgdt [rax]",
        "call {entry}",
        idtr = sym AP_IDTR,
        gdtr = sym AP_GDTR,
        entry = sym crate::smp::ap_entry_real
    );
}

extern "C" fn ap_entry_real(idx: u64) -> ! {
    crate::cpu::ap_init(idx);
    crate::mm::paging::cr3_write_raw(crate::mm::paging::kernel_root());
    crate::cpu::set_idx(idx);
    crate::cpu::set_cur(0);
    ap_tables_setup(idx);
    crate::cpu::set_root(crate::mm::paging::kernel_root());
    AP_ONLINE.fetch_add(1, Ordering::Release);
    crate::irq::apic_ap_init();
    let ctx = crate::sched::arm_ap_idle(idx as usize);
    unsafe { crate::sched::enter_first(ctx) }
}

fn ap_tables_setup(idx: u64) {
    unsafe {
        let i = idx as usize;
        let gd = core::ptr::addr_of_mut!(AP_GDTS[i]) as *mut u64;
        gd.add(1).write_volatile(0x00209a0000000000);
        gd.add(2).write_volatile(0x0000920000000000);
        gd.add(5).write_volatile(0x0020f30000000000);
        gd.add(6).write_volatile(0x0020fb0000000000);
        let tbase = core::ptr::addr_of_mut!(AP_TSS[i]) as usize as u64;
        gd.add(3).write_volatile(
            103u64
                | ((tbase & 0xffff) << 16)
                | (((tbase >> 16) & 0xff) << 32)
                | (0x89u64 << 40)
                | (((tbase >> 24) & 0xff) << 56),
        );
        gd.add(4).write_volatile(tbase >> 32);
        let gp = core::ptr::addr_of_mut!(AP_GDTRS[i]);
        core::ptr::addr_of_mut!((*gp).limit).write_volatile(55u16);
        core::ptr::addr_of_mut!((*gp).base).write_volatile(gd as usize as u64);
        let rsp0 = core::ptr::addr_of_mut!(AP_TSS[i].rsp0) as usize as u64;
        crate::cpu::CPUS[i].rsp0.store(rsp0, Ordering::Relaxed);
        crate::cpu::ap_tables(gp as usize as u64);
    }
}
