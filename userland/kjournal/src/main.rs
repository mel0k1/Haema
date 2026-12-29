#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

const SYS_OPEN: u64 = 0;
const SYS_READ: u64 = 1;
const SYS_WRITE: u64 = 2;
const SYS_CLOSE: u64 = 3;
const SYS_RECV: u64 = 5;
const SYS_KLOG: u64 = 8;
const SYS_YIELD: u64 = 4;
const SYS_JFEED: u64 = 11;
const SYS_JSNAP: u64 = 12;
const SYS_JLOAD: u64 = 13;
const SYS_JLAST: u64 = 14;


const WIRE_BATCH: u64 = 0xa11ce_ba7c;
const WIRE_DATA: u64 = 0xda7a_0001;
const WIRE_TX: u64 = 0x7e1a_b1e7;
const WIRE_IDLE: u64 = 0x1d1e_1d1e;
const CHUNK: usize = 32;


const LOG_PATH: &[u8] = b"/var/log/klog.jsonl";
const SYS_NET_TIME: u64 = 22;



const SNAP_PATH: &[u8] = b"/var/log/journal.snapshot";

fn sys(n: u64, a1: u64, a2: u64, a3: u64) -> i64 {
    let ret: i64;
    unsafe {
        asm!(
            "syscall",
            inlateout("rax") n => ret,
            in("rdi") a1,
            in("rsi") a2,
            in("rdx") a3,
            out("r10") _,
            out("r8") _,
            out("r9") _,
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack)
        );
    }
    ret
}

fn klog(s: &[u8]) {
    sys(SYS_KLOG, s.as_ptr() as u64, s.len() as u64, 0);
}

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
static mut RECV_N: u64 = 0;

fn put(out: &mut [u8], pos: &mut usize, b: u8) {
    if *pos < out.len() {
        out[*pos] = b;
        *pos += 1;
    }
}


fn escape(out: &mut [u8], pos: &mut usize, b: u8) {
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
        c if c < 0x20 => {
            put(out, pos, b'\\');
            put(out, pos, b'u');
            put(out, pos, b'0');
            put(out, pos, b'0');
            const HEX: &[u8] = b"0123456789abcdef";
            put(out, pos, HEX[(c >> 4) as usize]);
            put(out, pos, HEX[(c & 0xf) as usize]);
        }
        c => put(out, pos, c),
    }
}

fn put_dec(out: &mut [u8], pos: &mut usize, mut v: u64) {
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
    put_dec(line, &mut pos, no);
    put(line, &mut pos, b',');
    put(line, &mut pos, b'"');
    put(line, &mut pos, b'i');
    put(line, &mut pos, b'"');
    put(line, &mut pos, b':');
    put_dec(line, &mut pos, idx);
    put(line, &mut pos, b',');
    put(line, &mut pos, b'"');
    put(line, &mut pos, b't');
    put(line, &mut pos, b'"');
    put(line, &mut pos, b':');
    put_dec(line, &mut pos, sys(SYS_NET_TIME, 0, 0, 0) as u64);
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
    let _ = sys(SYS_WRITE, fd as u64, line.as_ptr() as u64, pos as u64);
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
    sys(SYS_JFEED, feed.as_ptr() as u64, n as u64, 0)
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
    put_dec(line, &mut pos, no);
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
    let _ = sys(SYS_WRITE, fd as u64, line.as_ptr() as u64, pos as u64);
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
    let fd = sys(SYS_OPEN, path.as_ptr() as u64, path.len() as u64, 0);
    if fd < 0 {
        return fd;
    }
    let w = sys(SYS_WRITE, fd as u64, bytes.as_ptr() as u64, bytes.len() as u64);
    sys(SYS_CLOSE, fd as u64, 0, 0);
    if w < 0 {
        w
    } else {
        bytes.len() as i64
    }
}


fn read_file(path: &[u8], out: &mut [u8]) -> i64 {
    let fd = sys(SYS_OPEN, path.as_ptr() as u64, path.len() as u64, 0);
    if fd < 0 {
        return fd;
    }
    let n = sys(SYS_READ, fd as u64, out.as_mut_ptr() as u64, out.len() as u64);
    sys(SYS_CLOSE, fd as u64, 0, 0);
    n
}




