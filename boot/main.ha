use arch;
use handoff;
use limine;

export fn main() void = {
        arch::init_serial();
        arch::init_gdt();
        arch::init_idt();
        arch::init_pic();
        arch::init_pit(100);
        arch::puts("Haema boot: arch online\n");
        const h = limine::collect();
        arch::puts("Haema boot: handing off to kernel\n");
        handoff::dispatch(&h);
};
