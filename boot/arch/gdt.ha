fn lgdt(t: *gdt_ptr) void;
fn ltr(sel: u16) void;

type gdt_ptr = struct @packed {
        limit: u16,
        base: u64,
};

let table: [7]u64 = [
	0,
	0x00209a0000000000,
	0x0000920000000000,
	0,
	0,
	0x0020f30000000000,
	0x0020fb0000000000,
];

let ap_gd = gdt_ptr { limit = 55, base = 0 };

export fn gdt_base() uintptr = {
        ap_gd.base = &table: uintptr: u64;
        return &ap_gd: uintptr;
};

export fn init_gdt() void = {
        const top = (&ist_stack: uintptr: u64 + len(ist_stack): u64) & ~15u64;
        tss_data.rsp0 = top;
        tss_data.ist1 = top;
        const base = &tss_data: uintptr: u64;
        table[3] = 103u64
                | ((base & 0xffff) << 16)
                | (((base >> 16) & 0xff) << 32)
                | (0x89 << 40)
                | (((base >> 24) & 0xff) << 56);
        table[4] = base >> 32;
        const gdt = gdt_ptr {
                limit = (size([7]u64) - 1): u16,
                base = &table: uintptr: u64,
        };
        lgdt(&gdt);
        ltr(0x18);
};
