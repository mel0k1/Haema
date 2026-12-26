#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

const SYS_OPEN: u64 = 0;
const SYS_WRITE: u64 = 2;
const SYS_RECV: u64 = 5;
const SYS_KLOG: u64 = 8;
const SYS_YIELD: u64 = 4;

/// Wire tags matching haema.protocol (5-word frames, kernel ipc::Message).
const WIRE_BATCH: u64 = 0xa11ce_ba7c;
const WIRE_DATA: u64 = 0xda7a_0001;
const CHUNK: usize = 32;

/// The ramfs append file served by vfsd.
const LOG_PATH: &[u8] = b"/var/log/klog.jsonl";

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

fn put(out: &mut [u8], pos: &mut usize, b: u8) {
    if *pos < out.len() {
        out[*pos] = b;
        *pos += 1;
    }
}

/// Minimal RFC 8259 string escaping for kernel serial text (ASCII).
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

/// Appends one JSONL line for `raw` (batch `no`, line `idx`) via vfsd.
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

/// Splits the reassembled batch into lines and journals each one.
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

fn run() -> ! {
    klog(b"kjournal: journal writer up\n");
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
        if m[0] == WIRE_BATCH {
            unsafe {
                CUR_BATCH = m[1];
                BATCH_LEN = 0;
                WANT_FRAMES = m[3];
            }
        } else if m[0] == WIRE_DATA {
            unsafe {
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
                    if batches % 50 == 1 {
                        klog(b"kjournal: ");
                        put_klog_dec(lines_total);
                        klog(b" lines into /var/log/klog.jsonl\n");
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
