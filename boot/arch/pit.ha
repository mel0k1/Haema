export fn init_pit(hz: u64) void = {
        const div = (1193182 / hz): u16;
        out8(0x43, 0x36);
        out8(0x40, div: u8);
        out8(0x40, (div >> 8): u8);
};
