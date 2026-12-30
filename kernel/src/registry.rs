use core::ptr;

use crate::log;
use alloc::boxed::Box;

const SLOT_TERM: usize = 26;

struct Node {
    next: [Option<Box<Node>>; 27],
    mbox: u64,
    caps: u64,
}

impl Node {
    fn new() -> Node {
        Node {
            next: [const { None }; 27],
            mbox: 0,
            caps: 0,
        }
    }
}

static ROOT_PTR: core::sync::atomic::AtomicPtr<Node> = core::sync::atomic::AtomicPtr::new(ptr::null_mut());

fn slot_of(b: u8) -> Option<usize> {
    match b {
        b'a'..=b'z' => Some((b - b'a') as usize),
        b'0'..=b'9' => Some((b - b'0') as usize),
        b'.' => Some(26),
        _ => None,
    }
}

pub fn register(name: &[u8], mbox: u64, caps: u64) -> bool {
    if name.is_empty() || name.len() > 32 {
        return false;
    }
    unsafe {
        let root = ROOT_PTR.load(core::sync::atomic::Ordering::Relaxed);
        if root.is_null() {
            let n = Box::into_raw(Box::new(Node::new()));
            ROOT_PTR.store(n, core::sync::atomic::Ordering::Relaxed);
        }
        let root = ROOT_PTR.load(core::sync::atomic::Ordering::Relaxed);
        let mut cur = &mut *root;
        for i in 0..name.len() {
            let Some(s) = slot_of(name[i]) else {
                return false;
            };
            if cur.next[s].is_none() {
                cur.next[s] = Some(Box::new(Node::new()));
            }
            cur = cur.next[s].as_mut().expect("child");
        }
        cur.mbox = mbox;
        cur.caps = caps;
        log::puts("registry: ");
        for ch in name {
            log::putc(*ch);
        }
        log::puts(" mbox=");
        log::dec64(mbox);
        log::putc(b'\n');
    }
    true
}

pub fn lookup(name: &[u8]) -> Option<(u64, u64)> {
    unsafe {
        let root = ROOT_PTR.load(core::sync::atomic::Ordering::Relaxed);
        if root.is_null() {
            return None;
        }
        let mut cur = &*root;
        for i in 0..name.len() {
            let Some(s) = slot_of(name[i]) else {
                return None;
            };
            cur = cur.next[s].as_ref()?;
        }
        if cur.mbox == 0 {
            return None;
        }
        Some((cur.mbox, cur.caps))
    }
}

fn put_num(buf: &mut [u8], pos: &mut usize, mut v: u64) {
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
        if *pos < buf.len() {
            buf[*pos] = d[i];
        }
        *pos += 1;
        i += 1;
    }
}

fn put_byte(buf: &mut [u8], pos: &mut usize, b: u8) {
    if *pos < buf.len() {
        buf[*pos] = b;
    }
    *pos += 1;
}

fn walk(node: &Node, buf: &mut [u8], pos: &mut usize, name: &mut [u8; 32], depth: usize) {
    if node.mbox != 0 {
        let mut k = 0usize;
        while k < depth {
            put_byte(buf, pos, name[k]);
            k += 1;
        }
        put_byte(buf, pos, b'|');
        put_num(buf, pos, node.mbox);
        put_byte(buf, pos, b'|');
        put_num(buf, pos, node.caps);
        put_byte(buf, pos, b'\n');
    }
    for s in 0..27 {
        if let Some(child) = node.next[s].as_ref() {
            name[depth] = if s == SLOT_TERM { b'.' } else { b'a' + s as u8 };
            walk(child.as_ref(), buf, pos, name, depth + 1);
        }
    }
}

pub fn snapshot_rows(buf: &mut [u8]) -> i64 {
    unsafe {
        let root = ROOT_PTR.load(core::sync::atomic::Ordering::Relaxed);
        if root.is_null() {
            return 0;
        }
        let mut name = [0u8; 32];
        let mut pos = 0usize;
        walk(&*root, buf, &mut pos, &mut name, 0);
        (pos as i64).min(buf.len() as i64)
    }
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

fn parse_row(line: &[u8]) -> bool {
    let mut p1 = None;
    let mut p2 = None;
    for i in 0..line.len() {
        if line[i] == b'|' {
            if p1.is_none() {
                p1 = Some(i);
            } else if p2.is_none() {
                p2 = Some(i);
                break;
            }
        }
    }
    let (Some(a), Some(b)) = (p1, p2) else {
        return false;
    };
    if b <= a + 1 || line.len() <= b + 1 {
        return false;
    }
    let name = &line[..a];
    let mbox = parse_num(line, a + 1, b);
    let caps = parse_num(line, b + 1, line.len());
    if name.is_empty() || name.len() > 32 || mbox == 0 {
        return false;
    }
    register(name, mbox, caps)
}

pub fn load_rows(bytes: &[u8]) -> i64 {
    let mut rows = 0i64;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            if i > start && parse_row(&bytes[start..i]) {
                rows += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    if bytes.len() > start && parse_row(&bytes[start..]) {
        rows += 1;
    }
    rows
}

