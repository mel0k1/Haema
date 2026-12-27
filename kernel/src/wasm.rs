use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use spin::Mutex;
use wasmi::{Engine, Linker, Memory, Module, Store, TypedFunc};

/// The freestanding bsqlite-mirror journal: a WASM sandbox hosted by the
/// kernel. The guest (wasm/journal, no imports, exports memory + journal_*)
/// keeps the row schema of the Blood journal table (seq, level, source,
/// message) in its linear memory; kjournal feeds batches and record
/// transactions through S_JFEED.
static SANDBOX: Mutex<Option<Sandbox>> = Mutex::new(None);
static READY: AtomicBool = AtomicBool::new(false);
static LOGGED: AtomicBool = AtomicBool::new(false);

/// Guest call ABI. Plain: the Rust guest (journal_scratch-owned buffer,
/// (ptr, len) exports). Handle: the Blood guest — its state box handle is
/// returned by journal_init and passed as the first u64 argument.
enum Abi {
    Plain {
        feed: TypedFunc<(u32, u32), i64>,
        rows: TypedFunc<(), i64>,
        dump: TypedFunc<(u32, u32), i64>,
        load: TypedFunc<(u32, u32), i64>,
        last: TypedFunc<(u32, u32), i64>,
    },
    Handle {
        handle: u64,
        feed: TypedFunc<(u64, u32, u32), i64>,
        rows: TypedFunc<(u64,), i64>,
        dump: TypedFunc<(u64, u32, u32), i64>,
        load: TypedFunc<(u64, u32, u32), i64>,
        last: TypedFunc<(u64, u32, u32), i64>,
    },
}

struct Sandbox {
    store: Store<()>,
    memory: Memory,
    scratch_off: u32,
    abi: Abi,
    trap_ptr: Option<wasmi::TypedFunc<(), i32>>,
}

/// Loads the journal.wasm module (ISO module 4) and instantiates it.
pub fn init(count: u64, module_bytes: Option<Vec<u8>>) {
    let Some(bytes) = module_bytes else {
        crate::log::puts("wasm: no journal module\n");
        return;
    };
    crate::log::puts("wasm: journal module ");
    crate::log::dec64(bytes.len() as u64);
    crate::log::puts(" bytes\n");
    let engine = Engine::default();
    let Ok(module) = Module::new(&engine, &bytes[..]) else {
        crate::log::puts("wasm: bad module\n");
        return;
    };
    let mut store = Store::new(&engine, ());
    let linker = <Linker<()>>::new(&engine);
    let instance = match linker.instantiate(&mut store, &module).and_then(|pre| pre.start(&mut store)) {
        Ok(inst) => inst,
        Err(_) => {
            crate::log::puts("wasm: instantiate failed\n");
            return;
        }
    };
    let memory = match instance.get_export(&store, "memory").and_then(|e| e.into_memory()) {
        Some(m) => m,
        None => {
            crate::log::puts("wasm: no memory export\n");
            return;
        }
    };
    let init = match instance.get_typed_func::<(), i64>(&store, "journal_init") {
        Ok(f) => f,
        Err(_) => {
            crate::log::puts("wasm: no journal_init\n");
            return;
        }
    };
    // Silent retry: the first real write of a fresh instance can trap
    // (guest runtime first-use); the instance stays usable afterwards.
    let init_ret: i64 = {
        let mut ret = -1i64;
        for _ in 0..3 {
            match init.call(&mut store, ()) {
                Ok(v) => {
                    ret = v;
                    break;
                }
                Err(_) => continue,
            }
        }
        ret
    };
    // Scratch resolution. Plain guests export journal_scratch; handle-ABI
    // guests (non-zero init return) get host-scratch: fresh pages appended
    // to linear memory via memory.grow — the host-scratch fallback. Data
    // segments are NOT zeroed: the Blood guest relies on its own data.
    // Ok is always success: 0 = plain ABI, non-zero = the Blood state box
    // handle (i64 view of a u64 handle, typically negative).
    let scratch_off: u32 = if (init_ret as u64) > 0 {
        match memory.grow(&mut store, wasmi::core::Pages::from(2u16)) {
            Ok(old) => u32::from(old) * 65536,
            Err(_) => {
                crate::log::puts("wasm: host scratch failed\n");
                return;
            }
        }
    } else {
        match instance.get_typed_func::<(), i64>(&store, "journal_scratch") {
            Ok(f) => match f.call(&mut store, ()) {
                Ok(off) if off > 0 && (off as u64) < memory.data(&store).len() as u64 => off as u32,
                _ => host_scratch(&memory, &mut store),
            },
            Err(_) => host_scratch(&memory, &mut store),
        }
    };
    if scratch_off == 0 {
        return;
    }
    let abi = if (init_ret as u64) > 0 {
        let handle = init_ret as u64;
        let feed = match instance.get_typed_func::<(u64, u32, u32), i64>(&store, "journal_feed") {
            Ok(f) => f,
            Err(_) => {
                crate::log::puts("wasm: no journal_feed\n");
                return;
            }
        };
        let rows = match instance.get_typed_func::<(u64,), i64>(&store, "journal_rows") {
            Ok(f) => f,
            Err(_) => {
                crate::log::puts("wasm: no journal_rows\n");
                return;
            }
        };
        let dump = match instance.get_typed_func::<(u64, u32, u32), i64>(&store, "journal_dump") {
            Ok(f) => f,
            Err(_) => {
                crate::log::puts("wasm: no journal_dump\n");
                return;
            }
        };
        let load = match instance.get_typed_func::<(u64, u32, u32), i64>(&store, "journal_load") {
            Ok(f) => f,
            Err(_) => {
                crate::log::puts("wasm: no journal_load\n");
                return;
            }
        };
        let last = match instance.get_typed_func::<(u64, u32, u32), i64>(&store, "journal_last_msg") {
            Ok(f) => f,
            Err(_) => {
                crate::log::puts("wasm: no journal_last_msg\n");
                return;
            }
        };
        Abi::Handle { handle, feed, rows, dump, load, last }
    } else {
        let feed = match instance.get_typed_func::<(u32, u32), i64>(&store, "journal_feed") {
            Ok(f) => f,
            Err(_) => {
                crate::log::puts("wasm: no journal_feed\n");
                return;
            }
        };
        let rows = match instance.get_typed_func::<(), i64>(&store, "journal_rows") {
            Ok(f) => f,
            Err(_) => {
                crate::log::puts("wasm: no journal_rows\n");
                return;
            }
        };
        let dump = match instance.get_typed_func::<(u32, u32), i64>(&store, "journal_dump") {
            Ok(f) => f,
            Err(_) => {
                crate::log::puts("wasm: no journal_dump\n");
                return;
            }
        };
        let load = match instance.get_typed_func::<(u32, u32), i64>(&store, "journal_load") {
            Ok(f) => f,
            Err(_) => {
                crate::log::puts("wasm: no journal_load\n");
                return;
            }
        };
        let last = match instance.get_typed_func::<(u32, u32), i64>(&store, "journal_last_msg") {
            Ok(f) => f,
            Err(_) => {
                crate::log::puts("wasm: no journal_last_msg\n");
                return;
            }
        };
        Abi::Plain { feed, rows, dump, load, last }
    };
    let trap_ptr = instance.get_typed_func::<(), i32>(&store, "__blood_last_trap_ptr").ok();
    *SANDBOX.lock() = Some(Sandbox { store, memory, scratch_off, abi, trap_ptr });
    READY.store(true, Ordering::Relaxed);
    crate::log::puts("wasm: sandbox ready, modules ");
    crate::log::dec64(count);
    crate::log::putc(b'\n');
}

