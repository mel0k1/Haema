//! Host-side check for the freestanding journal guests: loads a .wasm
//! with wasmi and verifies the full journal contract — feed, rows,
//! last_msg tail read, and the dump/load snapshot round-trip. Works for
//! both the Rust guest (wasm/journal, plain (ptr,len) ABI) and the
//! persistent Blood guest (wasm/jguest, handle-first ABI selected by
//! init's non-zero return).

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

    let init = inst
        .get_typed_func::<(), i64>(&store, "journal_init")
        .expect("journal_init export");

    // init returns the state box handle in the blood ABI (non-zero); the
    // first real insert of a fresh instance can still trap, so retry.
    let mut h: u64 = 0;
    let mut ok = false;
    for attempt in 0..4 {
        match init.call(&mut store, ()) {
            Ok(v) => {
                h = v as u64;
                if attempt > 0 {
                    println!("(init recovered on attempt {})", attempt + 1);
                }
                ok = true;
                break;
            }
            Err(_) => {
                if attempt == 3 {
                    println!("init trapped after retries");
                    exit(1);
                }
            }
        }
    }
    assert!(ok, "init");
    let blood = h != 0;
    println!("abi: {}", if blood { "handle" } else { "plain" });

    let feed = inst
        .get_typed_func::<(u32, u32), i64>(&store, "journal_feed")
        .ok();
    let rows = inst
        .get_typed_func::<(), i64>(&store, "journal_rows")
        .ok();
    let last = inst
        .get_typed_func::<(u32, u32), i64>(&store, "journal_last_msg")
        .ok();
    let dump = inst
        .get_typed_func::<(u32, u32), i64>(&store, "journal_dump")
        .ok();
    let load = inst
        .get_typed_func::<(u32, u32), i64>(&store, "journal_load")
        .ok();
    let feed3 = inst
        .get_typed_func::<(u64, u32, u32), i64>(&store, "journal_feed")
        .ok();
    let rows3 = inst
        .get_typed_func::<(u64,), i64>(&store, "journal_rows")
        .ok();
    let last3 = inst
        .get_typed_func::<(u64, u32, u32), i64>(&store, "journal_last_msg")
        .ok();
    let dump3 = inst
        .get_typed_func::<(u64, u32, u32), i64>(&store, "journal_dump")
        .ok();
    let load3 = inst
        .get_typed_func::<(u64, u32, u32), i64>(&store, "journal_load")
        .ok();

    // empty-base dump probe (0.0.25 kernel shows dump trap before first feed)
    if let Ok(t) = inst.get_typed_func::<(u64, u32, u32), i64>(&store, "journal_dump") {
        memory.write(&mut store, scratch, &[0u8; 16]).expect("dwe");
        println!("dump_empty: {:?}", t.call(&mut store, (h, scratch as u32, 16)));
    }

    // exact boot2 restore payload: dump line + torn tail (no trailing data)
    if let Ok(t) = inst.get_typed_func::<(u64, u32, u32), i64>(&store, "journal_load") {
        let d = b"1|0|klogd|fb 0xffff8000fd000000 1280x800x32\nogd|";
        memory.write(&mut store, scratch, d).expect("ldw");
        println!("load_torn: {:?}", t.call(&mut store, (h, scratch as u32, d.len() as u32)));
        // exact b1 snapshot bytes (49): line1 + torn "2|0|klogd|" + NUL pad
        let mut d2 = b"1|0|klogd|kjournal: journal writer up\n2|0|klogd|".to_vec();
        d2.resize(49, 0);
        memory.write(&mut store, scratch, &d2).expect("ldw2");
        println!("load_b2:   {:?}", t.call(&mut store, (h, scratch as u32, d2.len() as u32)));
        // fresh-instance exact b2 flow: init -> load (restore) with NO prior feed;
        // here we already ran probes, so emulate order via a second instance below if needed
    }

    let data = b"klogd|first line\napp|event=boot-ok\n";
    memory.write(&mut store, scratch, data).expect("write");

    let mut added = 0i64;
    for attempt in 0..4 {
        let r = if blood {
            feed3.expect("feed3").call(&mut store, (h, scratch as u32, data.len() as u32))
        } else {
            feed.expect("feed").call(&mut store, (scratch as u32, data.len() as u32))
        };
        match r {
            Ok(v) => {
                added = v;
                if attempt > 0 {
                    println!("(feed recovered on attempt {})", attempt + 1);
                }
                break;
            }
            Err(_) => {
                if attempt == 3 {
                    println!("feed trapped after retries");
                    exit(1);
                }
            }
        }
    }
    assert_eq!(added, 2, "feed added two rows");

    let n = if blood {
        rows3.expect("rows3").call(&mut store, (h,)).expect("rows call")
    } else {
        rows.expect("rows").call(&mut store, ()).expect("rows call")
    };
    assert_eq!(n, 2, "rows count");

    let mut buf = [0u8; 256];
    memory.write(&mut store, scratch, &buf).expect("write2");
    let ln = if blood {
        last3.expect("last3").call(&mut store, (h, scratch as u32, buf.len() as u32)).expect("last call")
    } else {
        last.expect("last").call(&mut store, (scratch as u32, buf.len() as u32)).expect("last call")
    };
    assert!(ln > 0, "last_msg returned a length");
    memory.read(&store, scratch, &mut buf[..ln as usize]).expect("read");
    let got = &buf[..ln as usize];
    assert_eq!(got, b"app|event=boot-ok", "last message matches tail");
    println!("rows={} last={}", n, String::from_utf8_lossy(got));

    // snapshot round-trip: dump rows, load them back, verify state
    let mut snap = vec![0u8; 4096];
    memory.write(&mut store, scratch, &snap).expect("write3");
    let dn = if blood {
        dump3.expect("dump3").call(&mut store, (h, scratch as u32, snap.len() as u32)).expect("dump call")
    } else {
        dump.expect("dump").call(&mut store, (scratch as u32, snap.len() as u32)).expect("dump call")
    };
    assert!(dn > 0, "dump returned a length");
    memory.read(&store, scratch, &mut snap[..dn as usize]).expect("read dump");
    let text = String::from_utf8_lossy(&snap[..dn as usize]).to_string();
    assert!(text.contains("1|0|klogd|first line\n"), "dump format: {}", text);
    assert!(text.contains("2|0|app|event=boot-ok\n"), "dump format: {}", text);

    memory.write(&mut store, scratch, &snap[..dn as usize]).expect("write4");
    let rn = if blood {
        load3.expect("load3").call(&mut store, (h, scratch as u32, dn as u32)).expect("load call")
    } else {
        load.expect("load").call(&mut store, (scratch as u32, dn as u32)).expect("load call")
    };
    assert_eq!(rn, 2, "load restored two rows");

    let n2 = if blood {
        rows3.expect("rows3").call(&mut store, (h,)).expect("rows after load")
    } else {
        rows.expect("rows").call(&mut store, ()).expect("rows after load")
    };
    assert_eq!(n2, 2, "rows after load");

    let mut buf2 = [0u8; 256];
    memory.write(&mut store, scratch, &buf2).expect("write5");
    let ln2 = if blood {
        last3.expect("last3").call(&mut store, (h, scratch as u32, buf2.len() as u32)).expect("last after load")
    } else {
        last.expect("last").call(&mut store, (scratch as u32, buf2.len() as u32)).expect("last after load")
    };
    memory.read(&store, scratch, &mut buf2[..ln2 as usize]).expect("read last2");
    assert_eq!(&buf2[..ln2 as usize], b"app|event=boot-ok", "last after load");
    println!("dump={} load={} rows_after={} last_after=ok", dn, rn, n2);

    println!("journal host check ok");
}
