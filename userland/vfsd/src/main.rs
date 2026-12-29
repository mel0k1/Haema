#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

const SYS_YIELD: u64 = 4;
const SYS_RECV: u64 = 5;
const SYS_SEND: u64 = 6;
const SYS_KLOG: u64 = 8;
const SYS_PERSIST_READ: u64 = 15;
const SYS_PERSIST_WRITE: u64 = 16;
const SYS_BLK_READ: u64 = 25;
const SYS_BLK_WRITE: u64 = 28;

const FS_LBA: u64 = 16384;
const FAT_SECTORS_MAX: u64 = 128;

const OP_OPEN: u64 = 1;
const OP_READ: u64 = 2;
const OP_WRITE: u64 = 3;
const OP_CLOSE: u64 = 4;

const REPLY_MAGIC: u64 = 0xc0de_c0de_c0de_c0de;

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
const KIND_FATW: u64 = 6;
const LOG_CAP: usize = 65536;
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

static mut FD_USED: [bool; MAX_FD] = [false; MAX_FD];
static mut FD_KIND: [u64; MAX_FD] = [0; MAX_FD];
static mut FD_FILE: [usize; MAX_FD] = [0; MAX_FD];
static mut FD_POS: [usize; MAX_FD] = [0; MAX_FD];
static mut FD_CLUSTER: [u64; MAX_FD] = [0; MAX_FD];
static mut FD_FSIZE: [u64; MAX_FD] = [0; MAX_FD];
static mut FD_DIRLBA: [u64; MAX_FD] = [0; MAX_FD];
static mut FD_DIROFF: [usize; MAX_FD] = [0; MAX_FD];
static mut FD_TRUNC: [bool; MAX_FD] = [false; MAX_FD];

const FAT_BUF_CAP: usize = 512 * 128;
static mut FAT_BUF: [u8; FAT_BUF_CAP] = [0; FAT_BUF_CAP];
static mut FS_SEC: [u8; 512] = [0; 512];
static mut FS_CLU: [u8; 4096] = [0; 4096];
static mut FS_ROOT: u64 = 0;
static mut FS_CLU_SEC: u64 = 0;
static mut FS_DATA_LBA: u64 = 0;
static mut FS_READY: bool = false;
static mut FS_FATSZ: u64 = 0;
static mut FS_SCAN_HINT: u64 = 2;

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

static mut TRACE: u64 = 0;

fn traced() -> bool {
    unsafe {
        if TRACE < 40 {
            TRACE += 1;
            true
        } else {
            false
        }
    }
}

fn klog(s: &[u8]) {
    sys(SYS_KLOG, s.as_ptr() as u64, s.len() as u64, 0);
}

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



fn put_klog_dec_buf(v: u64, buf: &mut [u8]) -> usize {
    let mut u = v;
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
    let n = buf.len() - i;
    buf.copy_within(i.., 0);
    n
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
            sys(SYS_PERSIST_WRITE, b.as_ptr() as u64, n as u64, 0);
        }
    }
}


fn persist_load() {
    let n = sys(SYS_PERSIST_READ, unsafe { PERSIST_BUF.as_mut_ptr() } as u64, PERSIST_CAP as u64, 0);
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
        mp += put_klog_dec_buf(log_len as u64, &mut msg[mp..]);
        for ch in b" bytes, snap " {
            msg[mp] = *ch;
            mp += 1;
        }
        mp += put_klog_dec_buf(snap_len as u64, &mut msg[mp..]);
        msg[mp] = b')';
        mp += 1;
        msg[mp] = b'\n';
        mp += 1;
        klog(&msg[..mp]);
    }
}

fn put_klog_dec(mut v: u64) {
    let mut buf = [0u8; 20];
    let mut i = 20;
    if v == 0 {
        i = 19;
        buf[19] = b'0';
    } else {
        while v > 0 {
            i -= 1;
            buf[i] = b'0' + (v % 10) as u8;
            v /= 10;
        }
    }
    klog(&buf[i..20]);
}

#[panic_handler]
fn pd(_i: &PanicInfo) -> ! {
    klog(b"vfsd: panic\n");
    loop {}
}

#[link_section = ".text.start"]
#[no_mangle]
extern "C" fn _start() -> ! {
    run()
}

fn blk_read(lba: u64, n: u64, buf: *mut u8) -> bool {
    sys(SYS_BLK_READ, lba, buf as u64, n) == (n * 512) as i64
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
    sys(SYS_BLK_WRITE, lba, buf as u64, n) == (n * 512) as i64
}

