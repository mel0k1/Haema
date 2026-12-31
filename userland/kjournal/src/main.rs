#![no_std]
#![no_main]

use core::panic::PanicInfo;

use haemalib::{PAGE_IN_BASE, S_CLOSE, S_JFEED, S_JLAST, S_JLOAD, S_JSNAP, S_NET_TIME, S_OPEN, S_PAGE_MAP, S_READ, S_RECV, S_REG_FETCH, S_SEND, S_REG_LOAD, S_REG_PULL, S_REG_PUSH, S_WRITE, S_YIELD, WIRE_BATCH, WIRE_DATA, WIRE_IDLE, WIRE_LITMUS, WIRE_PAGE, WIRE_TX, klog, put_dec, sys};


const LOG_PATH: &[u8] = b"/var/log/klog.jsonl";



const SNAP_PATH: &[u8] = b"/var/log/journal.snapshot";



#[panic_handler]
fn pd(_i: &PanicInfo) -> ! {
    klog(b"kjournal: panic\n");
    loop {}
}

#[link_section = ".text.start"]
#[no_mangle]
extern "C" fn _start() -> ! {
    run()
}

static mut BATCH: [u8; 4096] = [0; 4096];
static mut BATCH_LEN: usize = 0;
static mut WANT_FRAMES: u64 = 0;
static mut CUR_BATCH: u64 = 0;
static mut LINE: [u8; 2048] = [0; 2048];
static mut CUR_TAG: u64 = 0;
static mut TX_BUF: [u8; 2048] = [0; 2048];
static mut TX_LEN: usize = 0;
static mut TX_WANT: u64 = 0;
static mut TX_NO: u64 = 0;
static mut FEED: [u8; 4096] = [0; 4096];
static mut WASM_SEEN: bool = false;
static mut SNAP_DONE: bool = false;
static mut SNAP: [u8; 131072] = [0; 131072];
static mut BACK: [u8; 131072] = [0; 131072];
static mut TX_LAST_SEEN: bool = false;
static mut WASM_DIRTY: bool = false;

fn put(out: &mut [u8], pos: &mut usize, b: u8) {
    if *pos < out.len() {
        out[*pos] = b;
        *pos += 1;
    }
}


fn escape(out: &mut [u8], pos: &mut usize, b: u8) {
    const HEX: &[u8] = b"0123456789abcdef";
    match b {
        b'"' | b'\\' => {
            put(out, pos, b'\\');
            put(out, pos, b);
        }
        0x0a => {
            put(out, pos, b'\\');
            put(out, pos, b'n');
        }
        0x09 => {
            put(out, pos, b'\\');
            put(out, pos, b't');
        }
        0x0d => {
            put(out, pos, b'\\');
            put(out, pos, b'r');
        }
        c if c >= 0x80 => {
            put(out, pos, b'\\');
            put(out, pos, b'u');
            put(out, pos, b'0');
            put(out, pos, b'0');
            put(out, pos, HEX[(c >> 4) as usize]);
            put(out, pos, HEX[(c & 0xf) as usize]);
        }
        c if c < 0x20 => {
            put(out, pos, b'\\');
            put(out, pos, b'u');
            put(out, pos, b'0');
            put(out, pos, b'0');
            put(out, pos, HEX[(c >> 4) as usize]);
            put(out, pos, HEX[(c & 0xf) as usize]);
        }
        c => put(out, pos, c),
    }
}

