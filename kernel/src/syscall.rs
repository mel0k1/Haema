use core::sync::atomic::Ordering;

use crate::ipc::{self, Message};
use crate::net;
use crate::log;
use crate::mm;
use crate::sched;

pub const S_OPEN: u64 = 0;
pub const S_READ: u64 = 1;
pub const S_WRITE: u64 = 2;
pub const S_CLOSE: u64 = 3;
pub const S_YIELD: u64 = 4;
pub const S_RECV: u64 = 5;
pub const S_SEND: u64 = 6;
pub const S_EXIT: u64 = 7;
pub const S_KLOG: u64 = 8;
pub const S_KLOG_READ: u64 = 9;
pub const S_WHOIS: u64 = 10;
pub const S_JFEED: u64 = 11;
pub const S_JSNAP: u64 = 12;
pub const S_JLOAD: u64 = 13;
pub const S_JLAST: u64 = 14;
pub const S_PERSIST_READ: u64 = 15;
pub const S_PERSIST_WRITE: u64 = 16;
pub const S_NET_CONNECT: u64 = 17;
pub const S_NET_STATE: u64 = 18;
pub const S_NET_SEND: u64 = 19;
pub const S_NET_RECV: u64 = 20;
pub const S_NET_CLOSE: u64 = 21;
pub const S_NET_TIME: u64 = 22;
pub const S_NET_LISTEN: u64 = 23;
pub const S_NET_ACCEPT: u64 = 24;
pub const S_BLK_READ: u64 = 25;
pub const S_NET_PING: u64 = 26;
pub const S_REGISTER: u64 = 27;
pub const S_BLK_WRITE: u64 = 28;
pub const S_PORT_IN: u64 = 29;
pub const S_PORT_OUT: u64 = 30;
pub const S_REG_FETCH: u64 = 31;
pub const S_REG_PUSH: u64 = 32;
pub const S_REG_PULL: u64 = 33;
pub const S_REG_LOAD: u64 = 34;
pub const S_CAP_GRANT: u64 = 35;
pub const S_CAP_REVOKE: u64 = 36;
pub const S_PAGE_SEND: u64 = 37;
pub const S_PAGE_MAP: u64 = 38;


const J_SNAP_MAX: u64 = 131072;

pub const CAP_VFS: u64 = 1 << 0;
pub const CAP_KLOG: u64 = 1 << 1;
pub const CAP_IPC: u64 = 1 << 2;
pub const CAP_NET: u64 = 1 << 3;
pub const CAP_IO: u64 = 1 << 4;

pub const REPLY_MAGIC: u64 = 0xc0de_c0de_c0de_c0de;

const E_PERM: u64 = 1;
const E_INVAL: u64 = 2;
const E_BUSY: u64 = 5;
const E_IO: u64 = 6;

const KLOG_MAX: u64 = 4096;
const PATH_MAX: u64 = 256;
const IO_MAX: u64 = 131072;
const WIRE_PAGE: u64 = 0x9a6e_0001;


fn neg(e: u64) -> u64 {
    e.wrapping_neg()
}

unsafe extern "C" {
    #[link_name = "arch.in8"]
    fn in8(port: u16) -> u8;
    #[link_name = "arch.out8"]
    fn out8(port: u16, val: u8);
}

#[unsafe(no_mangle)]
pub static LAST_SYSCALL: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

