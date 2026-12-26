#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

const SYS_RECV: u64 = 5;
const SYS_SEND: u64 = 6;
const SYS_KLOG: u64 = 8;

const OP_OPEN: u64 = 1;
const OP_READ: u64 = 2;
const OP_WRITE: u64 = 3;
const OP_CLOSE: u64 = 4;

const REPLY_MAGIC: u64 = 0xc0de_c0de_c0de_c0de;

const E_NOENT: u64 = 3;
const E_BADF: u64 = 4;
const E_RO: u64 = 5;

const MAX_FD: usize = 8;
const KIND_CONSOLE: u64 = 1;
const KIND_FILE: u64 = 2;
const KIND_APPEND: u64 = 3;
const KIND_SNAP: u64 = 4;
const LOG_CAP: usize = 16384;

struct RamFile {
    name: &'static [u8],
    data: &'static [u8],
}

static FILES: [RamFile; 4] = [
    RamFile {
        name: b"/etc/motd",
        data: b"Haema 0.3: vfsd serves files from ring 3\n",
    },
    RamFile {
        name: b"/dev/console",
        data: b"",
    },
    RamFile {
        name: b"/var/log/klog.jsonl",
        data: b"",
    },
    RamFile {
        name: b"/var/log/journal.snapshot",
        data: b"",
    },
];

/// Backing store of the append-mode journal file.
static mut LOG_BUF: [u8; LOG_CAP] = [0; LOG_CAP];
static mut LOG_LEN: usize = 0;
static mut SNAP_BUF: [u8; LOG_CAP] = [0; LOG_CAP];
static mut SNAP_LEN: usize = 0;

static mut FD_USED: [bool; MAX_FD] = [false; MAX_FD];
static mut FD_KIND: [u64; MAX_FD] = [0; MAX_FD];
static mut FD_FILE: [usize; MAX_FD] = [0; MAX_FD];
static mut FD_POS: [usize; MAX_FD] = [0; MAX_FD];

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

fn alloc_fd() -> i64 {
    unsafe {
        for i in 0..MAX_FD {
            if !FD_USED[i] {
                FD_USED[i] = true;
                return i as i64;
            }
        }
    }
    -1
}

fn free_fd(fd: i64) {
    unsafe {
        let i = fd as usize;
        if i < MAX_FD {
            FD_USED[i] = false;
            FD_KIND[i] = 0;
            FD_FILE[i] = 0;
            FD_POS[i] = 0;
        }
    }
}

fn path_at(ptr: u64, len: u64) -> Option<usize> {
    for (idx, f) in FILES.iter().enumerate() {
        if f.name.len() as u64 == len {
            let mut eq = true;
            unsafe {
                for i in 0..len {
                    if core::ptr::read((ptr + i) as *const u8) != f.name[i as usize] {
                        eq = false;
                        break;
                    }
                }
            }
            if eq {
                return Some(idx);
            }
        }
    }
    None
}

fn handle_open(m: &[u64; 5]) -> (u64, u64) {
    match path_at(m[1], m[2]) {
        None => (0, E_NOENT),
        Some(idx) => {
            let fd = alloc_fd();
            if fd < 0 {
                return (0, E_BADF);
            }
            let i = fd as usize;
            let kind = match idx {
                1 => KIND_CONSOLE,
                2 => KIND_APPEND,
                3 => KIND_SNAP,
                _ => KIND_FILE,
            };
            unsafe {
                FD_KIND[i] = kind;
                FD_FILE[i] = idx;
                FD_POS[i] = 0;
            }
            (fd as u64, 0)
        }
    }
}

fn handle_read(m: &[u64; 5]) -> (u64, u64) {
    let fd = m[1] as i64;
    if fd < 0 || fd as usize >= MAX_FD {
        return (0, E_BADF);
    }
    let i = fd as usize;
    unsafe {
        if !FD_USED[i] {
            return (0, E_BADF);
        }
        if FD_KIND[i] == KIND_CONSOLE {
            return (0, 0);
        }
        if FD_KIND[i] == KIND_APPEND {
            let start = FD_POS[i];
            let left = (LOG_LEN - start) as u64;
            let n = if m[3] < left { m[3] } else { left };
            for j in 0..n {
                core::ptr::write((m[2] + j) as *mut u8, LOG_BUF[start + j as usize]);
            }
            FD_POS[i] += n as usize;
            return (n, 0);
        }
        if FD_KIND[i] == KIND_SNAP {
            let start = FD_POS[i];
            let left = (SNAP_LEN - start) as u64;
            let n = if m[3] < left { m[3] } else { left };
            for j in 0..n {
                core::ptr::write((m[2] + j) as *mut u8, SNAP_BUF[start + j as usize]);
            }
            FD_POS[i] += n as usize;
            return (n, 0);
        }
        let f = &FILES[FD_FILE[i]];
        let left = (f.data.len() - FD_POS[i]) as u64;
        let n = if m[3] < left { m[3] } else { left };
        for j in 0..n {
            core::ptr::write((m[2] + j) as *mut u8, f.data[FD_POS[i] + j as usize]);
        }
        FD_POS[i] += n as usize;
        (n, 0)
    }
}

fn handle_write(m: &[u64; 5]) -> (u64, u64) {
    let fd = m[1] as i64;
    if fd < 0 || fd as usize >= MAX_FD {
        return (0, E_BADF);
    }
    let i = fd as usize;
    unsafe {
        if !FD_USED[i] {
            return (0, E_BADF);
        }
        if FD_KIND[i] == KIND_APPEND {
            let mut end = LOG_LEN + m[3] as usize;
            if end > LOG_CAP {
                end = LOG_CAP;
            }
            let mut k = LOG_LEN;
            while k < end {
                LOG_BUF[k] = core::ptr::read((m[2] + (k - LOG_LEN) as u64) as *const u8);
                k += 1;
            }
            LOG_LEN = end;
            FD_POS[i] = end;
            return (end as u64 - LOG_LEN as u64 + m[3], 0);
        }
        if FD_KIND[i] == KIND_SNAP {
            let start = FD_POS[i];
            let mut end = start + m[3] as usize;
            if end > LOG_CAP {
                end = LOG_CAP;
            }
            let mut k = start;
            while k < end {
                SNAP_BUF[k] = core::ptr::read((m[2] + (k - start) as u64) as *const u8);
                k += 1;
            }
            if end > SNAP_LEN {
                SNAP_LEN = end;
            }
            FD_POS[i] = end;
            return ((end - start) as u64, 0);
        }
        if FD_KIND[i] != KIND_CONSOLE {
            return (0, E_RO);
        }
    }
    sys(SYS_KLOG, m[2], m[3], 0);
    (m[3], 0)
}

fn run() -> ! {
    klog(b"vfsd: ramfs up, serving /etc/motd and /dev/console\n");
    loop {
        let mut m = [0u64; 5];
        sys(SYS_RECV, m.as_mut_ptr() as u64, 0, 0);
        let (val, err) = match m[0] {
            OP_OPEN => handle_open(&m),
            OP_READ => handle_read(&m),
            OP_WRITE => handle_write(&m),
            OP_CLOSE => {
                free_fd(m[1] as i64);
                (0, 0)
            }
            _ => (0, E_BADF),
        };
        let reply = [REPLY_MAGIC, val, err, 0, 0];
        sys(SYS_SEND, m[4], reply.as_ptr() as u64, 0);
    }
}
