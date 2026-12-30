use core::sync::atomic::{fence, Ordering};
use spin::Mutex;

use crate::handoff::Handoff;
use crate::log;
use crate::mm;

const POOL_PAGES: usize = 16;

#[repr(C, align(4096))]
struct Pool {
    buf: [u8; POOL_PAGES * 4096],
}

static mut POOL: Pool = Pool {
    buf: [0; POOL_PAGES * 4096],
};

const VENDOR_VIRTIO: u16 = 0x1af4;
const DEVICE_BLK: u16 = 0x1042;

const COMMON_WIN: u64 = 0xffff_c000_0010_0000;
const NOTIFY_WIN: u64 = 0xffff_c000_0011_0000;
const DEVICE_WIN: u64 = 0xffff_c000_0012_0000;

const DMA_VA: u64 = 0xffff_c000_0005_0000;
const DESC_VA: u64 = DMA_VA;
const AVAIL_VA: u64 = DMA_VA + 0x1000;
const USED_VA: u64 = DMA_VA + 0x2000;
const META_VA: u64 = DMA_VA + 0x3000;
const DATA_VA: u64 = DMA_VA + 0x4000;
const _POOL_CHECK: () = assert!(POOL_PAGES >= 12);
const DATA_PAGES: usize = 8;
const VQ_MAX: u16 = 256;

const F_NEXT: u16 = 1;
const F_WRITE: u16 = 2;

const ST_ACK: u8 = 1;
const ST_DRIVER: u8 = 2;
const ST_DRIVER_OK: u8 = 4;
const ST_FEATURES_OK: u8 = 8;
const ST_FAILED: u8 = 128;

const REQ_IN: u32 = 0;
const REQ_OUT: u32 = 1;

const CF_DEVFEAT_SEL: u64 = 0x00;
const CF_DEVFEAT: u64 = 0x04;
const CF_DRVFEAT_SEL: u64 = 0x08;
const CF_DRVFEAT: u64 = 0x0c;
const CF_NUM_QUEUES: u64 = 0x12;
const CF_STATUS: u64 = 0x14;
const CF_QUEUE_SEL: u64 = 0x16;
const CF_QUEUE_SIZE: u64 = 0x18;
const CF_QUEUE_ENABLE: u64 = 0x1c;
const CF_QUEUE_NOTIFY_OFF: u64 = 0x1e;
const CF_QUEUE_DESC: u64 = 0x20;
const CF_QUEUE_AVAIL: u64 = 0x28;
const CF_QUEUE_USED: u64 = 0x30;

const CAP_COMMON: u8 = 1;
const CAP_NOTIFY: u8 = 2;
const CAP_DEVICE: u8 = 4;
const CAP_VENDOR: u8 = 0x09;

struct Dev {
    common_va: u64,
    device_va: u64,
    notify_va: u64,
    mult: u16,
    notify_off: u16,
    size: u16,
    last_used: u16,
    sectors: u64,
    meta_pa: u64,
    data_pa: [u64; DATA_PAGES],
}

static DEV: Mutex<Option<Dev>> = Mutex::new(None);

fn cfg_word(base: u32, off: u32) -> u32 {
    use x86_64::instructions::port::Port;
    unsafe {
        Port::new(0xcf8).write(0x8000_0000 | base | (off & 0xfc));
        Port::new(0xcfc).read()
    }
}

fn cfg_byte(base: u32, off: u32) -> u8 {
    ((cfg_word(base, off & !3) >> ((off & 3) * 8)) & 0xff) as u8
}

fn cfg_write(base: u32, off: u32, v: u32) {
    use x86_64::instructions::port::Port;
    unsafe {
        Port::new(0xcf8).write(0x8000_0000 | base | (off & 0xfc));
        Port::new(0xcfc).write(v);
    }
}

fn find_dev() -> Option<u32> {
    for bus in 0..8u32 {
        for dev in 0..32u32 {
            let base = (bus << 16) | (dev << 11);
            let id = cfg_word(base, 0);
            if (id & 0xffff) == 0xffff {
                continue;
            }
            if (id & 0xffff) == VENDOR_VIRTIO as u32 {
                if (id >> 16) == DEVICE_BLK as u32 {
                    return Some(base);
                }
                log::puts("virtio: dev bus=");
                log::dec64(bus as u64);
                log::puts(" dev=");
                log::dec64(dev as u64);
                log::puts(" id=");
                log::hex64((id >> 16) as u64);
                log::putc(b'\n');
            }
        }
    }
    None
}

fn bar_phys(base: u32, bar: u8) -> Option<u64> {
    let off = 0x10 + 4 * bar as u32;
    let low = cfg_word(base, off);
    if low & 1 != 0 {
        return None;
    }
    if (low & 0x6) == 0x4 {
        let high = cfg_word(base, off + 4) as u64;
        Some(((low & 0xffff_fff0) as u64) | (high << 32))
    } else {
        Some((low & 0xffff_fff0) as u64)
    }
}

