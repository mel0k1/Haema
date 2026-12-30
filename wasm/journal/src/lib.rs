






#![no_std]
#![no_main]

use core::panic::PanicInfo;

const MAX_ROWS: usize = 2048;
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

const REG_MAX: usize = 32;
const REG_NAME_MAX: usize = 32;

#[repr(C)]
struct RegRow {
    name: [u8; REG_NAME_MAX],
    name_len: u8,
    mbox: u64,
    caps: u64,
}

impl RegRow {
    const fn empty() -> RegRow {
        RegRow {
            name: [0; REG_NAME_MAX],
            name_len: 0,
            mbox: 0,
            caps: 0,
        }
    }
}

static mut REGS: [RegRow; REG_MAX] = [const { RegRow::empty() }; REG_MAX];
static mut REG_COUNT: usize = 0;

fn find_pipe(line: &[u8], after: usize) -> Option<usize> {
    for i in after..line.len() {
        if line[i] == b'|' {
            return Some(i);
        }
    }
    None
}

fn parse_num(line: &[u8], from: usize, to: usize) -> u64 {
    let mut v = 0u64;
    let mut k = from;
    while k < to {
        if line[k] >= b'0' && line[k] <= b'9' {
            v = v * 10 + (line[k] - b'0') as u64;
        }
        k += 1;
    }
    v
}

fn add_reg(line: &[u8]) -> bool {
    unsafe {
        let Some(p1) = find_pipe(line, 0) else {
            return false;
        };
        let Some(p2) = find_pipe(line, p1 + 1) else {
            return false;
        };
        if p2 <= p1 + 1 || line.len() <= p2 + 1 || p1 == 0 || p1 > REG_NAME_MAX {
            return false;
        }
        let mbox = parse_num(line, p1 + 1, p2);
        let caps = parse_num(line, p2 + 1, line.len());
        if mbox == 0 {
            return false;
        }
        for i in 0..REG_COUNT {
            if REGS[i].name_len as usize == p1 && REGS[i].name[..p1] == line[..p1] {
                REGS[i].mbox = mbox;
                REGS[i].caps = caps;
                return true;
            }
        }
        if REG_COUNT >= REG_MAX {
            return false;
        }
        let slot = &mut REGS[REG_COUNT];
        slot.name[..p1].copy_from_slice(&line[..p1]);
        slot.name_len = p1 as u8;
        slot.mbox = mbox;
        slot.caps = caps;
        REG_COUNT += 1;
        true
    }
}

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


#[no_mangle]
pub extern "C" fn journal_scratch() -> i32 {
    unsafe { SCRATCH.as_mut_ptr() as i32 }
}


#[no_mangle]
pub extern "C" fn journal_rows() -> i64 {
    unsafe { COUNT as i64 }
}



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
        let mut r = 0usize;
        while r < REG_COUNT {
            let slot = &REGS[r];
            let mut k = 0usize;
            while k < slot.name_len as usize {
                put_byte(base, &mut pos, cap, slot.name[k]);
                k += 1;
            }
            put_byte(base, &mut pos, cap, b'|');
            put_u64(base, &mut pos, cap, slot.mbox);
            put_byte(base, &mut pos, cap, b'|');
            put_u64(base, &mut pos, cap, slot.caps);
            put_byte(base, &mut pos, cap, b'\n');
            r += 1;
        }
        pos as i64
    }
}

fn load_line(line: &[u8]) -> bool {
    let mut pipes = 0usize;
    for i in 0..line.len() {
        if line[i] == b'|' {
            pipes += 1;
        }
    }
    if pipes >= 3 {
        load_row(line)
    } else if pipes >= 2 {
        add_reg(line)
    } else {
        false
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



#[no_mangle]
pub extern "C" fn journal_load(ptr: u32, len: u32) -> i64 {
    unsafe {
        COUNT = 0;
        NEXT_SEQ = 1;
        REG_COUNT = 0;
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
                if i > start && load_line(&bytes[start..i]) {
                    added += 1;
                }
                start = i + 1;
            }
            i += 1;
        }
        if bytes.len() > start && load_line(&bytes[start..]) {
            added += 1;
        }
        added
    }
}


#[no_mangle]
pub extern "C" fn journal_reg_load(ptr: u32, len: u32) -> i64 {
    unsafe {
        REG_COUNT = 0;
        let bytes = core::slice::from_raw_parts(ptr as *const u8, len as usize);
        let mut added = 0i64;
        let mut start = 0usize;
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'\n' {
                if i > start && add_reg(&bytes[start..i]) {
                    added += 1;
                }
                start = i + 1;
            }
            i += 1;
        }
        if bytes.len() > start && add_reg(&bytes[start..]) {
            added += 1;
        }
        added
    }
}


#[no_mangle]
pub extern "C" fn journal_reg_dump(ptr: u32, cap: u32) -> i64 {
    unsafe {
        let base = ptr as *mut u8;
        let cap = cap as usize;
        let mut pos = 0usize;
        let mut i = 0usize;
        while i < REG_COUNT {
            let slot = &REGS[i];
            let mut k = 0usize;
            while k < slot.name_len as usize {
                put_byte(base, &mut pos, cap, slot.name[k]);
                k += 1;
            }
            put_byte(base, &mut pos, cap, b'|');
            put_u64(base, &mut pos, cap, slot.mbox);
            put_byte(base, &mut pos, cap, b'|');
            put_u64(base, &mut pos, cap, slot.caps);
            put_byte(base, &mut pos, cap, b'\n');
            i += 1;
        }
        pos as i64
    }
}


#[no_mangle]
pub extern "C" fn journal_next_seq() -> i32 {
    unsafe { NEXT_SEQ as i32 }
}
