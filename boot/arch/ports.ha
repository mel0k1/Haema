export type owner = enum {
        boot,
        kernel,
        reserved,
};

export type grant = struct {
        base: u16,
        length: u16,
        holder: owner,
};

export const grants: [_]grant = [
        grant { base = 0x3f8, length = 8, holder = owner::boot },
        grant { base = 0x2f8, length = 8, holder = owner::boot },
        grant { base = 0x20, length = 2, holder = owner::kernel },
        grant { base = 0x40, length = 4, holder = owner::kernel },
        grant { base = 0x60, length = 1, holder = owner::kernel },
        grant { base = 0x64, length = 1, holder = owner::kernel },
        grant { base = 0xa0, length = 2, holder = owner::kernel },
        grant { base = 0x80, length = 1, holder = owner::reserved },
];

export fn owner_of(port: u16) (owner | void) = {
        for (let i = 0z; i < len(grants); i += 1) {
                const g = grants[i];
                if (port >= g.base && port < g.base + g.length) {
                        return g.holder;
                };
        };
        return;
};

export fn out8(port: u16, val: u8) void;
export fn in8(port: u16) u8;
export fn out16(port: u16, val: u16) void;
export fn in16(port: u16) u16;
export fn out32(port: u16, val: u32) void;
export fn in32(port: u16) u32;
export fn halt() never;