fn map_region(win: u64, phys: u64, end_off: u64) {
    let pages = ((end_off + 0xfff) / 0x1000).max(1);
    for p in 0..pages {
        mm::map_mmio(win + p * 4096, phys + p * 4096);
    }
}

fn r8(va: u64, off: u64) -> u8 {
    unsafe { ((va + off) as *const u8).read_volatile() }
}

fn r16(va: u64, off: u64) -> u16 {
    unsafe { ((va + off) as *const u16).read_volatile() }
}

fn r32(va: u64, off: u64) -> u32 {
    unsafe { ((va + off) as *const u32).read_volatile() }
}

fn r64(va: u64, off: u64) -> u64 {
    unsafe { ((va + off) as *const u64).read_volatile() }
}

fn w8(va: u64, off: u64, v: u8) {
    unsafe { ((va + off) as *mut u8).write_volatile(v) }
}

fn w16(va: u64, off: u64, v: u16) {
    unsafe { ((va + off) as *mut u16).write_volatile(v) }
}

fn w32(va: u64, off: u64, v: u32) {
    unsafe { ((va + off) as *mut u32).write_volatile(v) }
}

fn w64(va: u64, off: u64, v: u64) {
    unsafe { ((va + off) as *mut u64).write_volatile(v) }
}

pub fn init(info: &Handoff) {
    let Some(base) = find_dev() else {
        log::puts("virtio: no blk\n");
        return;
    };
    let mut common: Option<(u8, u32, u32)> = None;
    let mut notify: Option<(u8, u32, u32)> = None;
    let mut device: Option<(u8, u32, u32)> = None;
    let mut multiplier: u16 = 0;
    let mut ptr = cfg_byte(base, 0x34) as u32;
    while ptr != 0 {
        if cfg_byte(base, ptr) == CAP_VENDOR {
            let len = cfg_byte(base, ptr + 2) as u32;
            let t = cfg_byte(base, ptr + 3);
            let bar = cfg_byte(base, ptr + 4);
            let off = cfg_word(base, ptr + 8);
            match t {
                CAP_COMMON => common = Some((bar, off, len)),
                CAP_NOTIFY => {
                    notify = Some((bar, off, len));
                    if len >= 16 {
                        let m = cfg_word(base, ptr + 16);
                        if m > 0 && m <= 8 {
                            multiplier = m as u16;
                        }
                    }
                }
                CAP_DEVICE => device = Some((bar, off, len)),
                _ => {}
            }
        }
        ptr = cfg_byte(base, ptr + 1) as u32;
    }
    let (Some((cb, co, cl)), Some((nb, no, nl)), Some((db, dco, dl))) = (common, notify, device)
    else {
        log::puts("virtio: caps missing\n");
        return;
    };
    let Some(cph) = bar_phys(base, cb) else {
        log::puts("virtio: common bar bad\n");
        return;
    };
    let Some(nph) = bar_phys(base, nb) else {
        log::puts("virtio: notify bar bad\n");
        return;
    };
    let Some(dph) = bar_phys(base, db) else {
        log::puts("virtio: device bar bad\n");
        return;
    };
    map_region(COMMON_WIN, cph, co as u64 + cl as u64);
    map_region(NOTIFY_WIN, nph, no as u64 + nl as u64);
    map_region(DEVICE_WIN, dph, dco as u64 + dl as u64);
    let cmd = cfg_word(base, 0x04);
    cfg_write(base, 0x04, cmd | 0x7);
    let common_va = COMMON_WIN + co as u64;
    let device_va = DEVICE_WIN + dco as u64;
    let notify_va = NOTIFY_WIN + no as u64;
    let pool_va = (&raw const POOL) as *const Pool as u64;
    let pool_pa = info.kernel_phys() + (pool_va - info.kernel_virt());
    for i in 0..POOL_PAGES as u64 {
        mm::map_mmio(DMA_VA + i * 4096, pool_pa + i * 4096);
    }
    unsafe { core::ptr::write_bytes(DMA_VA as *mut u8, 0, POOL_PAGES * 4096) };
    let desc_pa = pool_pa;
    let avail_pa = pool_pa + 0x1000;
    let used_pa = pool_pa + 0x2000;
    let meta_pa = pool_pa + 0x3000;
    let mut data_pa = [0u64; DATA_PAGES];
    for i in 0..DATA_PAGES {
        data_pa[i] = pool_pa + 0x4000 + (i as u64) * 4096;
    }
    w8(common_va, CF_STATUS, 0);
    let mut waits = 0u64;
    while r8(common_va, CF_STATUS) != 0 && waits < 1_000_000 {
        waits += 1;
    }
    w8(common_va, CF_STATUS, ST_ACK);
    w8(common_va, CF_STATUS, ST_ACK | ST_DRIVER);
    w32(common_va, CF_DEVFEAT_SEL, 1);
    if r32(common_va, CF_DEVFEAT) & 1 == 0 {
        w8(common_va, CF_STATUS, ST_FAILED);
        log::puts("virtio: no version1\n");
        return;
    }
    w32(common_va, CF_DRVFEAT_SEL, 0);
    w32(common_va, CF_DRVFEAT, 0);
    w32(common_va, CF_DRVFEAT_SEL, 1);
    w32(common_va, CF_DRVFEAT, 1);
    w8(common_va, CF_STATUS, ST_ACK | ST_DRIVER | ST_FEATURES_OK);
    if r8(common_va, CF_STATUS) & ST_FEATURES_OK == 0 {
        w8(common_va, CF_STATUS, ST_FAILED);
        log::puts("virtio: features rejected\n");
        return;
    }
    w16(common_va, CF_QUEUE_SEL, 0);
    let mut size = r16(common_va, CF_QUEUE_SIZE);
    if size == 0 {
        w8(common_va, CF_STATUS, ST_FAILED);
        log::puts("virtio: queue size bad\n");
        return;
    }
    if size > VQ_MAX {
        w16(common_va, CF_QUEUE_SIZE, VQ_MAX);
        size = VQ_MAX;
    }
    if r16(common_va, CF_NUM_QUEUES) == 0 {
        w8(common_va, CF_STATUS, ST_FAILED);
        log::puts("virtio: no queues\n");
        return;
    }
    w64(common_va, CF_QUEUE_DESC, desc_pa);
    w64(common_va, CF_QUEUE_AVAIL, avail_pa);
    w64(common_va, CF_QUEUE_USED, used_pa);
    w16(common_va, CF_QUEUE_ENABLE, 1);
    w8(common_va, CF_STATUS, ST_ACK | ST_DRIVER | ST_FEATURES_OK | ST_DRIVER_OK);
    if r8(common_va, CF_STATUS) & ST_FAILED != 0 {
        log::puts("virtio: driver rejected\n");
        return;
    }
    let notify_off = r16(common_va, CF_QUEUE_NOTIFY_OFF);
    let cap = (r32(device_va, 0) as u64) | ((r32(device_va, 4) as u64) << 32);
    POOL_PA.store(pool_pa, Ordering::Relaxed);
    *DEV.lock() = Some(Dev {
        common_va,
        device_va,
        notify_va,
        mult: if multiplier == 0 { 1 } else { multiplier },
        notify_off,
        size,
        last_used: 0,
        sectors: cap,
        meta_pa,
        data_pa,
    });
    if cap == 0 {
        log::puts("virtio: blk empty\n");
        return;
    }
    let mut probe = [0u8; 512];
    if read_sectors(&mut probe, 0, 1) != 512 {
        *DEV.lock() = None;
        log::puts("virtio: blk probe failed\n");
        dump_state(size, notify_off, desc_pa, avail_pa, used_pa, meta_pa);
        return;
    }
    log::puts("virtio: blk ready sectors=");
    log::dec64(cap);
    log::putc(b'\n');
}

