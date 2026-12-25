export fn memcpy(dest: *opaque, src: *const opaque, n: size) void = {
	const d = dest: *[*]u8;
	const s = src: *const [*]u8;
	for (let i = 0z; i < n; i += 1) {
		d[i] = s[i];
	};
};

export fn memmove(dest: *opaque, src: *const opaque, n: size) void = {
	const d = dest: *[*]u8;
	const s = src: *const [*]u8;
	if ((s: uintptr) <= (d: uintptr) && (s: uintptr) + (n: uintptr) > (d: uintptr)) {
		let i = n;
		for (i > 0) {
			i -= 1;
			d[i] = s[i];
		};
	} else {
		for (let i = 0z; i < n; i += 1) {
			d[i] = s[i];
		};
	};
};

export fn memset(dest: *opaque, val: u8, n: size) void = {
	const d = dest: *[*]u8;
	for (let i = 0z; i < n; i += 1) {
		d[i] = val;
	};
};

export fn strcmp(a: str, b: str) bool = {
	const ab = *(&a: *[]u8);
	const bb = *(&b: *[]u8);
	if (len(ab) != len(bb)) {
		return false;
	};
	for (let i = 0z; i < len(ab); i += 1) {
		if (ab[i] != bb[i]) {
			return false;
		};
	};
	return true;
};
