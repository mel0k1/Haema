use crate::cpu;
use crate::elf;
use crate::handoff::Handoff;
use crate::log;
use crate::sched;

pub fn run(info: &Handoff) -> ! {
    cpu::init();
    elf::init(info);
    elf::spawn_all();
    log::puts("init: dispatching userland\n");
    sched::dispatch();
}