fn dump_state(size: u16, notify_off: u16, desc_pa: u64, avail_pa: u64, used_pa: u64, meta_pa: u64) {
    log::puts("virtio: qsize=");
    log::dec64(size as u64);
    log::puts(" noff=");
    log::dec64(notify_off as u64);
    log::puts(" desc=0x");
    log::hex64(desc_pa);
    log::puts(" avail=0x");
    log::hex64(avail_pa);
    log::puts(" used=0x");
    log::hex64(used_pa);
    log::puts(" meta=0x");
    log::hex64(meta_pa);
    log::putc(b'\n');
    for i in 0..3usize {
        let d = DESC_VA + (i as u64) * 16;
        log::puts("d");
        log::dec64(i as u64);
        log::puts(" addr=0x");
        log::hex64(r64(d, 0));
        log::puts(" len=");
        log::dec64(r32(d, 8) as u64);
        log::puts(" fl=");
        log::dec64(r16(d, 12) as u64);
        log::puts(" nx=");
        log::dec64(r16(d, 14) as u64);
        log::putc(b'\n');
    }
    log::puts("avail idx=");
    log::dec64(r16(AVAIL_VA, 2) as u64);
    log::puts(" used idx=");
    log::dec64(r16(USED_VA, 2) as u64);
    log::putc(b'\n');
}

pub fn ready() -> bool {
    DEV.lock().is_some()
}

pub fn sectors() -> u64 {
    match DEV.lock().as_ref() {
        Some(d) => d.sectors,
        None => 0,
    }
}

