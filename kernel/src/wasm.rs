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

struct Sandbox {
    store: Store<()>,
    memory: Memory,
    scratch: TypedFunc<(), i32>,
    feed: TypedFunc<(u32, u32), i64>,
    rows: TypedFunc<(), i64>,
    dump: TypedFunc<(u32, u32), i64>,
    load: TypedFunc<(u32, u32), i64>,
    last: TypedFunc<(u32, u32), i64>,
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
    let scratch = match instance.get_typed_func::<(), i32>(&store, "journal_scratch") {
        Ok(f) => f,
        Err(_) => {
            crate::log::puts("wasm: no journal_scratch\n");
            return;
        }
    };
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
    // The wasmi instance under no_std does not apply data segments here, so
    // the guest starts on garbage: zero the whole linear memory and let the
    // guest set its counters via journal_init().
    let memsize = memory.data(&store).len();
    memory.data_mut(&mut store).fill(0);
    let init = match instance.get_typed_func::<(), i64>(&store, "journal_init") {
        Ok(f) => f,
        Err(_) => {
            crate::log::puts("wasm: no journal_init\n");
            return;
        }
    };
    if init.call(&mut store, ()).is_err() {
        crate::log::puts("wasm: journal_init failed\n");
        return;
    }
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
    *SANDBOX.lock() = Some(Sandbox { store, memory, scratch, feed, rows, dump, load, last });
    READY.store(true, Ordering::Relaxed);
    crate::log::puts("wasm: sandbox ready, modules ");
    crate::log::dec64(count);
    crate::log::putc(b'\n');
}

/// Feeds one batch of "source|message" lines into the sandbox journal.
/// Returns the sandbox row count, or -1 when the sandbox is not ready.
pub fn feed(lines: &[u8]) -> i64 {
    if !READY.load(Ordering::Relaxed) {
        return -1;
    }
    let mut sb = SANDBOX.lock();
    let Some(sb) = sb.as_mut() else {
        return -1;
    };
    let off = match sb.scratch.call(&mut sb.store, ()) {
        Ok(off) => off as u32,
        Err(_) => return -2,
    };
    if sb.memory.write(&mut sb.store, off as usize, lines).is_err() {
        return -3;
    }
    match sb.feed.call(&mut sb.store, (off, lines.len() as u32)) {
        Ok(added) => match sb.rows.call(&mut sb.store, ()) {
            Ok(rows) => {
                // Log the first non-empty feed only: kernel log lines drain
                // into the klog ring and would otherwise feed themselves.
                if added > 0 && !LOGGED.swap(true, Ordering::Relaxed) {
                    crate::log::puts("wasm: +");
                    crate::log::dec64(added as u64);
                    crate::log::puts(" rows, total ");
                    crate::log::dec64(rows as u64);
                    crate::log::putc(b'\n');
                }
                rows as i64
            }
            Err(_) => -4,
        },
        Err(_) => -5,
    }
}


/// Serializes sandbox rows ("seq|level|source|message\n" lines) into `buf`;
/// returns the byte count, or a negative error.
pub fn dump(buf: &mut [u8]) -> i64 {
    if !READY.load(Ordering::Relaxed) {
        return -1;
    }
    let mut sb = SANDBOX.lock();
    let Some(sb) = sb.as_mut() else {
        return -1;
    };
    let off = match sb.scratch.call(&mut sb.store, ()) {
        Ok(off) => off as u32,
        Err(_) => return -2,
    };
    let n = match sb.dump.call(&mut sb.store, (off, buf.len() as u32)) {
        Ok(n) => n,
        Err(_) => return -3,
    };
    if n < 0 {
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
    if !READY.load(Ordering::Relaxed) {
        return -1;
    }
    let mut sb = SANDBOX.lock();
    let Some(sb) = sb.as_mut() else {
        return -1;
    };
    let off = match sb.scratch.call(&mut sb.store, ()) {
        Ok(off) => off as u32,
        Err(_) => return -2,
    };
    if sb.memory.write(&mut sb.store, off as usize, bytes).is_err() {
        return -3;
    }
    match sb.load.call(&mut sb.store, (off, bytes.len() as u32)) {
        Ok(rows) => rows as i64,
        Err(_) => -4,
    }
}

/// Copies the last row's message into `buf`; returns the length, or a
/// negative error (-1 includes "sandbox not ready").
pub fn last_msg(buf: &mut [u8]) -> i64 {
    if !READY.load(Ordering::Relaxed) {
        return -1;
    }
    let mut sb = SANDBOX.lock();
    let Some(sb) = sb.as_mut() else {
        return -1;
    };
    let off = match sb.scratch.call(&mut sb.store, ()) {
        Ok(off) => off as u32,
        Err(_) => return -2,
    };
    let n = match sb.last.call(&mut sb.store, (off, buf.len() as u32)) {
        Ok(n) => n,
        Err(_) => return -3,
    };
    if n < 0 {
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