fn fat_sync_fat() -> bool {
    unsafe {
        let reserved = FS_DATA_LBA - FS_LBA - 2 * FS_FATSZ;
        let fat_lba = FS_LBA + reserved;
        let chunk = 32u64;
        let mut off = 0u64;
        while off < FS_FATSZ {
            let n = if FS_FATSZ - off < chunk { FS_FATSZ - off } else { chunk };
            if !blk_write(fat_lba + off, n, FAT_BUF.as_ptr().add((off * 512) as usize)) {
                return false;
            }
            if !blk_write(fat_lba + FS_FATSZ + off, n, FAT_BUF.as_ptr().add((off * 512) as usize)) {
                return false;
            }
            off += n;
        }
        true
    }
}

fn fat_free(c: u64) {
    unsafe {
        let off = (c as usize) * 4;
        FAT_BUF[off] = 0;
        FAT_BUF[off + 1] = 0;
        FAT_BUF[off + 2] = 0;
        FAT_BUF[off + 3] = 0;
    }
}

fn fat_alloc() -> u64 {
    unsafe {
        let max_clu = (FS_FATSZ * 512 / 4) as u64;
        let mut c = FS_SCAN_HINT;
        for _ in 0..max_clu {
            if c < 2 || c >= max_clu {
                c = 2;
            }
            let off = (c as usize) * 4;
            let e = FAT_BUF[off] as u64
                | ((FAT_BUF[off + 1] as u64) << 8)
                | ((FAT_BUF[off + 2] as u64) << 16)
                | ((FAT_BUF[off + 3] as u64) << 24);
            if e == 0 {
                FAT_BUF[off] = 0xff;
                FAT_BUF[off + 1] = 0xff;
                FAT_BUF[off + 2] = 0xff;
                FAT_BUF[off + 3] = 0x0f;
                FS_SCAN_HINT = c + 1;
                return c;
            }
            c += 1;
        }
        0
    }
}

