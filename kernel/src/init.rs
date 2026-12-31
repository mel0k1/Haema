use crate::cpu;
use crate::elf;
use crate::handoff::Handoff;
use crate::log;
use crate::sched;
use crate::smp;

pub fn run(info: &Handoff) -> ! {
    cpu::init();
    elf::init(info);
    crate::persist::init(info);
    crate::wasm::init(info.modules_len(), elf::module_bytes(4));
    crate::net::init();
    crate::smp::start(info);
    elf::spawn_all();
    log::puts("init: dispatching userland\n");
    sched::dispatch();
}