fn desc_set(i: usize, addr: u64, len: u32, flags: u16, next: u16) {
    let d = DESC_VA + (i as u64) * 16;
    w64(d, 0, addr);
    w32(d, 8, len);
    w16(d, 12, flags);
    w16(d, 14, next);
}

static POOL_PA: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

fn heal() {
    let pool_pa = POOL_PA.load(Ordering::Relaxed);
    if pool_pa == 0 {
        return;
    }
    let mut fixed = 0u64;
    for i in 0..POOL_PAGES as u64 {
        let va = DMA_VA + i * 4096;
        let want = pool_pa + i * 4096;
        if mm::translate_va(va) != want {
            mm::remap_mmio(va, want);
            fixed += 1;
        }
    }
    if fixed > 0 {
        log::puts("virtio: healed ");
        log::dec64(fixed);
        log::puts(" mappings\n");
    }
}

fn submit(kind: u32, lba: u64, span: usize, from_dev: bool) -> i64 {
    heal();
    let mut g = DEV.lock();
    let Some(d) = g.as_mut() else {
        return -1;
    };
    if span == 0 || span > 4096 || 3 > d.size as usize {
        return -1;
    }
    unsafe {
        (META_VA as *mut u32).write_volatile(kind);
        ((META_VA + 4) as *mut u32).write_volatile(0);
        ((META_VA + 8) as *mut u64).write_volatile(lba);
        ((META_VA + 16) as *mut u8).write_volatile(0);
    }
    desc_set(0, d.meta_pa, 16, F_NEXT, 1);
    let flags = F_NEXT | if from_dev { F_WRITE } else { 0 };
    desc_set(1, d.data_pa[0], span as u32, flags, 2);
    desc_set(2, d.meta_pa + 16, 1, F_WRITE, 0);
    let head = r16(AVAIL_VA, 2);
    w16(AVAIL_VA, 4 + ((head % d.size) as u64) * 2, 0);
    w16(AVAIL_VA, 2, head.wrapping_add(1));
    fence(Ordering::SeqCst);
    w16(d.notify_va, d.notify_off as u64 * d.mult as u64, 0);
    fence(Ordering::SeqCst);
    let last = d.last_used;
    let size = d.size;
    let mut spins = 0u64;
    while r16(USED_VA, 2) == last {
        spins += 1;
        if spins > 20_000_000 {
            return -6;
        }
    }
    let slot = USED_VA + 4 + ((last % size) as u64) * 8;
    let elem = r32(slot, 0);
    d.last_used = last.wrapping_add(1);
    if elem != 0 {
        return -6;
    }
    let st = r8(META_VA, 16);
    if st != 0 {
        return -6;
    }
    0
}

fn chunk() -> u64 {
    DATA_PAGES as u64
}

pub fn read_sectors(buf: &mut [u8], lba: u64, n: u64) -> i64 {
    if !ready() {
        return -1;
    }
    crate::log::puts_raw("blk: r lba=");
    crate::log::dec_raw(lba);
    crate::log::puts_raw(" n=");
    crate::log::dec_raw(n);
    crate::log::rawc(b'\n');
    if (n as usize) * 512 > buf.len() {
        return -2;
    }
    let mut done = 0u64;
    while done < n {
        let c = (n - done).min(chunk());
        heal();
        if submit(REQ_IN, lba + done, (c * 512) as usize, true) < 0 {
            return -6;
        }
        fence(Ordering::SeqCst);
        let span = (c * 512) as usize;
        let src = DATA_VA as *const u8;
        unsafe {
            core::ptr::copy_nonoverlapping(src, buf.as_mut_ptr().add((done * 512) as usize), span)
        };
        done += c;
    }
    (n * 512) as i64
}

pub fn write_sectors(buf: &[u8], lba: u64, n: u64) -> i64 {
    if !ready() {
        return -1;
    }
    crate::log::puts_raw("blk: w lba=");
    crate::log::dec_raw(lba);
    crate::log::puts_raw(" n=");
    crate::log::dec_raw(n);
    crate::log::rawc(b'\n');
    let mut done = 0u64;
    while done < n {
        let c = (n - done).min(chunk());
        heal();
        let span = (c * 512) as usize;
        let dst = DATA_VA as *mut u8;
        let lo = (done * 512) as usize;
        let take = span.min(buf.len().saturating_sub(lo));
        if take > 0 {
            unsafe { core::ptr::copy_nonoverlapping(buf.as_ptr().add(lo), dst, take) };
        }
        if take < span {
            unsafe { core::ptr::write_bytes(dst.add(take), 0, span - take) };
        }
        fence(Ordering::SeqCst);
        if submit(REQ_OUT, lba + done, span, false) < 0 {
            return -6;
        }
        done += c;
    }
    (n * 512) as i64
}
