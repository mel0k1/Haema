fn lidt(t: *idt_ptr) void;

export type gate = struct {
        offset_lo: u16,
        selector: u16,
        ist: u8,
        attr: u8,
        offset_mid: u16,
        offset_hi: u32,
        res: u32,
};

type idt_ptr = struct @packed {
        limit: u16,
        base: u64,
};

@symbol("arch.isr_stub_table") const stubs: [65]u64;

let gates: [256]gate = [gate {
        offset_lo = 0,
        selector = 0,
        ist = 0,
        attr = 0,
        offset_mid = 0,
        offset_hi = 0,
        res = 0,
}...];

fn set_gate(i: u64, h: u64, ist: u8) void = {
        const g = &gates[i];
        g.offset_lo = h: u16;
        g.selector = 0x08;
        g.ist = ist;
        g.attr = 0x8e;
        g.offset_mid = (h >> 16): u16;
        g.offset_hi = (h >> 32): u32;
};

export fn idt_base() uintptr = {
        return &gates: uintptr;
};

export fn init_idt() void = {
        for (let i = 0u64; i < 65; i += 1) {
                const ist: u8 = if (i == 2 || i == 8) 1u8 else 0u8;
                set_gate(i, stubs[i], ist);
        };
        const idt = idt_ptr {
                limit = (size([256]gate) - 1): u16,
                base = &gates: uintptr: u64,
        };
        lidt(&idt);
};

@symbol("haema_fault_info") fn haema_fault_info() void;

fn fault(vector: u64, cr2: u64, rip: u64, err: u64) never = {
        haema_fault_info();
        puts("cpu fault 0x");
        puthex(vector);
        puts(" err 0x");
        puthex(err);
        puts(" cr2 0x");
        puthex(cr2);
        puts(" rip 0x");
        puthex(rip);
        putc('\n');
        halt();
};
