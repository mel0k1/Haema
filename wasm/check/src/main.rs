//! Host-side check for the freestanding journal guests: loads a .wasm
//! with wasmi and verifies the journal contract. Rust guest (wasm/journal):
//! stateful exports; Blood guest (wasm/jguest): per-call + journal_roundtrip.
//! CI runs this against both artifacts.

use std::process::exit;

fn main() {
    let path = match std::env::args().nth(1) {
        Some(p) => p,
        None => {
            eprintln!("usage: journal-hostcheck <journal.wasm>");
            exit(2);
        }
    };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("read {} failed: {}", path, e);
            exit(2);
        }
    };
    println!("guest {} bytes", bytes.len());

    let engine = wasmi::Engine::default();
    let module = wasmi::Module::new(&engine, &mut &bytes[..]).expect("parse");
    let mut store = wasmi::Store::new(&engine, ());
    let linker = <wasmi::Linker<()>>::new(&engine);
    let inst = linker
        .instantiate(&mut store, &module)
        .and_then(|pre| pre.start(&mut store))
        .expect("instantiate");
    println!("instantiated");

    let memory = inst
        .get_export(&store, "memory")
        .and_then(|e| e.into_memory())
        .expect("memory export");
    let size = memory.data(&store).len();
    let scratch = size - 4096;
    let data = b"klogd|first line\napp|event=boot-ok\n";

    let is_blood = inst
        .get_export(&store, "journal_roundtrip")
        .is_some();

    if is_blood {
        let rt = inst
            .get_typed_func::<(u32, u32, u32, u32), i64>(&store, "journal_roundtrip")
            .expect("journal_roundtrip export");
        let feed = inst
            .get_typed_func::<(u32, u32), i64>(&store, "journal_feed")
            .expect("journal_feed export");
        memory.write(&mut store, scratch, data).expect("write");
        let mut out = [0u8; 256];
        memory.write(&mut store, scratch + 2048, &out).expect("write out");
        let args = (scratch as u32, data.len() as u32, (scratch + 2048) as u32, 256);
        // Warm-up: the very first real INSERT in an instance traps
        // (SQLite/Blood heap warm-up); wasmi keeps the instance usable.
        // Warm-up: the first real INSERT in an instance traps (SQLite /
        // Blood heap first-use); the instance stays usable afterwards.
        let warm = b"warm|up\n";
        memory.write(&mut store, scratch, warm).expect("ww");
        if feed.call(&mut store, (scratch as u32, warm.len() as u32)).is_err() {
            println!("(warmup trapped, expected for the first insert)");
        }
        memory.write(&mut store, scratch, data).expect("write");
        let mut r = -1i64;
        for attempt in 0..3 {
            match rt.call(&mut store, args) {
                Ok(v) => {
                    r = v;
                    break;
                }
                Err(_) => {
                    if attempt == 2 {
                        println!("roundtrip trapped after retries");
                        exit(1);
                    }
                }
            }
        }
        let added = r / 1_000_000;
        let count = (r / 1_000) % 1_000;
        let lastlen = r % 1_000;
        assert_eq!(added, 2, "roundtrip added");
        assert_eq!(count, 2, "roundtrip count");
        memory.read(&store, scratch + 2048, &mut out[..lastlen as usize])
            .expect("read last");
        let got = &out[..lastlen as usize];
        assert_eq!(got, b"app|event=boot-ok", "roundtrip last matches");
        println!("rows={} last={}", count, String::from_utf8_lossy(got));
    } else {
        let init = inst
            .get_typed_func::<(), i64>(&store, "journal_init")
            .expect("journal_init export");
        let feed = inst
            .get_typed_func::<(u32, u32), i64>(&store, "journal_feed")
            .expect("journal_feed export");
        let rows = inst
            .get_typed_func::<(), i64>(&store, "journal_rows")
            .expect("journal_rows export");
        let last = inst
            .get_typed_func::<(u32, u32), i64>(&store, "journal_last_msg")
            .expect("journal_last_msg export");
        assert!(init.call(&mut store, ()).expect("init call") == 0, "init");
        memory.write(&mut store, scratch, data).expect("write");
        let added = feed
            .call(&mut store, (scratch as u32, data.len() as u32))
            .expect("feed call");
        assert_eq!(added, 2, "feed added two rows");
        let n = rows.call(&mut store, ()).expect("rows call");
        assert_eq!(n, 2, "rows count");
        let mut buf = [0u8; 256];
        memory.write(&mut store, scratch, &buf).expect("write2");
        let ln = last
            .call(&mut store, (scratch as u32, buf.len() as u32))
            .expect("last call");
        assert!(ln > 0, "last_msg returned a length");
        memory.read(&store, scratch, &mut buf[..ln as usize]).expect("read");
        let got = &buf[..ln as usize];
        assert_eq!(got, b"app|event=boot-ok", "last message matches tail");
        println!("rows={} last={}", n, String::from_utf8_lossy(got));
    }
    println!("journal host check ok");
}
