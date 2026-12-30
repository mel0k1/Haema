#![no_std]
#![no_main]

use core::panic::PanicInfo;

use haemalib::{S_EXIT, S_YIELD, klog, sys};

#[panic_handler]
fn panic(_i: &PanicInfo) -> ! {
    sys(S_EXIT, 1, 0, 0);
    loop {
        sys(S_YIELD, 0, 0, 0);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    klog(b"crash: boot, faulting on purpose\n");
    let dead = 0x18 as *const u64;
    let _x = unsafe { dead.read_volatile() };
    loop {
        sys(S_YIELD, 0, 0, 0);
    }
}
