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

