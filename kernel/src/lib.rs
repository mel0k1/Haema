#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

extern crate alloc;

mod demo;
mod handoff;
mod ipc;
mod log;
mod mem;
mod mm;
mod sched;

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
pub extern "C" fn haema_main(h: *const Handoff) -> ! {
    let mut sp: u64 = 0;
    unsafe { core::arch::asm!("mov {}, rsp", out(reg) sp) };
    log::puts("rsp0=0x");
    log::hex64(sp);
    log::putc(b'\n');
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
    demo::run();
}
