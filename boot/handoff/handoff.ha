export type info = struct {
	hhdm_offset: u64,
	kernel_phys: u64,
	kernel_virt: u64,
	fb_addr: uintptr,
	fb_width: u64,
	fb_height: u64,
	fb_pitch: u64,
	fb_bpp: u64,
	memmap_ptr: uintptr,
	memmap_len: u64,
	modules_ptr: uintptr,
	modules_len: u64,
	grants_ptr: uintptr,
	grants_len: u64,
	kernel_file_ptr: uintptr,
	kernel_file_size: u64,
	smp_cpus_ptr: uintptr,
	smp_cpu_count: u64,
	smp_aps: u64,
	idt_ptr: uintptr,
};

@symbol("haema_main") fn haema_main(h: *info) never;

export fn dispatch(h: *info) never = {
	haema_main(h);
};
