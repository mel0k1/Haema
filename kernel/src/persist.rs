use crate::blk;
use crate::handoff::Handoff;
use crate::log;
use crate::mm;
use core::sync::atomic::{AtomicU64, Ordering};

const MAGIC: u64 = 0x484d_4d50_3130_3031;
const REGION_CAP: u64 = 8 * 1024 * 1024;
const HDR: u64 = 16;
const PERSIST_VA: u64 = 0xffff_9100_0000_0000;

const DISK_HDR_LBA: u64 = 0;
const DISK_DATA_LBA: u64 = 1;
const CHUNK: u64 = 8;

static BASE: AtomicU64 = AtomicU64::new(0);
static CAP: AtomicU64 = AtomicU64::new(0);
static DISK: AtomicU64 = AtomicU64::new(0);

pub fn init(info: &Handoff) {
    blk::init(info);
    if blk::ready() {
        DISK.store(1, Ordering::Relaxed);
        log::puts("persist: disk backing\n");
        return;
    }
    const PROBE: u64 = 0x484d_5052_4f42_4531;
    let mut top: u64 = 0;
    for i in 0..info.memmap_len() as usize {
        let e = info.entry(i);
        if e.kind == 0 {
            let t = e.base + e.length;
            if t > top {
                top = t;
            }
        }
    }
    let top_aligned = (top + 0x1ff_ffff) & !0x1ff_ffff;
    let end: u64 = 0x1_4000_0000;
    let mut found: u64 = 0;
    let mut pa = top_aligned;
    while pa < end {
        mm::map_mmio(PERSIST_VA, pa);
        let magic = unsafe { (PERSIST_VA as *const u64).read_volatile() };
        if magic == MAGIC {
            found = pa;
            break;
        }
        mm::unmap_page(PERSIST_VA);
        pa += 2 * 1024 * 1024;
    }
    if found == 0 {
        pa = top_aligned;
        while pa < end {
            mm::map_mmio(PERSIST_VA, pa);
            unsafe {
                (PERSIST_VA as *mut u64).write_volatile(PROBE);
            }
            let back = unsafe { (PERSIST_VA as *const u64).read_volatile() };
            mm::unmap_page(PERSIST_VA);
            if back == PROBE && pa >= 0x1_0000_0000 {
                found = pa;
                break;
            }
            pa += 2 * 1024 * 1024;
        }
        if found == 0 {
            log::puts("persist: no region\n");
            return;
        }
        mm::map_mmio(PERSIST_VA, found);
        unsafe {
            (PERSIST_VA as *mut u64).write_volatile(MAGIC);
            ((PERSIST_VA + 8) as *mut u64).write_volatile(0);
        }
    }
    if found == 0 {
        log::puts("persist: no region\n");
        return;
    }
    let pages = REGION_CAP / 4096;
    for p in 1..pages {
        mm::map_mmio(PERSIST_VA + p * 4096, found + p * 4096);
    }
    BASE.store(PERSIST_VA, Ordering::Relaxed);
    CAP.store(REGION_CAP, Ordering::Relaxed);
    log::puts("persist: region at ");
    log::hex64(found);
    log::putc(b'\n');
}

pub fn ready() -> bool {
    DISK.load(Ordering::Relaxed) == 1 || BASE.load(Ordering::Relaxed) != 0
}

fn disk_len() -> usize {
    if !blk::ready() {
        return 0;
    }
    let mut sec = [0u8; 512];
    if blk::read_sectors(&mut sec, DISK_HDR_LBA, 1) != 512 {
        return 0;
    }
    let mut magic = [0u8; 8];
    let mut len = [0u8; 8];
    magic.copy_from_slice(&sec[0..8]);
    len.copy_from_slice(&sec[8..16]);
    if u64::from_le_bytes(magic) != MAGIC {
        return 0;
    }
    let n = u64::from_le_bytes(len);
    if n > REGION_CAP - HDR {
        return 0;
    }
    n as usize
}

pub fn image_len() -> usize {
    if DISK.load(Ordering::Relaxed) == 1 {
        return disk_len();
    }
    if !ready() {
        return 0;
    }
    unsafe { ((BASE.load(Ordering::Relaxed) + 8) as *const u64).read_volatile() as usize }
}

pub fn read(buf: &mut [u8]) -> i64 {
    if DISK.load(Ordering::Relaxed) == 1 {
        let n = disk_len();
        if n == 0 {
            return 0;
        }
        if n > buf.len() {
            return -2;
        }
        let total = (n as u64 + 511) / 512;
        let mut sec = [0u8; 4096];
        let mut done = 0usize;
        let mut off = 0u64;
        while off < total {
            let c = (total - off).min(CHUNK);
            if blk::read_sectors(&mut sec, DISK_DATA_LBA + off, c) != (c * 512) as i64 {
                return -3;
            }
            let take = ((c * 512) as usize).min(n - done);
            buf[done..done + take].copy_from_slice(&sec[..take]);
            done += take;
            off += c;
        }
        return n as i64;
    }
    if !ready() {
        return -1;
    }
    let n = image_len();
    if n == 0 {
        return 0;
    }
    if n > buf.len() {
        return -2;
    }
    let src = BASE.load(Ordering::Relaxed) + HDR;
    unsafe {
        for i in 0..n {
            let b = ((src + i as u64) as *const u8).read_volatile();
            buf[i] = b;
        }
    }
    n as i64
}

pub fn write(bytes: &[u8]) -> i64 {
    if DISK.load(Ordering::Relaxed) == 1 {
        if !blk::ready() {
            return -1;
        }
        if bytes.len() as u64 + HDR > REGION_CAP {
            return -2;
        }
        let total = (bytes.len() as u64 + 511) / 512;
        let mut sec = [0u8; 4096];
        let mut done = 0usize;
        let mut off = 0u64;
        while off < total {
            let c = (total - off).min(CHUNK);
            let span = (c * 512) as usize;
            let take = span.min(bytes.len() - done);
            sec[..take].copy_from_slice(&bytes[done..done + take]);
            for b in &mut sec[take..span] {
                *b = 0;
            }
            if blk::write_sectors(&sec[..span], DISK_DATA_LBA + off, c) != (c * 512) as i64 {
                return -3;
            }
            done += take;
            off += c;
        }
        for b in &mut sec[..512] {
            *b = 0;
        }
        sec[0..8].copy_from_slice(&MAGIC.to_le_bytes());
        sec[8..16].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
        if blk::write_sectors(&sec[..512], DISK_HDR_LBA, 1) != 512 {
            return -3;
        }
        return bytes.len() as i64;
    }
    if !ready() {
        return -1;
    }
    if bytes.len() as u64 + HDR > CAP.load(Ordering::Relaxed) {
        return -2;
    }
    let dst = BASE.load(Ordering::Relaxed);
    unsafe {
        (dst as *mut u64).write_volatile(MAGIC);
        ((dst + 8) as *mut u64).write_volatile(bytes.len() as u64);
        for i in 0..bytes.len() {
            ((dst + HDR + i as u64) as *mut u8).write_volatile(bytes[i]);
        }
    }
    bytes.len() as i64
}