fn restore_sandbox() {
    let snap = unsafe { &mut SNAP };
    let n = read_file(SNAP_PATH, snap);
    if n <= 0 {
        return;
    }
    let mut rows = sys(SYS_JLOAD, snap.as_ptr() as u64, n as u64, 0);
    for _ in 0..2 {
        if rows >= 0 { break; }
        rows = sys(SYS_JLOAD, snap.as_ptr() as u64, n as u64, 0);
    }
    if rows >= 0 {
        klog(b"kjournal: wasm restored ");
        put_klog_dec(rows as u64);
        klog(b" rows from snapshot\n");
    }
}




fn snapshot_roundtrip(verbose: bool) {
    
    
    let snap = unsafe { &mut SNAP };
    let n = sys(SYS_JSNAP, snap.as_ptr() as u64, snap.len() as u64, 0);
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
        put_klog_dec(n as u64);
        klog(b" bytes\n");
    }
    let back = unsafe { &mut BACK };
    let n2 = read_file(SNAP_PATH, back);
    if n2 <= 0 {
        if verbose {
            klog(b"kjournal: wasm snapshot readback failed n2=");
            put_klog_dec(if n2 < 0 { (-n2) as u64 } else { 0 });
            klog(b"\n");
        }
        return;
    }
    let rows = sys(SYS_JLOAD, back.as_ptr() as u64, n2 as u64, 0);
    if verbose && rows >= 0 {
        klog(b"kjournal: wasm reloaded rows ");
        put_klog_dec(rows as u64);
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
    let n = sys(SYS_JLAST, snap.as_ptr() as u64, 256, 0);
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
            let o = sys(SYS_OPEN, LOG_PATH.as_ptr() as u64, LOG_PATH.len() as u64, 0);
            if o < 0 {
                sys(SYS_YIELD, 0, 0, 0);
                continue;
            }
            fd = o;
            klog(b"kjournal: log file open\n");
        }
        let mut m = [0u64; 5];
        sys(SYS_RECV, m.as_mut_ptr() as u64, 0, 0);
        unsafe {
            RECV_N += 1;
            if RECV_N % 64 == 1 {
                klog(b"kjournal: spin\n");
            }
        }
        if m[0] == WIRE_BATCH || m[0] == WIRE_TX {


            unsafe {
                CUR_TAG = m[0];
                if m[0] == WIRE_BATCH {
                    CUR_BATCH = m[1];
                    BATCH_LEN = 0;
                    WANT_FRAMES = m[3];
                    klog(b"kjournal: hdr b=");
                    put_klog_dec(m[1]);
                    klog(b" f=");
                    put_klog_dec(m[3]);
                    klog(b"\n");
                } else {
                    TX_NO = m[1];
                    TX_LEN = 0;
                    TX_WANT = m[3];
                }
            }
        } else if m[0] == WIRE_IDLE {
            
            unsafe {
                if WASM_SEEN {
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
                        klog(b"kjournal: staged\n");
                        let n = journal_batch(fd, no);
                        klog(b"kjournal: wrote ");
                        put_klog_dec(n);
                        klog(b"\n");
                        lines_total += n;
                        batches += 1;
                        let added = feed_batch();
                        klog(b"kjournal: fed ");
                        put_klog_dec(added as u64);
                        klog(b"\n");
                        if added > 0 && !WASM_SEEN {
                            WASM_SEEN = true;
                            klog(b"kjournal: wasm added ");
                            put_klog_dec(added as u64);
                            klog(b"\n");
                        }
                        if batches % 50 == 1 {
                            klog(b"kjournal: ");
                            put_klog_dec(lines_total);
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
                        put_klog_dec(no);
                        klog(b": ");
                        put_klog_dec(n);
                        klog(b" records\n");
                        log_last_row();
                        if WASM_SEEN {
                            snapshot_roundtrip(true);
                        }
                    }
                }
            }
        }
    }
}

fn put_klog_dec(mut v: u64) {
    let mut d = [0u8; 20];
    let mut i = d.len();
    if v == 0 {
        klog(b"0");
        return;
    }
    while v > 0 {
        i -= 1;
        d[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    klog(&d[i..]);
}