fn host_scratch(memory: &Memory, store: &mut Store<()>) -> u32 {
    crate::log::puts("wasm: scratch host\n");
    match memory.grow(store, wasmi::core::Pages::from(2u16)) {
        Ok(old) => u32::from(old) * 65536,
        Err(_) => {
            crate::log::puts("wasm: host scratch failed\n");
            0
        }
    }
}

/// Feeds one batch of "source|message" lines into the sandbox journal.
/// Returns the sandbox row count, or -1 when the sandbox is not ready.
pub fn feed(lines: &[u8]) -> i64 {
    for _ in 0..3 {
        let r = feed_once(lines);
        if r != -3 {
            return r;
        }
    }
    -3
}

fn feed_once(lines: &[u8]) -> i64 {
    if !READY.load(Ordering::Relaxed) {
        return -1;
    }
    let mut sb = SANDBOX.lock();
    let Some(sb) = sb.as_mut() else {
        return -1;
    };
    let off = sb.scratch_off;
    if sb.memory.write(&mut sb.store, off as usize, lines).is_err() {
        return -3;
    }
    let rows: i64 = match &sb.abi {
        Abi::Plain { feed, rows, .. } => match feed.call(&mut sb.store, (off, lines.len() as u32)) {
            Ok(_) => match rows.call(&mut sb.store, ()) {
                Ok(rows) => rows as i64,
                Err(_) => -4,
            },
            Err(_) => -5,
        },
        Abi::Handle { handle, feed, rows, .. } => {
            match feed.call(&mut sb.store, (*handle, off, lines.len() as u32)) {
                Ok(_) => match rows.call(&mut sb.store, (*handle,)) {
                    Ok(rows) => rows as i64,
                    Err(_) => -4,
                },
                Err(_) => -5,
            }
        }
    };
    // Log the first non-empty feed only: kernel log lines drain into the
    // klog ring and would otherwise feed themselves.
    if rows > 0 && !LOGGED.swap(true, Ordering::Relaxed) {
        crate::log::puts("wasm: +");
        crate::log::dec64(rows as u64);
        crate::log::puts(" rows, total ");
        crate::log::dec64(rows as u64);
        crate::log::putc(b'\n');
    }
    rows
}


