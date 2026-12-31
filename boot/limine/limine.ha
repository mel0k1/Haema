use arch;
use handoff;
use rt;

@symbol("haema_ap_entry") const haema_ap_entry: u64;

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

type kfile_response = struct {
        revision: u64,
        file: nullable *limine_file,
};

export type smp_cpu = struct {
        processor_id: u32,
        lapic_id: u32,
        flags: u64,
        goto_address: u64,
        extra_argument: u64,
};

type smp_response = struct {
        revision: u64,
        flags: u64,
        cpu_count: u64,
        cpus: nullable *[*]*smp_cpu,
};

@symbol("limine.hhdm_request") const hhdm_request: request;
@symbol("limine.memmap_request") const memmap_request: request;
@symbol("limine.fb_request") const fb_request: request;
@symbol("limine.kaddr_request") const kaddr_request: request;
@symbol("limine.kfile_request") const kfile_request: request;
@symbol("limine.smp_request") const smp_request: request;
@symbol("limine.stack_request") const stack_request: request;
@symbol("limine.module_request") const module_request: request;

type limine_file = struct {
        revision: u64,
        address: nullable *opaque,
        fsize: u64,
        path: nullable *u8,
};

type module_response = struct {
        revision: u64,
        module_count: u64,
        modules: nullable *[*]*limine_file,
};

export type mod_info = struct {
        addr: uintptr,
        sz: u64,
};

let mod_table: [8]mod_info = [mod_info { addr = 0, sz = 0 }...];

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
        const kf = match (response(&kfile_request)) {
        case void =>
                die("limine: no kernel file response");
        case let p: *opaque =>
                yield p: *kfile_response;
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
        let nmods = 0u64;
        match (response(&module_request)) {
        case void =>
                void;
        case let p: *opaque =>
                const mres = p: *module_response;
                if (mres.modules is null) {
                        die("limine: module response without modules");
                };
                const arr = (mres.modules as *[*]*limine_file);
                for (let i = 0u64; i < mres.module_count && nmods < len(mod_table): u64; i += 1) {
                        const f = arr[i];
                        mod_table[nmods] = mod_info {
                                addr = f.address: uintptr,
                                sz = f.fsize,
                        };
                        nmods += 1;
                };
        };
        let kfile_ptr = 0: uintptr;
        let kfile_size = 0u64;
        match (kf.file) {
        case null =>
                void;
        case let f: *limine_file =>
                kfile_ptr = f.address: uintptr;
                kfile_size = f.fsize;
        };
        let sm = match (response(&smp_request)) {
        case void =>
                die("limine: no smp response");
        case let p: *opaque =>
                yield p: *smp_response;
        };
        let aps = 0u64;
        let cpus_ptr = 0: uintptr;
        if (sm.cpu_count > 0) {
                match (sm.cpus) {
                case null =>
                        void;
                case let carr: *[*]*smp_cpu =>
                        cpus_ptr = (carr as uintptr);
                        for (let i = 0u64; i < sm.cpu_count; i += 1) {
                                const c = carr[i];
                                if (c.flags & 1 == 0) {
                                        c.goto_address = haema_ap_entry;
                                        c.extra_argument = aps;
                                        aps += 1;
                                };
                        };
                };
        };
        const info = handoff::info {
                hhdm_offset = hh,
                kernel_phys = ka.physical_base,
                kernel_virt = ka.virtual_base,
                kernel_file_ptr = kfile_ptr,
                kernel_file_size = kfile_size,
                smp_cpus_ptr = cpus_ptr,
                smp_cpu_count = sm.cpu_count,
                smp_aps = aps,
                idt_ptr = arch::idt_base(),
                fb_addr = screen.address: uintptr,
                fb_width = screen.width,
                fb_height = screen.height,
                fb_pitch = screen.pitch,
                fb_bpp = screen.bpp: u64,
                memmap_ptr = (mm.entries as *[*]*memmap_entry): uintptr,
                memmap_len = mm.entry_count,
                modules_ptr = &mod_table: uintptr,
                modules_len = nmods,
                grants_ptr = &arch::grants: uintptr,
                grants_len = len(arch::grants): u64,
        };
        return info;
};
