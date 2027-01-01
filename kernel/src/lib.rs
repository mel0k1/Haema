#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

extern crate alloc;

mod blk;
mod cpu;
mod elf;
mod handoff;
mod init;
mod ipc;
mod irq;
mod log;
mod mem;
mod mm;
mod net;
mod persist;
mod registry;
mod sched;
mod smp;
mod syscall;
mod wasm;

use core::fmt::Write;
use core::panic::PanicInfo;

use handoff::Handoff;

unsafe extern "C" {
    #[link_name = "arch.halt"]
    fn arch_halt() -> !;
}

pub fn halt() -> ! {
    unsafe { arch_halt() }
}

struct LogWriter;

impl Write for LogWriter {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        log::puts(s);
        Ok(())
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    log::puts("kernel panic: ");
    let mut w = LogWriter;
    let _ = writeln!(w, "{}", info);
    halt();
}

#[unsafe(no_mangle)]
pub extern "C" fn haema_pfault(frame: *mut u64) -> u64 {
    let vector = unsafe { frame.add(0).read_volatile() };
    let err = unsafe { frame.add(1).read_volatile() };
    if vector == 14 && (err & 0x7) == 0x7 {
        let cr2 = x86_64::registers::control::Cr2::read()
            .map(|a| a.as_u64())
            .unwrap_or(0);
        if mm::cow_resolve(mm::current_root(), cr2) {
            return 0;
        }
    }
    let rip_off = if vector == 14 || vector == 17 { 2 } else { 1 };
    let rip = unsafe { frame.add(rip_off).read_volatile() };
    log::puts("fault: vec=");
    log::dec64(vector);
    log::puts(" err=0x");
    log::hex64(err);
    log::puts(" rip=0x");
    log::hex64(rip);
    log::putc(b'\n');
    sched::fault_kill(frame, vector);
}

#[unsafe(no_mangle)]
pub extern "C" fn haema_fault_info() {
    log::puts("fault task=");
    log::dec64(sched::current_id());
    log::puts(" mod=");
    log::dec64(sched::current_mod());
    log::puts(" sysc=");
    log::dec64(syscall::LAST_SYSCALL.load(core::sync::atomic::Ordering::Relaxed));
    log::puts(" a1=0x");
    log::hex64(syscall::LAST_A1.load(core::sync::atomic::Ordering::Relaxed));
    log::puts(" a2=0x");
    log::hex64(syscall::LAST_A2.load(core::sync::atomic::Ordering::Relaxed));
    log::puts(" a3=0x");
    log::hex64(syscall::LAST_A3.load(core::sync::atomic::Ordering::Relaxed));
    log::putc(b'\n');
}

#[unsafe(no_mangle)]
pub extern "C" fn haema_main(h: *const Handoff) -> ! {
    let info = unsafe { Handoff::read(h) };
    log::puts("Haema kernel online\n");
    log::puts("hhdm=0x");
    log::hex64(info.hhdm_offset());
    log::putc(b'\n');
    log::puts("kernel phys=0x");
    log::hex64(info.kernel_phys());
    log::putc(b'\n');
    log::puts("kernel virt=0x");
    log::hex64(info.kernel_virt());
    log::putc(b'\n');
    log::puts("fb 0x");
    log::hex64(info.fb_addr());
    log::puts(" ");
    log::dec64(info.fb_width());
    log::puts("x");
    log::dec64(info.fb_height());
    log::puts("x");
    log::dec64(info.fb_bpp());
    log::putc(b'\n');
    log::puts("memmap entries=");
    log::dec64(info.memmap_len());
    log::putc(b'\n');
    mm::init(&info);
    mm::selftest();
    cpu::init();
    irq::test_timer();
    init::run(&info);
}
