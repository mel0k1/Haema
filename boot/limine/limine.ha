use arch;
use handoff;
use rt;

export type request = struct {
        id: [4]u64,
        revision: u64,
        response: nullable *opaque,
};

type hhdm_response = struct {
        revision: u64,
        value: u64,
};

type memmap_entry = struct {
        base: u64,
        length: u64,
        kind: u64,
};

type memmap_response = struct {
        revision: u64,
        entry_count: u64,
        entries: nullable *[*]*memmap_entry,
};

type framebuffer = struct {
        address: nullable *opaque,
        width: u64,
        height: u64,
        pitch: u64,
        bpp: u16,
        memory_model: u8,
        red_size: u8,
        red_shift: u8,
        green_size: u8,
        green_shift: u8,
        blue_size: u8,
        blue_shift: u8,
        pad: [7]u8,
        edid_size: u64,
        edid: nullable *opaque,
        mode_count: u64,
        modes: nullable *opaque,
        upright_rotation: u64,
};

type fb_response = struct {
        revision: u64,
        fb_count: u64,
        framebuffers: nullable *[*]*framebuffer,
};

type addr_response = struct {
        revision: u64,
        physical_base: u64,
        virtual_base: u64,
};

@symbol("limine.hhdm_request") const hhdm_request: request;
@symbol("limine.memmap_request") const memmap_request: request;
@symbol("limine.fb_request") const fb_request: request;
@symbol("limine.kaddr_request") const kaddr_request: request;
@symbol("limine.stack_request") const stack_request: request;

fn die(msg: str) never = {
        arch::puts(msg);
        arch::putc('\n');
        rt::fail(msg);
};

fn response(rq: *request) (*opaque | void) = {
        match (rq.response) {
        case null =>
                return;
        case let p: *opaque =>
                return p;
        };
};

export fn collect() handoff::info = {
        const hh = match (response(&hhdm_request)) {
        case void =>
                die("limine: no hhdm response");
        case let p: *opaque =>
                yield (p: *hhdm_response).value;
        };
        const mm = match (response(&memmap_request)) {
        case void =>
                die("limine: no memmap response");
        case let p: *opaque =>
                yield p: *memmap_response;
        };
        const fb = match (response(&fb_request)) {
        case void =>
                die("limine: no framebuffer response");
        case let p: *opaque =>
                yield p: *fb_response;
        };
        const ka = match (response(&kaddr_request)) {
        case void =>
                die("limine: no executable address response");
        case let p: *opaque =>
                yield p: *addr_response;
        };
        if (mm.entry_count == 0 || mm.entries is null) {
                die("limine: empty memory map");
        };
        if (fb.fb_count == 0 || fb.framebuffers is null) {
                die("limine: no framebuffer present");
        };
        const screen = (fb.framebuffers as *[*]*framebuffer)[0];
        const info = handoff::info {
                hhdm_offset = hh,
                kernel_phys = ka.physical_base,
                kernel_virt = ka.virtual_base,
                fb_addr = screen.address: uintptr,
                fb_width = screen.width,
                fb_height = screen.height,
                fb_pitch = screen.pitch,
                fb_bpp = screen.bpp: u64,
                memmap_ptr = (mm.entries as *[*]*memmap_entry): uintptr,
                memmap_len = mm.entry_count,
        };
        return info;
};