#[unsafe(no_mangle)]
pub static LAST_A1: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static LAST_A2: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static LAST_A3: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn haema_syscall(frame: *mut u64) -> u64 {
    sched::mark_syscall(true);
    let num = unsafe { *frame.add(15) };
    let a1 = unsafe { *frame.add(10) };
    let a2 = unsafe { *frame.add(11) };
    let a3 = unsafe { *frame.add(12) };
    sched::set_sysnum(num);
    LAST_SYSCALL.store(num, core::sync::atomic::Ordering::Relaxed);
    LAST_A1.store(a1, core::sync::atomic::Ordering::Relaxed);
    LAST_A2.store(a2, core::sync::atomic::Ordering::Relaxed);
    LAST_A3.store(a3, core::sync::atomic::Ordering::Relaxed);
    if num == S_EXIT {
        return sched::kill_current(frame);
    }
    if num == S_YIELD {
        sched::try_respawn();
        unsafe { *frame.add(15) = 0 };
        return sched::yield_handler(frame);
    }
    let ret = match num {
        S_OPEN => {
            if sched::current_caps() & CAP_VFS == 0 {
                neg(E_PERM)
            } else if !mm::user_range_ok(a1, a2) || a2 == 0 || a2 > PATH_MAX {
                neg(E_INVAL)
            } else {
                let off = mm::window_run_for(sched::current_mbox());
                mm::window_put(a1, a2, off);
                vfs_roundtrip(1, mm::WINDOW_VA + off, a2, 0)
            }
        }
        S_READ => {
            if sched::current_caps() & CAP_VFS == 0 {
                neg(E_PERM)
            } else if !mm::user_range_ok(a2, a3) || a3 > IO_MAX {
                neg(E_INVAL)
            } else {
                let off = mm::window_run_for(sched::current_mbox());
                let n = vfs_roundtrip(2, a1, mm::WINDOW_VA + off, a3);
                let ni = n as i64;
                if ni > 0 {
                    let c = if n > a3 { a3 } else { n };
                    mm::window_get(a2, c, off);
                }
                n
            }
        }
        S_WRITE => {
            if sched::current_caps() & CAP_VFS == 0 {
                neg(E_PERM)
            } else if !mm::user_range_ok(a2, a3) || a3 > IO_MAX {
                neg(E_INVAL)
            } else {
                let off = mm::window_run_for(sched::current_mbox());
                mm::window_put(a2, a3, off);
                vfs_roundtrip(3, a1, mm::WINDOW_VA + off, a3)
            }
        }
        S_CLOSE => {
            if sched::current_caps() & CAP_VFS == 0 {
                neg(E_PERM)
            } else {
                vfs_roundtrip(4, a1, 0, 0)
            }
        }
        S_RECV => {
            if sched::current_caps() & CAP_IPC == 0 {
                neg(E_PERM)
            } else if !mm::user_range_ok(a1, (ipc::WORDS as u64) * 8) {
                neg(E_INVAL)
            } else {
                let m = match sched::take_pending_current() {
                    Some(m) => m,
                    None => ipc::recv(sched::current_mbox()),
                };
                unsafe {
                    for i in 0..ipc::WORDS {
                        core::ptr::write((a1 + (i as u64) * 8) as *mut u64, m.words[i]);
                    }
                }
                0
            }
        }
        S_SEND => {
            if sched::current_caps() & CAP_IPC == 0 {
                neg(E_PERM)
            } else if !mm::user_range_ok(a2, (ipc::WORDS as u64) * 8) {
                neg(E_INVAL)
            } else {
                let mut words = [0u64; 5];
                unsafe {
                    for i in 0..ipc::WORDS {
                        words[i] = core::ptr::read((a2 + (i as u64) * 8) as *const u64);
                    }
                }
                if ipc::send(a1, Message { words }) {
                    0
                } else {
                    neg(E_BUSY)
                }
            }
        }
        S_KLOG => {
            if sched::current_caps() & CAP_KLOG == 0 {
                neg(E_PERM)
            } else if !mm::user_range_ok(a1, a2) || a2 > KLOG_MAX {
                neg(E_INVAL)
            } else {
                let p = a1 as *const u8;
                unsafe {
                    let bytes = core::slice::from_raw_parts(p, a2 as usize);
                    log::puts_atomic(bytes);
                }
                0
            }
        }
        S_KLOG_READ => {
            if sched::current_caps() & CAP_KLOG == 0 {
                neg(E_PERM)
            } else if a2 == 0 || a2 > KLOG_MAX || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                log::ring_read(a1 as *mut u8, a2 as usize) as u64
            }
        }
        S_JFEED => {
            if sched::current_caps() & CAP_KLOG == 0 {
                neg(E_PERM)
            } else if a2 == 0 || a2 > KLOG_MAX || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                let p = a1 as *const u8;
                let mut lines = alloc::vec::Vec::with_capacity(a2 as usize);
                unsafe {
                    for i in 0..a2 {
                        lines.push(core::ptr::read(p.add(i as usize)));
                    }
                }
                let rows = crate::wasm::feed(&lines);
                if rows < 0 {
                    neg(E_IO)
                } else {
                    rows as u64
                }
            }
        }
        S_JSNAP => {
            
            if sched::current_caps() & CAP_KLOG == 0 {
                neg(E_PERM)
            } else if a2 == 0 || a2 > J_SNAP_MAX || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                let mut buf = alloc::vec![0u8; a2 as usize];
                let n = crate::wasm::dump(&mut buf);
                if n < 0 {
                    neg(E_IO)
                } else {
                    let p = a1 as *mut u8;
                    unsafe {
                        for i in 0..n {
                            core::ptr::write(p.add(i as usize), buf[i as usize]);
                        }
                    }
                    n as u64
                }
            }
        }
        S_JLOAD => {
            
            if sched::current_caps() & CAP_KLOG == 0 {
                neg(E_PERM)
            } else if a2 == 0 || a2 > J_SNAP_MAX || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                let p = a1 as *const u8;
                let mut bytes = alloc::vec::Vec::with_capacity(a2 as usize);
                unsafe {
                    for i in 0..a2 {
                        bytes.push(core::ptr::read(p.add(i as usize)));
                    }
                }
                let rows = crate::wasm::load(&bytes);
                if rows < 0 {
                    neg(E_IO)
                } else {
                    rows as u64
                }
            }
        }
        S_JLAST => {
            
            if sched::current_caps() & CAP_KLOG == 0 {
                neg(E_PERM)
            } else if a2 == 0 || a2 > J_SNAP_MAX || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                let mut buf = alloc::vec![0u8; a2 as usize];
                let n = crate::wasm::last_msg(&mut buf);
                if n < 0 {
                    neg(E_IO)
                } else {
                    let p = a1 as *mut u8;
                    unsafe {
                        for i in 0..n {
                            core::ptr::write(p.add(i as usize), buf[i as usize]);
                        }
                    }
                    n as u64
                }
            }
        }
        S_PERSIST_READ => {
            
            if sched::current_caps() & CAP_VFS == 0 {
                neg(E_PERM)
            } else if a2 == 0 || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                let mut buf = alloc::vec![0u8; a2 as usize];
                let n = crate::persist::read(&mut buf);
                if n < 0 {
                    neg(E_IO)
                } else {
                    let p = a1 as *mut u8;
                    unsafe {
                        for i in 0..n {
                            core::ptr::write(p.add(i as usize), buf[i as usize]);
                        }
                    }
                    n as u64
                }
            }
        }
        S_PERSIST_WRITE => {
            
            if sched::current_caps() & CAP_VFS == 0 {
                neg(E_PERM)
            } else if a2 == 0 || a2 > (8 * 1024 * 1024 - 16) || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                let mut buf = alloc::vec![0u8; a2 as usize];
                let p = a1 as *const u8;
                unsafe {
                    for i in 0..a2 as usize {
                        buf[i] = core::ptr::read(p.add(i));
                    }
                }
                let n = crate::persist::write(&buf);
                if n < 0 {
                    neg(E_IO)
                } else {
                    n as u64
                }
            }
        }
        S_WHOIS => {
            if sched::current_caps() & CAP_IPC == 0 {
                neg(E_PERM)
            } else if a1 == 0 || a2 == 0 || a2 > 32 || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                let mut name = [0u8; 32];
                unsafe {
                    for i in 0..a2 as usize {
                        name[i] = core::ptr::read((a1 + i as u64) as *const u8);
                    }
                }
                match crate::registry::lookup(&name[..a2 as usize]) {
                    Some((mbox, _caps)) => mbox,
                    None => neg(3),
                }
            }
        }
        S_BLK_WRITE => {
            if sched::current_caps() & CAP_VFS == 0 {
                neg(E_PERM)
            } else if a3 == 0 || a3 > 64 || !mm::user_range_ok(a2, a3 * 512) {
                neg(E_INVAL)
            } else {
                let mut buf = alloc::vec![0u8; (a3 * 512) as usize];
                let p = a2 as *const u8;
                unsafe {
                    for i in 0..(a3 * 512) as usize {
                        buf[i] = core::ptr::read(p.add(i));
                    }
                }
                let n = crate::blk::write_sectors(&buf, a1, a3);
                if n < 0 {
                    neg(E_IO)
                } else {
                    n as u64
                }
            }
        }
        S_REGISTER => {
            if sched::current_caps() & CAP_IPC == 0 {
                neg(E_PERM)
            } else if a1 == 0 || a2 == 0 || a2 > 32 || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                let mut name = [0u8; 32];
                unsafe {
                    for i in 0..a2 as usize {
                        name[i] = core::ptr::read((a1 + i as u64) as *const u8);
                    }
                }
                if crate::registry::register(&name[..a2 as usize], sched::current_mbox(), sched::current_caps()) {
                    0
                } else {
                    neg(E_INVAL)
                }
            }
        }
        S_NET_CONNECT => {
            if sched::current_caps() & CAP_NET == 0 {
                neg(E_PERM)
            } else {
                net::usock_connect(a1 as u32, a2 as u16) as u64
            }
        }
        S_NET_STATE => net::usock_state(a1),
        S_NET_SEND => {
            if sched::current_caps() & CAP_NET == 0 {
                neg(E_PERM)
            } else if a3 == 0 || a3 > IO_MAX || !mm::user_range_ok(a2, a3) {
                neg(E_INVAL)
            } else {
                net::usock_send(a1, a2 as *const u8, a3 as usize) as u64
            }
        }
        S_NET_RECV => {
            if sched::current_caps() & CAP_NET == 0 {
                neg(E_PERM)
            } else if a3 == 0 || a3 > IO_MAX || !mm::user_range_ok(a2, a3) {
                neg(E_INVAL)
            } else {
                net::usock_recv(a1, a2 as *mut u8, a3 as usize) as u64
            }
        }
        S_NET_CLOSE => {
            if sched::current_caps() & CAP_NET == 0 {
                neg(E_PERM)
            } else {
                net::usock_close(a1) as u64
            }
        }
        S_NET_TIME => crate::irq::TICKS.load(Ordering::Relaxed),
        S_NET_LISTEN => {
            if sched::current_caps() & CAP_NET == 0 {
                neg(E_PERM)
            } else if a1 == 0 || a1 > 65535 {
                neg(E_INVAL)
            } else {
                net::usock_listen(a1 as u16, a2 as usize) as u64
            }
        }
        S_NET_ACCEPT => {
            if sched::current_caps() & CAP_NET == 0 {
                neg(E_PERM)
            } else if !mm::user_range_ok(a2, 8) {
                neg(E_INVAL)
            } else {
                net::usock_accept(a2 as *mut u8) as u64
            }
        }
        S_NET_PING => {
            if sched::current_caps() & CAP_NET == 0 {
                neg(E_PERM)
            } else if a3 == 0 || a3 > 1200 || !mm::user_range_ok(a2, a3) {
                neg(E_INVAL)
            } else {
                net::usock_ping(a1 as u32, a2 as *const u8, a3 as usize) as u64
            }
        }
        S_BLK_READ => {
            if sched::current_caps() & CAP_VFS == 0 {
                neg(E_PERM)
            } else if a3 == 0 || a3 > 64 || !mm::user_range_ok(a2, a3 * 512) {
                neg(E_INVAL)
            } else {
                let mut buf = alloc::vec![0u8; (a3 * 512) as usize];
                let n = crate::blk::read_sectors(&mut buf, a1, a3);
                if n < 0 {
                    neg(E_IO)
                } else {
                    let p = a2 as *mut u8;
                    unsafe {
                        for i in 0..n as usize {
                            core::ptr::write(p.add(i as usize), buf[i]);
                        }
                    }
                    n as u64
                }
            }
        }
        S_PORT_IN => {
            if sched::current_caps() & CAP_IO == 0 {
                neg(E_PERM)
            } else if !crate::handoff::port_for_user(a1 as u16) {
                neg(E_PERM)
            } else {
                unsafe { in8(a1 as u16) as u64 }
            }
        }
        S_PORT_OUT => {
            if sched::current_caps() & CAP_IO == 0 {
                neg(E_PERM)
            } else if !crate::handoff::port_for_user(a1 as u16) {
                neg(E_PERM)
            } else {
                unsafe { out8(a1 as u16, a2 as u8) };
                0
            }
        }
        S_REG_FETCH => {
            if sched::current_caps() & CAP_KLOG == 0 {
                neg(E_PERM)
            } else if a1 == 0 || a2 == 0 || a2 > 4096 || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                let mut buf = [0u8; 4096];
                let n = crate::registry::snapshot_rows(&mut buf);
                if n < 0 {
                    neg(E_IO)
                } else {
                    let n = (n as u64).min(a2) as usize;
                    let p = a1 as *mut u8;
                    unsafe {
                        for i in 0..n {
                            core::ptr::write(p.add(i), buf[i]);
                        }
                    }
                    n as u64
                }
            }
        }
        S_REG_PUSH => {
            if sched::current_caps() & CAP_KLOG == 0 {
                neg(E_PERM)
            } else if a1 == 0 || a2 == 0 || a2 > 4096 || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                let p = a1 as *const u8;
                let mut bytes = alloc::vec::Vec::with_capacity(a2 as usize);
                unsafe {
                    for i in 0..a2 as usize {
                        bytes.push(core::ptr::read(p.add(i)));
                    }
                }
                let r = crate::wasm::reg_push(&bytes);
                if r < 0 {
                    neg(E_IO)
                } else {
                    r as u64
                }
            }
        }
        S_REG_PULL => {
            if sched::current_caps() & CAP_KLOG == 0 {
                neg(E_PERM)
            } else if a1 == 0 || a2 == 0 || a2 > 4096 || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                let mut buf = [0u8; 4096];
                let n = crate::wasm::reg_pull(&mut buf);
                if n < 0 {
                    neg(E_IO)
                } else {
                    let n = (n as usize).min(a2 as usize);
                    let p = a1 as *mut u8;
                    unsafe {
                        for i in 0..n {
                            core::ptr::write(p.add(i), buf[i]);
                        }
                    }
                    n as u64
                }
            }
        }
        S_CAP_GRANT => {
            if sched::current_caps() & CAP_IPC == 0 {
                neg(E_PERM)
            } else if a2 & !sched::current_caps() != 0 {
                neg(E_PERM)
            } else if sched::grant_caps(a1, a2) {
                0
            } else {
                neg(3)
            }
        }
        S_CAP_REVOKE => {
            if sched::current_caps() & CAP_IPC == 0 {
                neg(E_PERM)
            } else if a2 & !sched::current_caps() != 0 {
                neg(E_PERM)
            } else if sched::revoke_caps(a1, a2) {
                0
            } else {
                neg(3)
            }
        }
        S_PAGE_SEND => {
            if sched::current_caps() & CAP_IPC == 0 {
                neg(E_PERM)
            } else if a3 == 0 || a3 > 8 || !mm::user_range_ok(a2, a3 * 4096) {
                neg(E_INVAL)
            } else {
                let mut phys = [0u64; 8];
                let mut bad = false;
                let mut i = 0u64;
                while i < a3 {
                    let p = mm::translate_at(mm::current_root(), a2 + i * 4096);
                    if p == 0 || (i > 0 && (p & !4095) != phys[0] + i * 4096) {
                        bad = true;
                        break;
                    }
                    phys[i as usize] = p & !4095;
                    i += 1;
                }
                if bad {
                    neg(E_INVAL)
                } else {
                    let (recv_root, slot) = sched::page_target(a1);
                    if recv_root == 0 {
                        neg(E_INVAL)
                    } else {
                        let rva = mm::PAGE_IN_BASE + slot * 4096;
                        let sender = mm::current_root();
                        mm::shared_page_map(sender, recv_root, rva, a3, phys[0]);
                        log::puts_raw("psend recv=0x");
                        log::hex_raw(recv_root);
                        log::puts_raw(" slot=");
                        log::dec_raw(slot);
                        log::puts_raw(" phys=0x");
                        log::hex_raw(phys[0]);
                        log::puts_raw(" maps=");
                        log::dec_raw(mm::shared_len());
                        log::rawc(b'\n');
                        let msg = crate::ipc::Message {
                            words: [WIRE_PAGE, phys[0], a3, slot, sched::current_mbox()],
                        };
                        if crate::ipc::send(a1, msg) {
                            0
                        } else {
                            neg(E_BUSY)
                        }
                    }
                }
            }
        }
        S_PAGE_MAP => {
            if sched::current_caps() & CAP_IPC == 0 {
                neg(E_PERM)
            } else if a1 >= mm::PAGE_IN_SLOTS || a2 == 0 {
                neg(E_INVAL)
            } else {
                let (va, pages) = mm::shared_page_lookup(mm::current_root(), a1, a2);
                log::puts_raw("pmap cur=0x");
                log::hex_raw(mm::current_root());
                log::puts_raw(" slot=");
                log::dec_raw(a1);
                log::puts_raw(" phys=0x");
                log::hex_raw(a2);
                log::puts_raw(" va=0x");
                log::hex_raw(va);
                log::puts_raw(" maps=");
                log::dec_raw(mm::shared_len());
                log::rawc(b'\n');
                if va == 0 {
                    neg(E_INVAL)
                } else {
                    let mut k = 0u64;
                    while k < pages {
                        mm::map_phys_at_user(mm::current_root(), va + k * 4096, a2 + k * 4096);
                        k += 1;
                    }
                    pages
                }
            }
        }
        S_REG_LOAD => {
            if sched::current_caps() & CAP_KLOG == 0 {
                neg(E_PERM)
            } else if a1 == 0 || a2 == 0 || a2 > 4096 || !mm::user_range_ok(a1, a2) {
                neg(E_INVAL)
            } else {
                let p = a1 as *const u8;
                let mut bytes = alloc::vec::Vec::with_capacity(a2 as usize);
                unsafe {
                    for i in 0..a2 as usize {
                        bytes.push(core::ptr::read(p.add(i)));
                    }
                }
                crate::registry::load_rows(&bytes) as u64
            }
        }
        _ => neg(E_INVAL),
    };
    unsafe { *frame.add(15) = ret };
    sched::mark_syscall(false);
    0
}

fn vfs_roundtrip(op: u64, a: u64, b: u64, c: u64) -> u64 {
    let mbox = sched::current_mbox();
    let Some((vfs, _)) = crate::registry::lookup(b"vfsd") else {
        return neg(E_IO);
    };
    let req = Message {
        words: [op, a, b, c, mbox | ipc::REPLY_TAG],
    };
    if !ipc::send(vfs, req) {
        return neg(E_BUSY);
    }
    loop {
        if let Some(m) = sched::take_reply_current() {
            if m.words[2] != 0 {
                return neg(m.words[2]);
            }
            return m.words[1];
        }
        match ipc::try_recv(mbox) {
            Some(m) => {
                if m.words[0] == REPLY_MAGIC {
                    if m.words[2] != 0 {
                        return neg(m.words[2]);
                    }
                    return m.words[1];
                }
                sched::stash_current(m);
            }
            None => sched::block_on_mailbox(mbox),
        }
    }
}
