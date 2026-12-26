let tss_data: tss = tss {
        res0 = 0,
        rsp0 = 0,
        rsp1 = 0,
        rsp2 = 0,
        res1 = 0,
        ist1 = 0,
        ist2 = 0,
        ist3 = 0,
        ist4 = 0,
        ist5 = 0,
        ist6 = 0,
        ist7 = 0,
        res2 = 0,
        res3 = 0,
        iopb = 103,
};

let ist_stack: [16384]u8 = [0...];

export fn set_rsp0(v: u64) void = {
	tss_data.rsp0 = v;
};

type tss = struct @packed {
        res0: u32,
        rsp0: u64,
        rsp1: u64,
        rsp2: u64,
        res1: u64,
        ist1: u64,
        ist2: u64,
        ist3: u64,
        ist4: u64,
        ist5: u64,
        ist6: u64,
        ist7: u64,
        res2: u64,
        res3: u16,
        iopb: u16,
};
