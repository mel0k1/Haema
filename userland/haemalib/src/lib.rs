#![no_std]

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
pub const S_FORK: u64 = 39;
pub const WIRE_LITMUS: u64 = 0x117a_0001;
pub const WIRE_PAGE: u64 = 0x9a6e_0001;
pub const PAGE_IN_BASE: u64 = 0x5000_0000;

pub const CAP_VFS: u64 = 1 << 0;
pub const CAP_KLOG: u64 = 1 << 1;
pub const CAP_IPC: u64 = 1 << 2;
pub const CAP_NET: u64 = 1 << 3;
pub const CAP_IO: u64 = 1 << 4;

pub const REPLY_MAGIC: u64 = 0xc0de_c0de_c0de_c0de;

pub const WIRE_BATCH: u64 = 0xa11ce_ba7c;
pub const WIRE_DATA: u64 = 0xda7a_0001;
pub const WIRE_TX: u64 = 0x7e1a_b1e7;
pub const WIRE_IDLE: u64 = 0x1d1e_1d1e;
pub const WIRE_CHUNK: usize = 32;

pub fn sys(n: u64, a1: u64, a2: u64, a3: u64) -> i64 {
    let ret: i64;
    unsafe {
        core::arch::asm!(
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

pub fn klog(s: &[u8]) {
    sys(S_KLOG, s.as_ptr() as u64, s.len() as u64, 0);
}

pub fn exit(code: u64) -> ! {
    sys(S_EXIT, code, 0, 0);
    loop {
        sys(S_YIELD, 0, 0, 0);
    }
}

pub fn dec(mut v: u64, buf: &mut [u8]) -> usize {
    if v == 0 {
        buf[0] = b'0';
        return 1;
    }
    let mut i = buf.len();
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    let n = buf.len() - i;
    buf.copy_within(i.., 0);
    n
}

pub fn put_dec(v: u64) {
    let mut buf = [0u8; 20];
    let n = dec(v, &mut buf);
    klog(&buf[..n]);
}

pub fn pack64(b: &[u8], at: usize) -> u64 {
    let mut w = 0u64;
    for j in 0..8 {
        let byte = if at + j < b.len() { b[at + j] } else { 0 };
        w |= (byte as u64) << (j * 8);
    }
    w
}
