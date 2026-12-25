const fixed_errors: [_]str = [
	"slice or array access out of bounds",
	"type assertion failed",
	"out of memory",
	"static insert/append exceeds slice capacity",
	"execution reached unreachable code (compiler bug)",
	"slice allocation capacity smaller than initializer",
	"assertion failed",
	"error occurred",
];

export @symbol("rt.abort") fn _abort(path: *str, line: u64, col: u64, msg: str) never = {
	halt();
};

export fn abort_fixed(path: *str, line: u64, col: u64, i: u64) void = {
	halt();
};

export fn fail(msg: str) never = {
	halt();
};

fn halt() never;
