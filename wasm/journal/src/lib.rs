//! freestanding journal guest: runs inside the kernel's WASM sandbox
//! (wasmi), no imports — the DB lives in guest linear memory. The row
//! schema mirrors the bsqlite `journal` table (id, seq, source, level,
//! message) so the sandbox and the Blood server stay in lockstep.
//!
//! Feed contract: `journal_feed(ptr, len)` parses lines "source|message\n"
//! from linear memory and appends rows; returns rows added.
#![no_std]
#![no_main]

use core::panic::PanicInfo;

const MAX_ROWS: usize = 1024;
const SRC_MAX: usize = 16;
const MSG_MAX: usize = 96;
const SCRATCH_LEN: usize = 65536;

#[repr(C)]
struct Row {
    seq: u64,
    level: u8,
    src_len: u8,
    msg_len: u16,
    src: [u8; SRC_MAX],
    msg: [u8; MSG_MAX],
}

impl Row {
    const fn empty() -> Row {
        Row {
            seq: 0,
            level: 0,
            src_len: 0,
            msg_len: 0,
            src: [0; SRC_MAX],
            msg: [0; MSG_MAX],
        }
    }
}

static mut ROWS: [Row; MAX_ROWS] = [const { Row::empty() }; MAX_ROWS];
static mut COUNT: u64 = 0;
static mut NEXT_SEQ: u64 = 1;
static mut SCRATCH: [u8; SCRATCH_LEN] = [0; SCRATCH_LEN];

