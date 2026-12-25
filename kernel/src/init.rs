use crate::cpu;
use crate::elf;
use crate::handoff::Handoff;
use crate::log;
use crate::sched;

pub fn run(info: &Handoff) -> ! {
    cpu::init();
    elf::init(info);
    let ring = crate::mm::heap::probe(core::alloc::Layout::from_size_align(4096, 16).unwrap());
    log::ring_init(ring);
    elf::spawn_all();
    log::puts("init: dispatching userland\n");
    sched::dispatch();
}
