#![no_std]
#![no_main]

use core::panic::PanicInfo;

use haemalib::{REPLY_MAGIC, S_BLK_READ, S_BLK_WRITE, S_KLOG, S_PERSIST_READ, S_PERSIST_WRITE, S_RECV, S_SEND, S_YIELD, dec, klog, sys};

const FS_LBA: u64 = 16384;
const FAT_SECTORS_MAX: u64 = 128;

const OP_OPEN: u64 = 1;
const OP_READ: u64 = 2;
const OP_WRITE: u64 = 3;
const OP_CLOSE: u64 = 4;

const E_NOENT: u64 = 3;
const E_BADF: u64 = 4;
const E_RO: u64 = 5;
const E_IO: u64 = 6;

const MAX_FD: usize = 8;
const KIND_CONSOLE: u64 = 1;
const KIND_FILE: u64 = 2;
const KIND_APPEND: u64 = 3;
const KIND_SNAP: u64 = 4;
const KIND_FAT: u64 = 5;
const KIND_LINJ: u64 = 7;
const KIND_LINS: u64 = 8;
const LOG_CAP: usize = 511488;
const SNAP_CAP: usize = 131072;

struct RamFile {
    name: &'static [u8],
    data: &'static [u8],
}

static FILES: [RamFile; 4] = [
    RamFile {
        name: b"/etc/motd",
        data: b"Haema 0.5: vfsd serves files from ramfs\n",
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


static mut LOG_BUF: [u8; LOG_CAP] = [0; LOG_CAP];
static mut LOG_LEN: usize = 0;
static mut SNAP_BUF: [u8; SNAP_CAP] = [0; SNAP_CAP];
static mut SNAP_LEN: usize = 0;
static mut SAVE_COUNT: u64 = 0;


const PERSIST_CAP: usize = 262144;
static mut PERSIST_BUF: [u8; PERSIST_CAP] = [0; PERSIST_CAP];

const TREE_MAGIC: u64 = 0x4854_5245_3100_0000;
const JFILE_LBA: u64 = 16494;
const SFILE_LBA: u64 = 17494;
const JFILE_MAGIC: u64 = 0x484d_4c4a_3130_3031;
const SFILE_MAGIC: u64 = 0x484d_4c53_3130_3031;
const JFILE_SECTORS: usize = 1000;
const SFILE_SECTORS: usize = 1000;

static mut FD_USED: [bool; MAX_FD] = [false; MAX_FD];
static mut FD_GEN: [u64; MAX_FD] = [0; MAX_FD];
static mut FD_KIND: [u64; MAX_FD] = [0; MAX_FD];
static mut FD_FILE: [usize; MAX_FD] = [0; MAX_FD];
static mut FD_POS: [usize; MAX_FD] = [0; MAX_FD];
static mut FD_CLUSTER: [u64; MAX_FD] = [0; MAX_FD];
static mut FD_FSIZE: [u64; MAX_FD] = [0; MAX_FD];
static mut FD_DIRLBA: [u64; MAX_FD] = [0; MAX_FD];
static mut FD_DIROFF: [usize; MAX_FD] = [0; MAX_FD];
static mut FD_BASE: [u64; MAX_FD] = [0; MAX_FD];
static mut FD_MAGIC: [u64; MAX_FD] = [0; MAX_FD];
static mut FLUSHED: usize = 0;

const FAT_BUF_CAP: usize = 512 * 128;
static mut FAT_BUF: [u8; FAT_BUF_CAP] = [0; FAT_BUF_CAP];
static mut FS_SEC: [u8; 512] = [0; 512];
static mut FS_CLU: [u8; 4096] = [0; 4096];
static mut FS_ROOT: u64 = 0;
static mut FS_CLU_SEC: u64 = 0;
static mut FS_DATA_LBA: u64 = 0;
static mut FS_READY: bool = false;
static mut FS_FATSZ: u64 = 0;



fn put_u64(b: &mut [u8], at: usize, v: u64) {
    let mut x = v;
    for i in 0..8 {
        b[at + i] = (x & 0xff) as u8;
        x >>= 8;
    }
}

fn get_u64(b: &[u8], at: usize) -> u64 {
    let mut v = 0u64;
    for i in (0..8).rev() {
        v = (v << 8) | b[at + i] as u64;
    }
    v
}




fn dec_i64(v: i64, buf: &mut [u8]) -> usize {
    let neg = v < 0;
    let mut u = if neg { -(v as i64) as u64 } else { v as u64 };
    let mut i = buf.len();
    if u == 0 {
        buf[i - 1] = b'0';
        return 1;
    }
    while u > 0 {
        i -= 1;
        buf[i] = b'0' + (u % 10) as u8;
        u /= 10;
    }
    if neg {
        i -= 1;
        buf[i] = b'-';
    }
    let n = buf.len() - i;
    buf.copy_within(i.., 0);
    n
}

fn persist_save() {
    unsafe {
        let b = &mut PERSIST_BUF;
        put_u64(b, 0, TREE_MAGIC);
        put_u64(b, 8, LOG_LEN as u64);
        for i in 0..LOG_LEN {
            b[16 + i] = LOG_BUF[i];
        }
        put_u64(b, 16 + LOG_LEN, SNAP_LEN as u64);
        for i in 0..SNAP_LEN {
            b[16 + LOG_LEN + 8 + i] = SNAP_BUF[i];
        }
        let n = 16 + LOG_LEN + 8 + SNAP_LEN;
        if n <= PERSIST_CAP {
            sys(S_PERSIST_WRITE, b.as_ptr() as u64, n as u64, 0);
        }
    }
}


fn persist_load() {
    let n = sys(S_PERSIST_READ, unsafe { PERSIST_BUF.as_mut_ptr() } as u64, PERSIST_CAP as u64, 0);
    klog(b"vfsd: pload n=");
    let mut nb = [0u8; 20];
    let nn = dec_i64(n, &mut nb);
    klog(&nb[..nn]);
    klog(b"\n");
    if n <= 24 {
        return;
    }
    let n = n as usize;
    unsafe {
        let b = &PERSIST_BUF;
        if get_u64(b, 0) != TREE_MAGIC {
            return;
        }
        let log_len = get_u64(b, 8) as usize;
        let snap_at = 16 + log_len + 8;
        if 16 + log_len > n || snap_at > n {
            return;
        }
        let snap_len = get_u64(b, 16 + log_len) as usize;
        if snap_at + snap_len > n {
            return;
        }
        for i in 0..log_len {
            LOG_BUF[i] = b[16 + i];
        }
        LOG_LEN = log_len;
        for i in 0..snap_len {
            SNAP_BUF[i] = b[snap_at + i];
        }
        SNAP_LEN = snap_len;
        let mut msg: [u8; 96] = [0; 96];
        let mut mp = 0usize;
        for ch in b"vfsd: persisted tree restored (log " {
            msg[mp] = *ch;
            mp += 1;
        }
        mp += dec(log_len as u64, &mut msg[mp..]);
        for ch in b" bytes, snap " {
            msg[mp] = *ch;
            mp += 1;
        }
        mp += dec(snap_len as u64, &mut msg[mp..]);
        msg[mp] = b')';
        mp += 1;
        msg[mp] = b'\n';
        mp += 1;
        klog(&msg[..mp]);
    }
}

#[panic_handler]
fn pd(i: &PanicInfo) -> ! {
    klog(b"vfsd: panic\n");
    if let Some(loc) = i.location() {
        klog(b"vfsd: panic line ");
        let mut buf = [0u8; 20];
        let n = dec(loc.line() as u64, &mut buf);
        klog(&buf[..n]);
        klog(b"\n");
    }
    loop {}
}

#[link_section = ".text.start"]
#[no_mangle]
extern "C" fn _start() -> ! {
    run()
}

fn blk_read(lba: u64, n: u64, buf: *mut u8) -> bool {
    sys(S_BLK_READ, lba, buf as u64, n) == (n * 512) as i64
}

fn fat_init() {
    unsafe {
        if !blk_read(FS_LBA, 1, FS_SEC.as_mut_ptr()) {
            return;
        }
        if FS_SEC[82] != b'F' || FS_SEC[83] != b'A' || FS_SEC[84] != b'T' {
            return;
        }
        let clu_sec = FS_SEC[13] as u64;
        let reserved = FS_SEC[14] as u64 | ((FS_SEC[15] as u64) << 8);
        let fatsz = FS_SEC[36] as u64
            | ((FS_SEC[37] as u64) << 8)
            | ((FS_SEC[38] as u64) << 16)
            | ((FS_SEC[39] as u64) << 24);
        let root = FS_SEC[44] as u64
            | ((FS_SEC[45] as u64) << 8)
            | ((FS_SEC[46] as u64) << 16)
            | ((FS_SEC[47] as u64) << 24);
        if clu_sec == 0 || fatsz == 0 || fatsz > FAT_SECTORS_MAX || root < 2 {
            return;
        }
        for i in 0..fatsz {
            if !blk_read(FS_LBA + reserved + i, 1, FAT_BUF.as_mut_ptr().add((i * 512) as usize)) {
                return;
            }
        }
        FS_CLU_SEC = clu_sec;
        FS_ROOT = root;
        FS_DATA_LBA = FS_LBA + reserved + fatsz * 2;
        FS_FATSZ = fatsz;
        FS_READY = true;
        klog(b"vfsd: fat32 up\n");
    }
}

fn fat_next(c: u64) -> u64 {
    unsafe {
        let off = (c as usize) * 4;
        FAT_BUF[off] as u64
            | ((FAT_BUF[off + 1] as u64) << 8)
            | ((FAT_BUF[off + 2] as u64) << 16)
            | ((FAT_BUF[off + 3] as u64) << 24)
    }
}

fn fat_read_cluster(c: u64) -> bool {
    unsafe { blk_read(FS_DATA_LBA + (c - 2) * FS_CLU_SEC, FS_CLU_SEC, FS_CLU.as_mut_ptr()) }
}

fn blk_write(lba: u64, n: u64, buf: *const u8) -> bool {
    sys(S_BLK_WRITE, lba, buf as u64, n) == (n * 512) as i64
}

fn fat_lookup(dir: u64, want: &[u8; 11]) -> Option<(u64, u64)> {
    unsafe {
        let mut c = dir;
        loop {
            if c < 2 || fat_next(c) == 0 {
                return None;
            }
            if !fat_read_cluster(c) {
                return None;
            }
            let mut e = 0usize;
            while e < (FS_CLU_SEC * 512) as usize {
                let b0 = FS_CLU[e];
                if b0 == 0 {
                    return None;
                }
                if b0 == 0xe5 || FS_CLU[e + 11] & 0x08 != 0 {
                    e += 32;
                    continue;
                }
                let mut eq = true;
                for k in 0..11 {
                    if FS_CLU[e + k] != want[k] {
                        eq = false;
                        break;
                    }
                }
                if eq {
                    let clu = FS_CLU[e + 26] as u64
                        | ((FS_CLU[e + 27] as u64) << 8)
                        | ((FS_CLU[e + 20] as u64) << 16)
                        | ((FS_CLU[e + 21] as u64) << 24);
                    let size = FS_CLU[e + 28] as u64
                        | ((FS_CLU[e + 29] as u64) << 8)
                        | ((FS_CLU[e + 30] as u64) << 16)
                        | ((FS_CLU[e + 31] as u64) << 24);
                    if clu < 2 {
                        return None;
                    }
                    return Some((clu, size));
                }
                e += 32;
            }
            c = fat_next(c);
            if c >= 0x0ffffff8 {
                return None;
            }
        }
    }
}

fn fat_open(path: &[u8]) -> Option<(u64, u64)> {
    if !unsafe { FS_READY } {
        return None;
    }
    let mut cur = unsafe { FS_ROOT };
    let mut start = 0usize;
    let mut i = 0usize;
    let mut components: [&[u8]; 8] = [b""; 8];
    let mut ncomp = 0usize;
    while i <= path.len() {
        if i == path.len() || path[i] == b'/' {
            if i > start {
                if ncomp >= 8 {
                    return None;
                }
                components[ncomp] = &path[start..i];
                ncomp += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    for ci in 0..ncomp {
        let comp = components[ci];
        let mut nm = [0u8; 11];
        nm[0..11].fill(b' ');
        let base_end = comp.len().min(8);
        for k in 0..base_end {
            let ch = comp[k];
            nm[k] = if ch >= b'a' && ch <= b'z' { ch - 32 } else { ch };
        }
        let last = ci + 1 == ncomp;
        match fat_lookup(cur, &nm) {
            None => return None,
            Some((clu, size)) => {
                if last {
                    return Some((clu, size));
                }
                cur = clu;
            }
        }
    }
    None
}

fn alloc_fd() -> i64 {
    unsafe {
        for i in 0..MAX_FD {
            if !FD_USED[i] {
                FD_USED[i] = true;
                return ((FD_GEN[i] as i64) << 8) | i as i64;
            }
        }
    }
    -1
}

fn fd_slot(fd: i64) -> usize {
    if fd < 0 {
        return MAX_FD;
    }
    let slot = (fd & 0xFF) as usize;
    if slot >= MAX_FD {
        return MAX_FD;
    }
    let gen = (fd as u64) >> 8;
    unsafe {
        if !FD_USED[slot] || FD_GEN[slot] != gen {
            return MAX_FD;
        }
    }
    slot
}

fn free_fd(fd: i64) {
    let slot = fd_slot(fd);
    if slot >= MAX_FD {
        return;
    }
    unsafe {
        FD_USED[slot] = false;
        FD_GEN[slot] += 1;
        FD_KIND[slot] = 0;
        FD_FILE[slot] = 0;
        FD_POS[slot] = 0;
        FD_CLUSTER[slot] = 0;
        FD_FSIZE[slot] = 0;
        FD_DIRLBA[slot] = 0;
        FD_DIROFF[slot] = 0;
        FD_BASE[slot] = 0;
        FD_MAGIC[slot] = 0;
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
    let mut pbuf = [0u8; 256];
    let plen = (m[2] as usize).min(255);
    unsafe {
        for k in 0..plen {
            pbuf[k] = core::ptr::read((m[1] + k as u64) as *const u8);
        }
    }
    let path = &pbuf[..plen];
    let lin: Option<(u64, u64, u64)> = if path == b"/var/log/klog.jsonl" {
        Some((JFILE_LBA, JFILE_MAGIC, KIND_LINJ))
    } else if path == b"/var/log/journal.snapshot" {
        Some((SFILE_LBA, SFILE_MAGIC, KIND_LINS))
    } else {
        None
    };
    if let Some((base, magic, kind)) = lin {
        unsafe {
            let fd = alloc_fd();
            if fd < 0 {
                return (0, E_BADF);
            }
            let i = fd_slot(fd);
            FD_KIND[i] = kind;
            FD_BASE[i] = base;
            FD_MAGIC[i] = magic;
            FD_CLUSTER[i] = 0;
            FD_FSIZE[i] = 0;
            FD_POS[i] = 0;
            if kind == KIND_LINS {
                FD_DIROFF[i] = SFILE_SECTORS as usize;
            }
            if kind == KIND_LINJ {
                FD_DIROFF[i] = JFILE_SECTORS as usize;
            }
            if kind == KIND_LINJ {
                let mut got = 0usize;
                if blk_read(base, 1, FS_SEC.as_mut_ptr()) {
                    if get_u64(&FS_SEC, 0) == JFILE_MAGIC {
                        let size = (get_u64(&FS_SEC, 8) as usize).min(LOG_CAP);
                        let mut sec = 0usize;
                        while sec * 512 < size {
                            if !blk_read(base + 1 + sec as u64, 1, LOG_BUF.as_mut_ptr().add(sec * 512)) {
                                break;
                            }
                            sec += 1;
                        }
                        got = if size < sec * 512 { size } else { sec * 512 };
                    }
                }
                LOG_LEN = got;
                FLUSHED = got;
            }
            return (fd as u64, 0);
        }
    }

    if let Some((clu, size)) = fat_open(path) {
        let fd = alloc_fd();
        if fd < 0 {
            return (0, E_BADF);
        }
        let i = fd_slot(fd);
        unsafe {
            FD_KIND[i] = KIND_FAT;
            FD_CLUSTER[i] = clu;
            FD_FSIZE[i] = size;
            FD_POS[i] = 0;
        }
        return (fd as u64, 0);
    }
    match path_at(m[1], m[2]) {
        None => (0, E_NOENT),
        Some(idx) => {
            let fd = alloc_fd();
            if fd < 0 {
                return (0, E_BADF);
            }
            let i = fd_slot(fd);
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
    let i = fd_slot(m[1] as i64);
    if i >= MAX_FD {
        return (0, E_BADF);
    }
    unsafe {
        if FD_KIND[i] == KIND_LINJ {
            let start = FD_POS[i] as u64;
            let left = (LOG_LEN as u64).saturating_sub(start);
            let n = if m[3] < left { m[3] } else { left };
            let mut j = 0u64;
            while j < n {
                core::ptr::write((m[2] + j) as *mut u8, LOG_BUF[(start + j) as usize]);
                j += 1;
            }
            FD_POS[i] += n as usize;
            return (n, 0);
        }
        if FD_KIND[i] == KIND_LINS {
            let base = FD_BASE[i];
            if !blk_read(base, 1, FS_SEC.as_mut_ptr()) {
                return (0, E_IO);
            }
            if get_u64(&FS_SEC, 0) != FD_MAGIC[i] {
                return (0, 0);
            }
            let size = get_u64(&FS_SEC, 8) as usize;
            let pos = FD_POS[i];
            if pos >= size {
                return (0, 0);
            }
            let want = (m[3] as usize).min(size - pos);
            let mut got = 0usize;
            while got < want {
                let sec = (pos + got) / 512;
                let off = (pos + got) % 512;
                if !blk_read(base + 1 + sec as u64, 1, FS_SEC.as_mut_ptr()) {
                    break;
                }
                let mut chunk = 512 - off;
                if chunk > want - got {
                    chunk = want - got;
                }
                core::ptr::copy_nonoverlapping(FS_SEC.as_ptr().add(off), (m[2] + got as u64) as *mut u8, chunk);
                got += chunk;
            }
            FD_POS[i] += got;
            return (got as u64, 0);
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

fn flush_lin(base: u64, magic: u64) {
    unsafe {
        let full = LOG_LEN / 512;
        let mut sec = (FLUSHED / 512) as u64;
        while sec < full as u64 {
            if !blk_write(base + 1 + sec, 1, LOG_BUF.as_ptr().add((sec as usize) * 512)) {
                return;
            }
            sec += 1;
        }
        let tail = LOG_LEN % 512;
        if tail > 0 {
            if !blk_read(base + 1 + full as u64, 1, FS_SEC.as_mut_ptr()) {
                return;
            }
            core::ptr::copy_nonoverlapping(LOG_BUF.as_ptr().add(full * 512), FS_SEC.as_mut_ptr(), tail);
            if !blk_write(base + 1 + full as u64, 1, FS_SEC.as_ptr()) {
                return;
            }
        }
        FLUSHED = LOG_LEN;
        core::ptr::write_bytes(FS_SEC.as_mut_ptr(), 0, 512);
        put_u64(&mut FS_SEC, 0, magic);
        put_u64(&mut FS_SEC, 8, LOG_LEN as u64);
        let _ = blk_write(base, 1, FS_SEC.as_ptr());
    }
}

fn handle_write(m: &[u64; 5]) -> (u64, u64) {
    let i = fd_slot(m[1] as i64);
    if i >= MAX_FD {
        return (0, E_BADF);
    }
    unsafe {
        if FD_KIND[i] == KIND_LINJ {
            let base = FD_BASE[i];
            let magic = FD_MAGIC[i];
            let want = m[3] as usize;
            let mut k = 0usize;
            while k < want {
                if LOG_LEN < LOG_CAP {
                    LOG_BUF[LOG_LEN] = core::ptr::read((m[2] + k as u64) as *const u8);
                    LOG_LEN += 1;
                }
                k += 1;
            }
            flush_lin(base, magic);
            FD_POS[i] = LOG_LEN;
            return (want as u64, 0);
        }
        if FD_KIND[i] == KIND_LINS {
            let base = FD_BASE[i];
            let magic = FD_MAGIC[i];
            let want = m[3] as usize;
            let nsect = (want + 511) / 512;
            if nsect + 1 > FD_DIROFF[i] {
                return (0, E_IO);
            }
            core::ptr::write_bytes(FS_SEC.as_mut_ptr(), 0, 512);
            put_u64(&mut FS_SEC, 0, magic);
            if !blk_write(base, 1, FS_SEC.as_ptr()) {
                return (0, E_IO);
            }
            let mut sec = 0usize;
            while sec < nsect {
                let off = sec * 512;
                let left = want - off;
                let take = if left >= 512 { 512 } else { left };
                core::ptr::copy_nonoverlapping((m[2] + off as u64) as *const u8, FS_SEC.as_mut_ptr(), take);
                if take < 512 {
                    core::ptr::write_bytes(FS_SEC.as_mut_ptr().add(take), 0, 512 - take);
                }
                if !blk_write(base + 1 + sec as u64, 1, FS_SEC.as_ptr()) {
                    return (0, E_IO);
                }
                sec += 1;
            }
            core::ptr::write_bytes(FS_SEC.as_mut_ptr(), 0, 512);
            put_u64(&mut FS_SEC, 0, magic);
            put_u64(&mut FS_SEC, 8, want as u64);
            if !blk_write(base, 1, FS_SEC.as_ptr()) {
                return (0, E_IO);
            }
            FD_FSIZE[i] = want as u64;
            return (want as u64, 0);
        }
        if FD_KIND[i] == KIND_APPEND {
            let start_len = LOG_LEN;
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
            SAVE_COUNT += 1;
            if SAVE_COUNT % 8 == 0 {
                persist_save();
            }
            return ((end - start_len) as u64, 0);
        }
        if FD_KIND[i] == KIND_SNAP {
            let start = FD_POS[i];
            let mut end = start + m[3] as usize;
            if end > SNAP_CAP {
                end = SNAP_CAP;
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
            persist_save();
            SAVE_COUNT = 0;
            return ((end - start) as u64, 0);
        }
        if FD_KIND[i] != KIND_CONSOLE {
            return (0, E_RO);
        }
    }
    sys(S_KLOG, m[2], m[3], 0);
    (m[3], 0)
}

fn run() -> ! {
    fat_init();
    persist_load();
    klog(b"vfsd: ramfs up, serving /etc/motd and /dev/console\n");
    loop {
        let mut m = [0u64; 5];
        sys(S_RECV, m.as_mut_ptr() as u64, 0, 0);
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
        klog(b"vfs: op=");
        let mut nb = [0u8; 20];
        let nn = dec(m[0], &mut nb);
        klog(&nb[..nn]);
        klog(b" to=");
        let nn = dec(m[4] & !(1u64 << 63), &mut nb);
        klog(&nb[..nn]);
        klog(b" val=");
        let nn = dec(val, &mut nb);
        klog(&nb[..nn]);
        klog(b" err=");
        let nn = dec(err, &mut nb);
        klog(&nb[..nn]);
        klog(b"\n");
        while sys(S_SEND, m[4], reply.as_ptr() as u64, 0) < 0 {
            sys(S_YIELD, 0, 0, 0);
        }
    }
}