/// Serializes sandbox rows ("seq|level|source|message\n" lines) into `buf`;
/// returns the byte count, or a negative error.
pub fn dump(buf: &mut [u8]) -> i64 {
    for _ in 0..3 {
        let r = dump_once(buf);
        if r != -3 {
            return r;
        }
    }
    -3
}

fn dump_once(buf: &mut [u8]) -> i64 {
    if !READY.load(Ordering::Relaxed) {
        return -1;
    }
    let mut sb = SANDBOX.lock();
    let Some(sb) = sb.as_mut() else {
        return -1;
    };
    let off = sb.scratch_off;
    let n: i64 = match &sb.abi {
        Abi::Plain { dump, .. } => match dump.call(&mut sb.store, (off, buf.len() as u32)) {
            Ok(n) => n,
            Err(_) => return -3,
        },
        Abi::Handle { handle, dump, .. } => match dump.call(&mut sb.store, (*handle, off, buf.len() as u32)) {
            Ok(n) => n,
            Err(_) => {
                if let Some(t) = sb.trap_ptr {
                    if let Ok(ptr) = t.call(&mut sb.store, ()) {
                        let mut code = [0u8; 8];
                        if ptr > 0 && sb.memory.read(&sb.store, ptr as usize, &mut code).is_ok() {
                            crate::log::puts("wasm: dump trap ");
                            crate::log::hex64(u64::from_le_bytes(code));
                            crate::log::putc(b'\n');
                        }
                    }
                }
                return -3;
            }
        },
    };
    if n < 0 {
        crate::log::puts("wasm: dump ret ");
        crate::log::dec64(-(n as i64) as u64);
        crate::log::putc(b'\n');
        return -4;
    }
    let n = n as usize;
    if n > buf.len() {
        return -5;
    }
    if sb.memory.read(&sb.store, off as usize, &mut buf[..n]).is_err() {
        return -6;
    }
    n as i64
}

/// Restores rows from "seq|level|source|message\n" lines; resets the
/// sandbox first; returns the row count, or a negative error.
pub fn load(bytes: &[u8]) -> i64 {
    for _ in 0..3 {
        let r = load_once(bytes);
        if r != -3 {
            return r;
        }
    }
    -3
}

fn load_once(bytes: &[u8]) -> i64 {
    if !READY.load(Ordering::Relaxed) {
        return -1;
    }
    let mut sb = SANDBOX.lock();
    let Some(sb) = sb.as_mut() else {
        return -1;
    };
    let off = sb.scratch_off;
    if sb.memory.write(&mut sb.store, off as usize, bytes).is_err() {
        return -3;
    }
    let r = match &sb.abi {
        Abi::Plain { load, .. } => match load.call(&mut sb.store, (off, bytes.len() as u32)) {
            Ok(rows) => rows as i64,
            Err(_) => -4,
        },
        Abi::Handle { handle, load, .. } => match load.call(&mut sb.store, (*handle, off, bytes.len() as u32)) {
            Ok(rows) => rows as i64,
            Err(_) => -4,
        },
    };
    crate::log::puts("wasm: load ret ");
    if r < 0 {
        crate::log::puts("-");
        crate::log::dec64((r as i64).unsigned_abs());
    } else {
        crate::log::dec64(r as u64);
    }
    crate::log::puts(" len=");
    crate::log::dec64(bytes.len() as u64);
    crate::log::putc(b'\n');
    r
}

/// Copies the last row's message into `buf`; returns the length, or a
/// negative error (-1 includes "sandbox not ready").
pub fn last_msg(buf: &mut [u8]) -> i64 {
    for _ in 0..3 {
        let r = last_msg_once(buf);
        if r != -3 {
            return r;
        }
    }
    -3
}

fn last_msg_once(buf: &mut [u8]) -> i64 {
    if !READY.load(Ordering::Relaxed) {
        return -1;
    }
    let mut sb = SANDBOX.lock();
    let Some(sb) = sb.as_mut() else {
        return -1;
    };
    let off = sb.scratch_off;
    let n: i64 = match &sb.abi {
        Abi::Plain { last, .. } => match last.call(&mut sb.store, (off, buf.len() as u32)) {
            Ok(n) => n,
            Err(_) => return -3,
        },
        Abi::Handle { handle, last, .. } => match last.call(&mut sb.store, (*handle, off, buf.len() as u32)) {
            Ok(n) => n,
            Err(_) => return -3,
        },
    };
    if n < 0 {
        crate::log::puts("wasm: dump ret ");
        crate::log::dec64(-(n as i64) as u64);
        crate::log::putc(b'\n');
        return -4;
    }
    let n = n as usize;
    if n > buf.len() {
        return -5;
    }
    if sb.memory.read(&sb.store, off as usize, &mut buf[..n]).is_err() {
        return -6;
    }
    n as i64
}
