fn lgdt(t: *gdt_ptr) void;

export type entry = struct {
	limit_lo: u16,
	base_lo: u16,
	base_mid: u8,
	access: u8,
	gran: u8,
	base_hi: u8,
};

type gdt_ptr = struct @packed {
	limit: u16,
	base: u64,
};

const table: [3]entry = [
	entry { limit_lo = 0, base_lo = 0, base_mid = 0, access = 0, gran = 0, base_hi = 0 },
	entry { limit_lo = 0, base_lo = 0, base_mid = 0, access = 0x9a, gran = 0x20, base_hi = 0 },
	entry { limit_lo = 0, base_lo = 0, base_mid = 0, access = 0x92, gran = 0, base_hi = 0 },
];

export fn init_gdt() void = {
	const gdt = gdt_ptr {
		limit = (size([3]entry) - 1): u16,
		base = &table: uintptr: u64,
	};
	lgdt(&gdt);
};