fn put_num(out: &mut [u8], pos: &mut usize, mut v: u64) {
    let mut d = [0u8; 20];
    let mut i = d.len();
    if v == 0 {
        put(out, pos, b'0');
        return;
    }
    while v > 0 {
        i -= 1;
        d[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    while i < d.len() {
        put(out, pos, d[i]);
        i += 1;
    }
}


fn write_line(fd: i64, no: u64, idx: u64, raw: &[u8]) {
    let line = unsafe { &mut LINE };
    let mut pos = 0usize;
    put(line, &mut pos, b'{');
    put(line, &mut pos, b'"');
    put(line, &mut pos, b'b');
    put(line, &mut pos, b'"');
    put(line, &mut pos, b':');
    put_num(line, &mut pos, no);
    put(line, &mut pos, b',');
    put(line, &mut pos, b'"');
    put(line, &mut pos, b'i');
    put(line, &mut pos, b'"');
    put(line, &mut pos, b':');
    put_num(line, &mut pos, idx);
    put(line, &mut pos, b',');
    put(line, &mut pos, b'"');
    put(line, &mut pos, b't');
    put(line, &mut pos, b'"');
    put(line, &mut pos, b':');
    put_num(line, &mut pos, sys(S_NET_TIME, 0, 0, 0) as u64);
    put(line, &mut pos, b',');
    put(line, &mut pos, b'"');
    put(line, &mut pos, b'r');
    put(line, &mut pos, b'"');
    put(line, &mut pos, b':');
    put(line, &mut pos, b'"');
    for k in 0..raw.len() {
        escape(line, &mut pos, raw[k]);
    }
    put(line, &mut pos, b'"');
    put(line, &mut pos, b'}');
    put(line, &mut pos, b'\n');
    let _ = sys(S_WRITE, fd as u64, line.as_ptr() as u64, pos as u64);
}


fn journal_batch(fd: i64, no: u64) -> u64 {
    let data = unsafe { &BATCH[..BATCH_LEN] };
    let mut idx = 0u64;
    let mut lines = 0u64;
    let mut start = 0usize;
    for i in 0..data.len() {
        if data[i] == b'\n' {
            if i > start {
                write_line(fd, no, idx, &data[start..i]);
                idx += 1;
                lines += 1;
            }
            start = i + 1;
        }
    }
    if data.len() > start {
        write_line(fd, no, idx, &data[start..]);
        idx += 1;
        lines += 1;
    }
    lines
}



fn feed_sandbox(lines: &[u8]) -> i64 {
    let feed = unsafe { &mut FEED };
    let n = if lines.len() < feed.len() { lines.len() } else { feed.len() };
    feed[..n].copy_from_slice(&lines[..n]);
    sys(S_JFEED, feed.as_ptr() as u64, n as u64, 0)
}


fn feed_batch() -> i64 {
    let feed = unsafe { &mut FEED };
    let data = unsafe { &BATCH[..BATCH_LEN] };
    let mut pos = 0usize;
    let mut start = 0usize;
    for i in 0..data.len() {
        if data[i] == b'\n' {
            if i > start {
                for c in b"klogd|" {
                    if pos < feed.len() {
                        feed[pos] = *c;
                        pos += 1;
                    }
                }
                if data[start..i].len() < feed.len() - pos {
                    feed[pos..pos + (i - start)].copy_from_slice(&data[start..i]);
                    pos += i - start;
                }
                if pos < feed.len() {
                    feed[pos] = b'\n';
                    pos += 1;
                }
            }
            start = i + 1;
        }
    }
    if data.len() > start {
        for c in b"klogd|" {
            if pos < feed.len() {
                feed[pos] = *c;
                pos += 1;
            }
        }
        let tail = data.len() - start;
        if tail < feed.len() - pos {
            feed[pos..pos + tail].copy_from_slice(&data[start..]);
            pos += tail;
        }
        if pos < feed.len() {
            feed[pos] = b'\n';
            pos += 1;
        }
    }
    feed_sandbox(&feed[..pos])
}


fn write_record(fd: i64, no: u64, key: &[u8], val: &[u8]) {
    let line = unsafe { &mut LINE };
    let mut pos = 0usize;
    for c in b"{\"kind\":\"record\",\"tx\":" {
        put(line, &mut pos, *c);
    }
    put_num(line, &mut pos, no);
    for c in b",\"key\":\"" {
        put(line, &mut pos, *c);
    }
    for k in 0..key.len() {
        escape(line, &mut pos, key[k]);
    }
    for c in b"\",\"val\":\"" {
        put(line, &mut pos, *c);
    }
    for k in 0..val.len() {
        escape(line, &mut pos, val[k]);
    }
    for c in b"\"}\n" {
        put(line, &mut pos, *c);
    }
    let _ = sys(S_WRITE, fd as u64, line.as_ptr() as u64, pos as u64);
}



fn journal_tx(fd: i64, no: u64) -> u64 {
    let data = unsafe { &TX_BUF[..TX_LEN] };
    let mut rows = 0u64;
    let mut start = 0usize;
    let mut pos = 0usize;
    let feed = unsafe { &mut FEED };
    for i in 0..data.len() {
        if data[i] == b'\n' {
            if i > start {
                let mut eq = None;
                for j in start..i {
                    if data[j] == b'=' {
                        eq = Some(j);
                        break;
                    }
                }
                if let Some(e) = eq {
                    write_record(fd, no, &data[start..e], &data[e + 1..i]);
                    rows += 1;
                    for c in b"app|" {
                        if pos < feed.len() {
                            feed[pos] = *c;
                            pos += 1;
                        }
                    }
                    for j in start..i {
                        if pos < feed.len() {
                            feed[pos] = data[j];
                            pos += 1;
                        }
                    }
                    if pos < feed.len() {
                        feed[pos] = b'\n';
                        pos += 1;
                    }
                }
            }
            start = i + 1;
        }
    }
    if data.len() > start {
        let mut eq = None;
        for j in start..data.len() {
            if data[j] == b'=' {
                eq = Some(j);
                break;
            }
        }
        if let Some(e) = eq {
            write_record(fd, no, &data[start..e], &data[e + 1..]);
            rows += 1;
            for c in b"app|" {
                if pos < feed.len() {
                    feed[pos] = *c;
                    pos += 1;
                }
            }
            for j in start..data.len() {
                if pos < feed.len() {
                    feed[pos] = data[j];
                    pos += 1;
                }
            }
            if pos < feed.len() {
                feed[pos] = b'\n';
                pos += 1;
            }
        }
    }
    feed_sandbox(&feed[..pos]);
    rows
}


fn write_file(path: &[u8], bytes: &[u8]) -> i64 {
    let fd = sys(S_OPEN, path.as_ptr() as u64, path.len() as u64, 0);
    if fd < 0 {
        return fd;
    }
    let w = sys(S_WRITE, fd as u64, bytes.as_ptr() as u64, bytes.len() as u64);
    sys(S_CLOSE, fd as u64, 0, 0);
    if w < 0 {
        w
    } else {
        bytes.len() as i64
    }
}


fn read_file(path: &[u8], out: &mut [u8]) -> i64 {
    let fd = sys(S_OPEN, path.as_ptr() as u64, path.len() as u64, 0);
    if fd < 0 {
        return fd;
    }
    let mut got = 0usize;
    while got < out.len() {
        let p = unsafe { out.as_mut_ptr().add(got) };
        let n = sys(S_READ, fd as u64, p as u64, (out.len() - got) as u64);
        if n <= 0 {
            break;
        }
        got += n as usize;
    }
    sys(S_CLOSE, fd as u64, 0, 0);
    got as i64
}




fn restore_sandbox() {
    let snap = unsafe { &mut SNAP };
    let n = read_file(SNAP_PATH, snap);
    if n <= 0 {
        return;
    }
    let mut rows = sys(S_JLOAD, snap.as_ptr() as u64, n as u64, 0);
    for _ in 0..2 {
        if rows >= 0 { break; }
        rows = sys(S_JLOAD, snap.as_ptr() as u64, n as u64, 0);
    }
    if rows >= 0 {
        klog(b"kjournal: wasm restored ");
        put_dec(rows as u64);
        klog(b" rows from snapshot\n");
        let mut rb = [0u8; 4096];
        let rn = sys(S_REG_PULL, rb.as_mut_ptr() as u64, rb.len() as u64, 0);
        if rn > 0 {
            let loaded = sys(S_REG_LOAD, rb.as_mut_ptr() as u64, rn as u64, 0);
            if loaded > 0 {
                klog(b"kjournal: registry restored ");
                put_dec(loaded as u64);
                klog(b" rows\n");
            }
        }
    }
}




fn snapshot_roundtrip(verbose: bool) {
    unsafe {
        let mut fb = [0u8; 4096];
        let fn_len = sys(S_REG_FETCH, fb.as_mut_ptr() as u64, fb.len() as u64, 0);
        if fn_len > 0 {
            let pushed = sys(S_REG_PUSH, fb.as_mut_ptr() as u64, fn_len as u64, 0);
            if pushed > 0 && verbose {
                klog(b"kjournal: registry saved ");
                put_dec(pushed as u64);
                klog(b" rows\n");
            }
        }
    }

    let snap = unsafe { &mut SNAP };
    let n = sys(S_JSNAP, snap.as_ptr() as u64, snap.len() as u64, 0);
    if n <= 0 {
        if verbose {
            klog(b"kjournal: wasm snapshot empty or failed\n");
        }
        return;
    }
    let w = write_file(SNAP_PATH, &snap[..n as usize]);
    if w < 0 {
        if verbose {
            klog(b"kjournal: wasm snapshot write failed\n");
        }
        return;
    }
    if verbose {
        klog(b"kjournal: wasm snapshot ");
        put_dec(n as u64);
        klog(b" bytes\n");
    }
    let back = unsafe { &mut BACK };
    let n2 = read_file(SNAP_PATH, back);
    if n2 <= 0 {
        if verbose {
            klog(b"kjournal: wasm snapshot readback failed n2=");
            if n2 < 0 {
                klog(b"-");
            }
            put_dec(if n2 < 0 { (-n2) as u64 } else { n2 as u64 });
            klog(b"\n");
        }
        return;
    }
    let rows = sys(S_JLOAD, back.as_ptr() as u64, n2 as u64, 0);
    if verbose && rows >= 0 {
        klog(b"kjournal: wasm reloaded rows ");
        put_dec(rows as u64);
        klog(b"\n");
    }
}


fn log_last_row() {
    unsafe {
        if TX_LAST_SEEN {
            return;
        }
        TX_LAST_SEEN = true;
    }
    let snap = unsafe { &mut SNAP };
    let n = sys(S_JLAST, snap.as_ptr() as u64, 256, 0);
    if n > 0 {
        let total = 21 + n as usize;
        let mut out = [0u8; 2048];
        let mut wp = 0usize;
        for ch in b"kjournal: wasm last: " {
            out[wp] = *ch;
            wp += 1;
        }
        for k in 0..n as usize {
            out[wp] = snap[k];
            wp += 1;
        }
        out[wp] = b'\n';
        wp += 1;
        klog(&out[..wp]);
        let _ = total;
    }
}

fn run() -> ! {
    klog(b"kjournal: journal writer up\n");
    restore_sandbox();
    let mut fd: i64 = -1;
    let mut lines_total = 0u64;
    let mut batches = 0u64;
    loop {
        if fd < 0 {
            let o = sys(S_OPEN, LOG_PATH.as_ptr() as u64, LOG_PATH.len() as u64, 0);
            if o < 0 {
                sys(S_YIELD, 0, 0, 0);
                continue;
            }
            fd = o;
            klog(b"kjournal: log file open\n");
        }
        let mut m = [0u64; 5];
        sys(S_RECV, m.as_mut_ptr() as u64, 0, 0);
        if m[0] == WIRE_BATCH || m[0] == WIRE_TX {


            unsafe {
                CUR_TAG = m[0];
                if m[0] == WIRE_BATCH {
                    CUR_BATCH = m[1];
                    BATCH_LEN = 0;
                    WANT_FRAMES = m[3];
                } else {
                    TX_NO = m[1];
                    TX_LEN = 0;
                    TX_WANT = m[3];
                }
            }
        } else if m[0] == WIRE_LITMUS {
            if m[4] != 0 {
                let back = [WIRE_LITMUS, m[1], 0, 0, 0];
                while sys(S_SEND, m[4], back.as_ptr() as u64, 0) < 0 {
                    sys(S_YIELD, 0, 0, 0);
                }
            }
        } else if m[0] == WIRE_PAGE {
            let got = sys(S_PAGE_MAP, m[3], m[1], 0);
            if got > 0 {
                unsafe {
                    let va = PAGE_IN_BASE + m[3] * 4096;
                    let p = va as *const u8;
                    let mut ok = true;
                    let want = b"PAGE";
                    let mut k = 0usize;
                    while k < 4 {
                        if core::ptr::read(p.add(k)) != want[k] {
                            ok = false;
                            break;
                        }
                        k += 1;
                    }
                    if ok {
                        klog(b"kjournal: page recv ok\n");
                    } else {
                        klog(b"kjournal: page recv bad\n");
                    }
                }
            } else {
                klog(b"kjournal: page map denied\n");
            }
        } else if m[0] == WIRE_IDLE {

            unsafe {
                if WASM_SEEN && WASM_DIRTY {
                    WASM_DIRTY = false;
                    snapshot_roundtrip(false);
                }
            }
        } else if m[0] == WIRE_DATA {
            unsafe {
                let tag = CUR_TAG;
                if tag == WIRE_BATCH {
                    if WANT_FRAMES == 0 {
                        continue;
                    }
                    for k in 1..5 {
                        let w = m[k];
                        for j in 0..8 {
                            let byte = ((w >> (j * 8)) & 0xff) as u8;
                            if BATCH_LEN < BATCH.len() && BATCH_LEN < 4096 {
                                BATCH[BATCH_LEN] = byte;
                                BATCH_LEN += 1;
                            }
                        }
                    }
                    WANT_FRAMES -= 1;
                    if WANT_FRAMES == 0 {
                        let no = CUR_BATCH;
                        let n = journal_batch(fd, no);
                        lines_total += n;
                        batches += 1;
                        let added = feed_batch();
                        if added > 0 {
                            WASM_DIRTY = true;
                            if !WASM_SEEN {
                                WASM_SEEN = true;
                                klog(b"kjournal: wasm added ");
                                put_dec(added as u64);
                                klog(b"\n");
                            }
                        }
                        if batches % 50 == 1 {
                            klog(b"kjournal: ");
                            put_dec(lines_total);
                            klog(b" lines into /var/log/klog.jsonl\n");
                        }
                    }
                } else if tag == WIRE_TX {
                    if TX_WANT == 0 {
                        continue;
                    }
                    for k in 1..5 {
                        let w = m[k];
                        for j in 0..8 {
                            let byte = ((w >> (j * 8)) & 0xff) as u8;
                            if TX_LEN < TX_BUF.len() {
                                TX_BUF[TX_LEN] = byte;
                                TX_LEN += 1;
                            }
                        }
                    }
                    TX_WANT -= 1;
                    if TX_WANT == 0 {
                        let no = TX_NO;
                        let n = journal_tx(fd, no);
                        klog(b"kjournal: record tx ");
                        put_dec(no);
                        klog(b": ");
                        put_dec(n);
                        klog(b" records\n");
                        log_last_row();
                        if n > 0 {
                            WASM_DIRTY = true;
                        }
                        if WASM_SEEN {
                            WASM_DIRTY = false;
                            snapshot_roundtrip(true);
                        }
                    }
                }
            }
        }
    }
}