fn fat_lookup_ext(dir: u64, want: &[u8; 11]) -> Option<(u64, u64, u64, usize)> {
    unsafe {
        let mut c = dir;
        loop {
            if traced() {
                let mut db = [0u8; 32];
                let dn = put_klog_dec_buf(c, &mut db);
                klog(b"vfsd: lke c=");
                klog(&db[..dn]);
                klog(b"\n");
            }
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
                    let dir_lba = FS_DATA_LBA + (c - 2) * FS_CLU_SEC + (e / 512) as u64;
                    if traced() {
                        let mut db = [0u8; 32];
                        let dn = put_klog_dec_buf(size, &mut db);
                        klog(b"vfsd: found ");
                        klog(&FS_CLU[e..e + 11]);
                        klog(b" size=");
                        klog(&db[..dn]);
                        klog(b"\n");
                    }
                    return Some((clu, size, dir_lba, e % 512));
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

fn fat_dir_find_slot(dir: u64) -> Option<(u64, u64, usize)> {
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
                if b0 == 0 || b0 == 0xe5 {
                    let dir_lba = FS_DATA_LBA + (c - 2) * FS_CLU_SEC + (e / 512) as u64;
                    return Some((dir_lba, c, e % 512));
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

fn fat_set_size(dir_lba: u64, off: usize, size: u64) -> bool {
    unsafe {
        if traced() {
            let mut db = [0u8; 32];
            let dn = put_klog_dec_buf(size, &mut db);
            klog(b"vfsd: setsize ");
            klog(&db[..dn]);
            klog(b" lba=");
            let d2 = put_klog_dec_buf(dir_lba, &mut db);
            klog(&db[..d2]);
            klog(b" off=");
            let d3 = put_klog_dec_buf(off as u64, &mut db);
            klog(&db[..d3]);
            klog(b"\n");
        }
        if !blk_read(dir_lba, 1, FS_SEC.as_mut_ptr()) {
            return false;
        }
        FS_SEC[off + 28] = size as u8;
        FS_SEC[off + 29] = (size >> 8) as u8;
        FS_SEC[off + 30] = (size >> 16) as u8;
        FS_SEC[off + 31] = (size >> 24) as u8;
        blk_write(dir_lba, 1, FS_SEC.as_ptr())
    }
}

fn fat_write_cluster(c: u64) -> bool {
    unsafe { blk_write(FS_DATA_LBA + (c - 2) * FS_CLU_SEC, FS_CLU_SEC, FS_CLU.as_ptr()) }
}

fn fat_extend(last: u64) -> u64 {
    let nc = fat_alloc();
    if nc == 0 {
        return 0;
    }
    unsafe {
        let off = (last as usize) * 4;
        FAT_BUF[off] = nc as u8;
        FAT_BUF[off + 1] = (nc >> 8) as u8;
        FAT_BUF[off + 2] = (nc >> 16) as u8;
        FAT_BUF[off + 3] = (nc >> 24) as u8;
    }
    if !fat_sync_fat() {
        return 0;
    }
    nc
}

fn fat_truncate(head: u64, dir_lba: u64, off: usize) -> bool {
    unsafe {
        let mut c = fat_next(head);
        while c >= 2 && c < 0x0ffffff8 {
            let nx = fat_next(c);
            fat_free(c);
            c = nx;
        }
        let offh = (head as usize) * 4;
        FAT_BUF[offh] = 0xff;
        FAT_BUF[offh + 1] = 0xff;
        FAT_BUF[offh + 2] = 0xff;
        FAT_BUF[offh + 3] = 0x0f;
        fat_sync_fat() && fat_set_size(dir_lba, off, 0)
    }
}

fn fat_create(dir: u64, name: &[u8; 11]) -> Option<(u64, u64, u64, usize)> {
    let (dir_lba, _dc, off) = fat_dir_find_slot(dir)?;
    let clu = fat_alloc();
    if clu == 0 {
        return None;
    }
    unsafe {
        if !blk_read(dir_lba, 1, FS_SEC.as_mut_ptr()) {
            return None;
        }
        let mut nm = [0u8; 11];
        nm.copy_from_slice(name);
        FS_SEC[off..off + 11].copy_from_slice(&nm);
        FS_SEC[off + 11] = 0x20;
        for k in 12..26 {
            FS_SEC[off + k] = 0;
        }
        FS_SEC[off + 26] = clu as u8;
        FS_SEC[off + 27] = (clu >> 8) as u8;
        FS_SEC[off + 20] = 0;
        FS_SEC[off + 21] = 0;
        FS_SEC[off + 28] = 0;
        FS_SEC[off + 29] = 0;
        FS_SEC[off + 30] = 0;
        FS_SEC[off + 31] = 0;
        if !blk_write(dir_lba, 1, FS_SEC.as_ptr()) {
            return None;
        }
    }
    Some((clu, 0, dir_lba, off))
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
            FD_CLUSTER[i] = 0;
            FD_FSIZE[i] = 0;
            FD_DIRLBA[i] = 0;
            FD_DIROFF[i] = 0;
            FD_TRUNC[i] = false;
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
    let mut pbuf = [0u8; 256];
    let plen = (m[2] as usize).min(255);
    unsafe {
        for k in 0..plen {
            pbuf[k] = core::ptr::read((m[1] + k as u64) as *const u8);
        }
    }
    let path = &pbuf[..plen];
    if traced() {
        let mut db = [0u8; 32];
        let dn = put_klog_dec_buf(plen as u64, &mut db);
        klog(b"vfsd: open plen=");
        klog(&db[..dn]);
        klog(b" path=");
        klog(path);
        klog(b"\n");
    }
    let fat_wr: Option<&[u8; 11]> = if path == b"/var/log/klog.jsonl" {
        Some(b"KLOGJSON   ")
    } else if path == b"/var/log/journal.snapshot" {
        Some(b"JRNLSNAP   ")
    } else {
        None
    };
    if let Some(fnm) = fat_wr {
        unsafe {
            if FS_READY {
                let found = fat_lookup_ext(FS_ROOT, fnm);
                let (clu, size, dlba, doff) = match found {
                    Some(f) => f,
                    None => match fat_create(FS_ROOT, fnm) {
                        Some(f) => f,
                        None => (0, 0, 0, 0),
                    },
                };
                if clu >= 2 {
                    let fd = alloc_fd();
                    if fd >= 0 {
                        let i = fd as usize;
                        FD_KIND[i] = KIND_FATW;
                        FD_CLUSTER[i] = clu;
                        FD_FSIZE[i] = size;
                        FD_DIRLBA[i] = dlba;
                        FD_DIROFF[i] = doff;
                        FD_POS[i] = 0;
                        FD_TRUNC[i] = path == b"/var/log/journal.snapshot" && size > 0;
                        return (fd as u64, 0);
                    }
                }
            }
        }
    }
    if let Some((clu, size)) = fat_open(path) {
        let fd = alloc_fd();
        if fd < 0 {
            return (0, E_BADF);
        }
        let i = fd as usize;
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
        if FD_KIND[i] == KIND_FAT || FD_KIND[i] == KIND_FATW {
            let pos = FD_POS[i] as u64;
            if pos >= FD_FSIZE[i] {
                return (0, 0);
            }
            let clu_sec_bytes = FS_CLU_SEC * 512;
            let idx = pos / clu_sec_bytes;
            if traced() {
                let mut db = [0u8; 32];
                let dn = put_klog_dec_buf(pos, &mut db);
                klog(b"vfsd: rd pos=");
                klog(&db[..dn]);
                klog(b" size=");
                let d2 = put_klog_dec_buf(FD_FSIZE[i], &mut db);
                klog(&db[..d2]);
                klog(b" want=");
                let d3 = put_klog_dec_buf(m[3], &mut db);
                klog(&db[..d3]);
                klog(b"\n");
            }
            let mut c = FD_CLUSTER[i];
            let mut step = 0u64;
            while step < idx {
                c = fat_next(c);
                if c < 2 || c >= 0x0ffffff8 {
                    return (0, E_IO);
                }
                step += 1;
            }
            if !fat_read_cluster(c) {
                return (0, E_IO);
            }
            let off = (pos % clu_sec_bytes) as usize;
            let room = (clu_sec_bytes as usize) - off;
            let want = (m[3] as usize)
                .min(FD_FSIZE[i] as usize - pos as usize)
                .min(room);
            let mut n = 0usize;
            while n < want {
                let b = FS_CLU[off + n];
                unsafe {
                    core::ptr::write((m[2] + n as u64) as *mut u8, b);
                }
                n += 1;
            }
            FD_POS[i] += n;
            return (n as u64, 0);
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
        if FD_KIND[i] == KIND_FATW {
            if FD_TRUNC[i] && FD_FSIZE[i] > 0 {
                fat_truncate(FD_CLUSTER[i], FD_DIRLBA[i], FD_DIROFF[i]);
                FD_FSIZE[i] = 0;
            }
            FD_TRUNC[i] = false;
            let want = m[3] as usize;
            let mut written = 0usize;
            while written < want {
                let pos = FD_FSIZE[i] as usize;
                let clu_bytes = (FS_CLU_SEC * 512) as usize;
                let idx = (pos / clu_bytes) as u64;
                let mut c = FD_CLUSTER[i];
                let mut step = 0u64;
                while step < idx {
                    let nx = fat_next(c);
                    if nx < 2 || nx >= 0x0ffffff8 {
                        let ext = fat_extend(c);
                        if ext == 0 {
                            return (written as u64, E_IO);
                        }
                        c = ext;
                        step += 1;
                        continue;
                    }
                    c = nx;
                    step += 1;
                }
                let off = (pos % clu_bytes) as usize;
                if off > 0 && !fat_read_cluster(c) {
                    return (written as u64, E_IO);
                }
                let room = clu_bytes - off;
                let take = want - written;
                let span = if take < room { take } else { room };
                if off + span > clu_bytes {
                    return (written as u64, E_IO);
                }
                unsafe {
                    let dst = FS_CLU.as_mut_ptr().add(off);
                    core::ptr::copy_nonoverlapping((m[2] + written as u64) as *const u8, dst, span);
                }
                if !fat_write_cluster(c) {
                    return (written as u64, E_IO);
                }
                FD_FSIZE[i] += span as u64;
                written += span;
            }
            if !fat_set_size(FD_DIRLBA[i], FD_DIROFF[i], FD_FSIZE[i]) {
                return (written as u64, E_IO);
            }
            return (written as u64, 0);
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
    sys(SYS_KLOG, m[2], m[3], 0);
    (m[3], 0)
}

fn run() -> ! {
    fat_init();
    persist_load();
    klog(b"vfsd: ramfs up, serving /etc/motd and /dev/console\n");
    loop {
        let mut m = [0u64; 5];
        sys(SYS_RECV, m.as_mut_ptr() as u64, 0, 0);
        if traced() {
            let mut db = [0u8; 32];
            let dn = put_klog_dec_buf(m[0], &mut db);
            klog(b"vfsd: got op=");
            klog(&db[..dn]);
            klog(b"\n");
        }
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
        let mut warned = false;
        while sys(SYS_SEND, m[4], reply.as_ptr() as u64, 0) < 0 {
            if !warned && traced() {
                warned = true;
                let mut wb = [0u8; 32];
                let wn = put_klog_dec_buf(m[4] & !(1 << 63), &mut wb);
                klog(b"vfsd: rep wait to=");
                klog(&wb[..wn]);
                klog(b"\n");
            }
            sys(SYS_YIELD, 0, 0, 0);
        }
    }
}