#[panic_handler]
fn pd(_: &PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

fn add_row(line: &[u8]) -> bool {
    unsafe {
        if COUNT as usize >= MAX_ROWS {
            return false;
        }
        let mut pipe = None;
        for i in 0..line.len() {
            if line[i] == b'|' {
                pipe = Some(i);
                break;
            }
        }
        let (src, msg): (&[u8], &[u8]) = match pipe {
            Some(p) => (&line[..p], &line[p + 1..]),
            None => (b"app" as &[u8], line),
        };
        let idx = COUNT as usize;
        let slot = &mut ROWS[idx];
        slot.seq = NEXT_SEQ;
        NEXT_SEQ += 1;
        slot.level = 0;
        let sn = if src.len() < SRC_MAX { src.len() } else { SRC_MAX };
        slot.src_len = sn as u8;
        let mut i = 0;
        while i < sn {
            slot.src[i] = src[i];
            i += 1;
        }
        let mn = if msg.len() < MSG_MAX { msg.len() } else { MSG_MAX };
        slot.msg_len = mn as u16;
        let mut i = 0;
        while i < mn {
            slot.msg[i] = msg[i];
            i += 1;
        }
        COUNT += 1;
        true
    }
}

/// Host writes the batch into the scratch area first (journal_scratch()
/// gives the offset), then calls journal_feed(scratch, len).
#[no_mangle]
pub extern "C" fn journal_feed(ptr: u32, len: u32) -> i64 {
    let bytes = unsafe { core::slice::from_raw_parts(ptr as *const u8, len as usize) };
    let mut added = 0i64;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            if i > start && add_row(&bytes[start..i]) {
                added += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    if bytes.len() > start && add_row(&bytes[start..]) {
        added += 1;
    }
    added
}

/// Offset of the scratch buffer in linear memory (u32).
#[no_mangle]
pub extern "C" fn journal_scratch() -> i32 {
    unsafe { SCRATCH.as_mut_ptr() as i32 }
}

/// Total rows appended so far.
#[no_mangle]
pub extern "C" fn journal_rows() -> i64 {
    unsafe { COUNT as i64 }
}

/// Copies the last row as "source|message" into `ptr` (max `cap` bytes);
/// returns the length, or -1 when the journal is empty.
#[no_mangle]
pub extern "C" fn journal_last_msg(ptr: u32, cap: u32) -> i64 {
    unsafe {
        if COUNT == 0 {
            return -1;
        }
        let slot = &ROWS[(COUNT - 1) as usize];
        let total = slot.src_len as usize + 1 + slot.msg_len as usize;
        let n = if total < cap as usize { total } else { cap as usize };
        let base = ptr as *mut u8;
        let mut pos = 0usize;
        let mut i = 0usize;
        while pos < n && i < slot.src_len as usize {
            core::ptr::write(base.add(pos), slot.src[i]);
            pos += 1;
            i += 1;
        }
        if pos < n {
            core::ptr::write(base.add(pos), b'|');
            pos += 1;
        }
        let mut i = 0usize;
        while pos < n && i < slot.msg_len as usize {
            core::ptr::write(base.add(pos), slot.msg[i]);
            pos += 1;
            i += 1;
        }
        n as i64
    }
}

/// Re-initializes journal state. The kernel zeroes guest memory after
/// instantiation (it cannot rely on data segments), so counters are set
/// here instead of in static initializers.
#[no_mangle]
pub extern "C" fn journal_init() -> i64 {
    unsafe {
        COUNT = 0;
        NEXT_SEQ = 1;
        for r in ROWS.iter_mut() {
            r.seq = 0;
            r.level = 0;
            r.src_len = 0;
            r.msg_len = 0;
        }
        0i64
    }
}

fn put_u64(base: *mut u8, pos: &mut usize, cap: usize, mut v: u64) {
    let mut d = [0u8; 20];
    let mut i = d.len();
    if v == 0 {
        i -= 1;
        d[i] = b'0';
    }
    while v > 0 {
        i -= 1;
        d[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    while i < d.len() {
        if *pos < cap {
            unsafe { core::ptr::write(base.add(*pos), d[i]) };
        }
        *pos += 1;
        i += 1;
    }
}

fn put_byte(base: *mut u8, pos: &mut usize, cap: usize, b: u8) {
    if *pos < cap {
        unsafe { core::ptr::write(base.add(*pos), b) };
    }
    *pos += 1;
}

/// Serializes all rows as "seq|level|source|message\n" lines into guest
/// memory at `ptr` (capacity `cap`); returns the byte count (may exceed cap,
/// trailing bytes are dropped).
#[no_mangle]
pub extern "C" fn journal_dump(ptr: u32, cap: u32) -> i64 {
    unsafe {
        let base = ptr as *mut u8;
        let cap = cap as usize;
        let mut pos = 0usize;
        let mut i = 0usize;
        while i < COUNT as usize {
            let slot = &ROWS[i];
            put_u64(base, &mut pos, cap, slot.seq);
            put_byte(base, &mut pos, cap, b'|');
            put_byte(base, &mut pos, cap, b'0' + slot.level);
            put_byte(base, &mut pos, cap, b'|');
            let mut k = 0usize;
            while k < slot.src_len as usize {
                put_byte(base, &mut pos, cap, slot.src[k]);
                k += 1;
            }
            put_byte(base, &mut pos, cap, b'|');
            let mut k = 0usize;
            while k < slot.msg_len as usize {
                put_byte(base, &mut pos, cap, slot.msg[k]);
                k += 1;
            }
            put_byte(base, &mut pos, cap, b'\n');
            i += 1;
        }
        pos as i64
    }
}

fn load_row(line: &[u8]) -> bool {
    unsafe {
        if COUNT as usize >= MAX_ROWS {
            return false;
        }
        let mut p1 = None;
        let mut p2 = None;
        let mut p3 = None;
        for i in 0..line.len() {
            if line[i] == b'|' {
                if p1.is_none() {
                    p1 = Some(i);
                } else if p2.is_none() {
                    p2 = Some(i);
                } else if p3.is_none() {
                    p3 = Some(i);
                    break;
                }
            }
        }
        let (a, b, c) = match (p1, p2, p3) {
            (Some(a), Some(b), Some(c)) => (a, b, c),
            _ => return false,
        };
        let mut seq = 0u64;
        let mut k = 0usize;
        while k < a {
            if line[k] >= b'0' && line[k] <= b'9' {
                seq = seq * 10 + (line[k] - b'0') as u64;
            }
            k += 1;
        }
        let level = if b == a + 1 { 0u8 } else { line[a + 1] - b'0' };
        let src = &line[b + 1..c];
        let msg = &line[c + 1..];
        let idx = COUNT as usize;
        let slot = &mut ROWS[idx];
        slot.seq = seq;
        slot.level = level;
        let sn = if src.len() < SRC_MAX { src.len() } else { SRC_MAX };
        slot.src_len = sn as u8;
        let mut i = 0usize;
        while i < sn {
            slot.src[i] = src[i];
            i += 1;
        }
        let mn = if msg.len() < MSG_MAX { msg.len() } else { MSG_MAX };
        slot.msg_len = mn as u16;
        let mut i = 0usize;
        while i < mn {
            slot.msg[i] = msg[i];
            i += 1;
        }
        COUNT += 1;
        if seq + 1 > NEXT_SEQ {
            NEXT_SEQ = seq + 1;
        }
        true
    }
}

/// Restores rows from "seq|level|source|message\n" lines at `ptr`; resets
/// journal state first; returns the number of rows loaded.
#[no_mangle]
pub extern "C" fn journal_load(ptr: u32, len: u32) -> i64 {
    unsafe {
        COUNT = 0;
        NEXT_SEQ = 1;
        for r in ROWS.iter_mut() {
            r.seq = 0;
            r.level = 0;
            r.src_len = 0;
            r.msg_len = 0;
        }
        let bytes = core::slice::from_raw_parts(ptr as *const u8, len as usize);
        let mut added = 0i64;
        let mut start = 0usize;
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'\n' {
                if i > start && load_row(&bytes[start..i]) {
                    added += 1;
                }
                start = i + 1;
            }
            i += 1;
        }
        if bytes.len() > start && load_row(&bytes[start..]) {
            added += 1;
        }
        added
    }
}

/// Current sequence counter (next row gets this).
#[no_mangle]
pub extern "C" fn journal_next_seq() -> i32 {
    unsafe { NEXT_SEQ as i32 }
}
