def com1: u16 = 0x3f8;

export fn init_serial() void = {
	out8(com1 + 1, 0x00);
	out8(com1 + 3, 0x80);
	out8(com1, 0x01);
	out8(com1 + 1, 0x00);
	out8(com1 + 3, 0x03);
	out8(com1 + 2, 0xc7);
	out8(com1 + 4, 0x0b);
};

export fn write(byte: u8) void = {
	for (in8(com1 + 5) & 0x20 == 0) void;
	out8(com1, byte);
};

export fn puts(s: str) void = {
	const b = *(&s: *[]u8);
	for (let i = 0z; i < len(b); i += 1) {
		write(b[i]);
	};
};

export fn putc(c: u8) void = {
	write(c);
};

export fn puthex(v: u64) void = {
	const digits = "0123456789abcdef";
	const d = *(&digits: *[]u8);
	for (let n = 0z; n < 16; n += 1) {
		const s = 60 - (n: u64) * 4;
		write(d[(v >> s) & 0xf]);
	};
};
