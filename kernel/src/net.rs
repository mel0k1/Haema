use core::sync::atomic::{AtomicU64, Ordering};
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet, SocketStorage};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::{icmp, tcp};
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, HardwareAddress, IpCidr, Ipv4Address, Ipv4Cidr};
use spin::Mutex;
use crate::log;

const NET_MMIO_VA: u64 = 0xffff_c000_0001_0000;
const NET_DMA_VA: u64 = 0xffff_c000_0002_0000;
const RX_N: usize = 32;
const TX_N: usize = 8;
const MTU: usize = 1514;

static NET: Mutex<Option<Stack>> = Mutex::new(None);
static NET_STATE: AtomicU64 = AtomicU64::new(0);
static mut STACK_STOR: [SocketStorage; 32] = [SocketStorage::EMPTY; 32];
static mut US_RX: [[u8; 8192]; 16] = [[0; 8192]; 16];
static mut US_TX: [[u8; 8192]; 16] = [[0; 8192]; 16];
static US_SLOTS: Mutex<[Option<SocketHandle>; 16]> = Mutex::new([None; 16]);
static US_GEN: Mutex<[u64; 16]> = Mutex::new([0; 16]);
static LST_PORT: AtomicU64 = AtomicU64::new(0);
static LST_SLOTS: Mutex<[usize; 8]> = Mutex::new([16; 8]);
static LST_N: AtomicU64 = AtomicU64::new(0);
static NEXT_PORT: AtomicU64 = AtomicU64::new(40960);
static IRQ_COUNT: AtomicU64 = AtomicU64::new(0);
static IRQ_DBG: AtomicU64 = AtomicU64::new(0);

#[repr(C, align(8))]
struct Txd {
    addr: u64,
    len: u16,
    cso: u8,
    cmd: u8,
    sta: u8,
    css: u8,
    special: u16,
}

#[repr(C, align(8))]
struct Rxd {
    addr: u64,
    len: u16,
    csum: u16,
    sta: u8,
    err: u8,
    special: u16,
}

struct Dev {
    mmio: u64,
    rx_desc: u64,
    tx_desc: u64,
    rx_desc_va: u64,
    tx_desc_va: u64,
    rx_buf: [u64; RX_N],
    tx_buf: [u64; TX_N],
    rx_va: [u64; RX_N],
    tx_va: [u64; TX_N],
    rx_idx: usize,
    tx_idx: usize,
}

impl Dev {
    fn rd(&self, off: u64) -> u32 {
        unsafe { ((self.mmio + off) as *const u32).read_volatile() }
    }

    fn wr(&self, off: u64, v: u32) {
        unsafe { ((self.mmio + off) as *mut u32).write_volatile(v) }
    }

    fn tx_desc(&self, i: usize) -> *mut Txd {
        (self.tx_desc_va + (i * 16) as u64) as *mut Txd
    }

    fn rx_desc(&self, i: usize) -> *mut Rxd {
        (self.rx_desc_va + (i * 16) as u64) as *mut Rxd
    }
}

unsafe fn pci_read(off: u32) -> u32 {
    unsafe {
        Port::<u32>::new(0xcf8).write(0x8000_0000 | off);
        Port::<u32>::new(0xcfc).read()
    }
}

use x86_64::instructions::port::Port;

unsafe fn pci_write(off: u32, v: u32) {
    unsafe {
        Port::<u32>::new(0xcf8).write(0x8000_0000 | off);
        Port::<u32>::new(0xcfc).write(v);
    }
}

fn find_nic() -> Option<(u32, u64, u32)> {
    for d in 0..32u32 {
        let base = d << 11;
        let id = unsafe { pci_read(base) };
        if (id & 0xffff) == 0xffff {
            continue;
        }
        if (id >> 16) == 0x100e && (id & 0xffff) == 0x8086 {
            let bar = unsafe { pci_read(base | 0x10) } & 0xffff_fff0;
            if bar != 0 {
                let cmd = unsafe { pci_read(base | 0x04) };
                unsafe { pci_write(base | 0x04, cmd | 0x7) };
                let line = unsafe { pci_read(base | 0x3c) } & 0xff;
                return Some((base, bar as u64, line));
            }
        }
    }
    None
}

struct Stack {
    dev: Dev,
    iface: Interface,
    sockets: SocketSet<'static>,
}

pub fn init() {
    let Some((_base, bar, line)) = find_nic() else {
        log::puts("net: no e1000\n");
        return;
    };
    for p in 0..8u64 {
        crate::mm::map_mmio(NET_MMIO_VA + p * 4096, bar + p * 4096);
    }
    let mut rx_pa = [0u64; RX_N];
    let mut tx_pa = [0u64; TX_N];
    let mut rx_va = [0u64; RX_N];
    let mut tx_va = [0u64; TX_N];
    let mut va = NET_DMA_VA;
    let mut grab = |pa: &mut [u64], v: &mut [u64]| -> bool {
        for i in 0..pa.len() {
            let Some(p) = crate::mm::alloc_frame() else {
                return false;
            };
            crate::mm::map_mmio(va, p);
            pa[i] = p;
            v[i] = va + 4096 - 2048;
            va += 4096;
        }
        true
    };
    if !grab(&mut rx_pa, &mut rx_va) || !grab(&mut tx_pa, &mut tx_va) {
        log::puts("net: dma alloc failed\n");
        return;
    }
    let mut dev = Dev {
        mmio: NET_MMIO_VA,
        rx_desc: rx_pa[0],
        tx_desc: tx_pa[0],
        rx_desc_va: rx_va[0] - 2048,
        tx_desc_va: tx_va[0] - 2048,
        rx_buf: rx_pa,
        tx_buf: tx_pa,
        rx_va,
        tx_va,
        rx_idx: 0,
        tx_idx: 0,
    };
    dev.wr(0x0000, 0x8000_0000);
    dev.wr(0x0000, 0x60);
    dev.wr(0x00d8, 0xffff_ffff);
    let ral = dev.rd(0x5400);
    let rah = dev.rd(0x5404);
    let mut mac = [0u8; 6];
    mac[0] = (ral & 0xff) as u8;
    mac[1] = ((ral >> 8) & 0xff) as u8;
    mac[2] = ((ral >> 16) & 0xff) as u8;
    mac[3] = ((ral >> 24) & 0xff) as u8;
    mac[4] = (rah & 0xff) as u8;
    mac[5] = ((rah >> 8) & 0xff) as u8;
    for i in 0..RX_N {
        unsafe {
            let d = dev.rx_desc(i);
            (*d).addr = dev.rx_buf[i] + 2048;
            (*d).sta = 0;
        }
    }
    for i in 0..TX_N {
        unsafe {
            let d = dev.tx_desc(i);
            (*d).sta = 0;
            (*d).addr = dev.tx_buf[i] + 2048;
        }
    }
    dev.wr(0x2800, rx_pa[0] as u32);
    dev.wr(0x2804, (rx_pa[0] >> 32) as u32);
    dev.wr(0x2808, (RX_N * 16) as u32);
    dev.wr(0x2810, 0);
    dev.wr(0x3800, tx_pa[0] as u32);
    dev.wr(0x3804, (tx_pa[0] >> 32) as u32);
    dev.wr(0x3808, (TX_N * 16) as u32);
    dev.wr(0x3810, 0);
    dev.wr(0x0400, 0x0004_00fa);
    dev.wr(0x0100, 0x0003_801e);
    let ral = (mac[0] as u32) | (mac[1] as u32) << 8 | (mac[2] as u32) << 16 | (mac[3] as u32) << 24;
    dev.wr(0x5400, ral);
    dev.wr(
        0x5404,
        (mac[4] as u32) | (mac[5] as u32) << 8 | 0x8000_0000,
    );
    dev.wr(0x2818, (RX_N - 1) as u32);
    dev.rd(0x00c0);
    dev.wr(0x00d0, 0x80);
    crate::irq::route_lvl(line as u32, crate::irq::NETV as u32);
    log::puts("net: irq gsi=");
    log::dec64(line as u64);
    log::putc(b'\n');
    let eaddr = EthernetAddress(mac);
    let cfg = Config::new(HardwareAddress::Ethernet(eaddr));
    let mut iface = Interface::new(cfg, &mut dev, Instant::from_millis(0));
    iface.update_ip_addrs(|a| {
        if a.push(IpCidr::Ipv4(Ipv4Cidr::new(Ipv4Address::new(10, 0, 2, 15), 24))).is_err() {
            log::puts("net: ip failed\n");
        }
    });
    if iface
        .routes_mut()
        .add_default_ipv4_route(Ipv4Address::new(10, 0, 2, 2))
        .is_err()
    {
        log::puts("net: route failed\n");
        return;
    }
    let stor: &'static mut [SocketStorage] = unsafe {
        core::slice::from_raw_parts_mut(
            (&raw const STACK_STOR) as *mut SocketStorage,
            32,
        )
    };
    let sockets = SocketSet::new(stor);
    let mut g = NET.lock();
    *g = Some(Stack {
        dev,
        iface,
        sockets,
    });
    NET_STATE.store(1, Ordering::Relaxed);
    log::puts("net: e1000 up ip=10.0.2.15 echo tcp:1234\n");
}

pub fn poll() {
    if NET_STATE.load(Ordering::Relaxed) == 0 {
        return;
    }
    if let Some(mut g) = NET.try_lock() {
        if let Some(st) = g.as_mut() {
            process(st);
        }
    }
}

pub fn irq_handler() {
    if NET_STATE.load(Ordering::Relaxed) == 0 {
        return;
    }
    IRQ_COUNT.fetch_add(1, Ordering::Relaxed);
    if IRQ_DBG.swap(1, Ordering::Relaxed) == 0 {
        log::puts("net: first hardware irq\n");
    }
    let mut g = NET.lock();
    if let Some(st) = g.as_mut() {
        st.dev.rd(0x00c0);
        process(st);
    }
}

fn process(st: &mut Stack) {
    let now = Instant::from_millis(crate::irq::TICKS.load(Ordering::Relaxed) as i64);
    st.iface.poll(now, &mut st.dev, &mut st.sockets);
}


pub fn usock_connect(ip: u32, port: u16) -> i64 {
    if NET_STATE.load(Ordering::Relaxed) == 0 {
        return -6i64;
    }
    let mut g = NET.lock();
    let Some(st) = g.as_mut() else {
        return -6i64;
    };
    let mut slots = US_SLOTS.lock();
    let Some(ui) = (0..16usize).find(|i| slots[*i].is_none()) else {
        return -5i64;
    };
    let rx: &'static mut [u8] =
        unsafe { core::slice::from_raw_parts_mut(US_RX[ui].as_mut_ptr(), 8192) };
    let tx: &'static mut [u8] =
        unsafe { core::slice::from_raw_parts_mut(US_TX[ui].as_mut_ptr(), 8192) };
    let mut s = tcp::Socket::new(tcp::SocketBuffer::new(rx), tcp::SocketBuffer::new(tx));
    let local = NEXT_PORT.fetch_add(1, Ordering::Relaxed) as u16;
    let dst = Ipv4Address::new(
        (ip >> 24) as u8,
        (ip >> 16) as u8,
        (ip >> 8) as u8,
        ip as u8,
    );
    if s.connect(st.iface.context(), (dst, port), local).is_err() {
        return -6i64;
    }
    let h = st.sockets.add(s);
    slots[ui] = Some(h);
    let gtag = (*US_GEN.lock())[ui];
    ((ui as u64) | (gtag << 4)) as i64
}

fn with_user_sock<R>(h: u64, f: impl FnOnce(&mut tcp::Socket) -> R) -> Option<R> {
    let slot = (h & 0xf) as usize;
    let gtag = h >> 4;
    if slot >= 16 {
        return None;
    }
    let mut g = NET.try_lock()?;
    let st = g.as_mut()?;
    let slots = US_SLOTS.lock();
    let gens = US_GEN.lock();
    if gens[slot] != gtag {
        return None;
    }
    let sh = slots[slot]?;
    Some(f(st.sockets.get_mut::<tcp::Socket>(sh)))
}

pub fn usock_state(h: u64) -> u64 {
    with_user_sock(h, |s| match s.state() {
        smoltcp::socket::tcp::State::Established => 3,
        smoltcp::socket::tcp::State::SynSent | smoltcp::socket::tcp::State::SynReceived => 1,
        smoltcp::socket::tcp::State::Closed
        | smoltcp::socket::tcp::State::Listen
        | smoltcp::socket::tcp::State::TimeWait => 0,
        _ => 2,
    })
    .unwrap_or(0)
}

pub fn usock_send(h: u64, buf: *const u8, len: usize) -> i64 {
    let data = unsafe { core::slice::from_raw_parts(buf, len) };
    with_user_sock(h, |s| match s.send_slice(data) {
        Ok(n) => n as i64,
        Err(_) => -6i64,
    })
    .unwrap_or(-6i64)
}

pub fn usock_recv(h: u64, buf: *mut u8, len: usize) -> i64 {
    let out = unsafe { core::slice::from_raw_parts_mut(buf, len) };
    with_user_sock(h, |s| match s.recv_slice(out) {
        Ok(n) => n as i64,
        Err(_) => -6i64,
    })
    .unwrap_or(-6i64)
}

static PING_SOCK: Mutex<Option<SocketHandle>> = Mutex::new(None);
static PING_SEQ: AtomicU64 = AtomicU64::new(0);
static mut PING_RX: [u8; 2048] = [0; 2048];
static mut PING_TX: [u8; 2048] = [0; 2048];
static mut PING_RX_META: [icmp::PacketMetadata; 4] = [icmp::PacketMetadata::EMPTY; 4];
static mut PING_TX_META: [icmp::PacketMetadata; 4] = [icmp::PacketMetadata::EMPTY; 4];

pub fn usock_ping(ip: u32, buf: *const u8, len: usize) -> i64 {
    if NET_STATE.load(Ordering::Relaxed) == 0 || len == 0 || len > 1200 {
        return -2i64;
    }
    let dst = Ipv4Address::new((ip >> 24) as u8, (ip >> 16) as u8, (ip >> 8) as u8, ip as u8);
    let mut req = [0u8; 1300];
    let seq = PING_SEQ.fetch_add(1, Ordering::Relaxed) as u16;
    req[0] = 8;
    req[1] = 0;
    req[4] = 0x48;
    req[5] = 0x41;
    req[6] = (seq >> 8) as u8;
    req[7] = seq as u8;
    unsafe { core::ptr::copy_nonoverlapping(buf, req[8..].as_mut_ptr(), len) };
    let total = 8 + len;
    let mut sum: u32 = 0;
    let mut i = 0usize;
    while i < total {
        let hi = req[i] as u32;
        let lo = if i + 1 < total { req[i + 1] as u32 } else { 0 };
        sum += (hi << 8) | lo;
        i += 2;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    let cks = !(sum as u16);
    req[2] = (cks >> 8) as u8;
    req[3] = cks as u8;

    let handle = {
        let mut ps = PING_SOCK.lock();
        match *ps {
            Some(h) => h,
            None => {
                let rx_meta: &'static mut [icmp::PacketMetadata] =
                    unsafe { core::slice::from_raw_parts_mut(core::ptr::addr_of_mut!(PING_RX_META).cast(), 4) };
                let rx: &'static mut [u8] =
                    unsafe { core::slice::from_raw_parts_mut(core::ptr::addr_of_mut!(PING_RX).cast(), 2048) };
                let tx_meta: &'static mut [icmp::PacketMetadata] =
                    unsafe { core::slice::from_raw_parts_mut(core::ptr::addr_of_mut!(PING_TX_META).cast(), 4) };
                let tx: &'static mut [u8] =
                    unsafe { core::slice::from_raw_parts_mut(core::ptr::addr_of_mut!(PING_TX).cast(), 2048) };
                let sock = icmp::Socket::new(
                    icmp::PacketBuffer::new(&mut rx_meta[..], &mut rx[..]),
                    icmp::PacketBuffer::new(&mut tx_meta[..], &mut tx[..]),
                );
                let mut g = NET.lock();
                let Some(st) = g.as_mut() else {
                    return -6i64;
                };
                let h = st.sockets.add(sock);
                *ps = Some(h);
                h
            }
        }
    };
    {
        let mut g = NET.lock();
        let Some(st) = g.as_mut() else {
            return -6i64;
        };
        let sock = st.sockets.get_mut::<icmp::Socket>(handle);
        let _ = sock.bind(icmp::Endpoint::Ident(0x4841));
        if sock.send_slice(&req[..total], dst.into()).is_err() {
            return -6i64;
        }
    }
    let start = crate::irq::TICKS.load(Ordering::Relaxed);
    let mut rsp = [0u8; 2048];
    let mut result = -6i64;
    loop {
        {
            let mut g = NET.lock();
            if let Some(st) = g.as_mut() {
                let now = Instant::from_millis(crate::irq::TICKS.load(Ordering::Relaxed) as i64);
                st.iface.poll(now, &mut st.dev, &mut st.sockets);
                let sock = st.sockets.get_mut::<icmp::Socket>(handle);
                if let Ok((n, _src)) = sock.recv_slice(&mut rsp[..]) {
                    if n >= 8
                        && rsp[0] == 0
                        && rsp[4] == req[4]
                        && rsp[5] == req[5]
                        && rsp[6] == req[6]
                        && rsp[7] == req[7]
                    {
                        let plen = (n - 8).min(len);
                        unsafe {
                            core::ptr::copy_nonoverlapping(rsp[8..].as_ptr(), buf as *mut u8, plen)
                        };
                        result = plen as i64;
                    }
                }
            }
        }
        if result >= 0 {
            break;
        }
        if crate::irq::TICKS.load(Ordering::Relaxed).wrapping_sub(start) > 100 {
            break;
        }
    }
    result
}

pub fn usock_close(h: u64) -> i64 {
    let slot = (h & 0xf) as usize;
    let gtag = h >> 4;
    if slot >= 16 {
        return -2i64;
    }
    let mut g = NET.lock();
    let Some(st) = g.as_mut() else {
        return -6i64;
    };
    let mut slots = US_SLOTS.lock();
    let mut gens = US_GEN.lock();
    if gens[slot] != gtag {
        return -2i64;
    }
    let Some(sh) = slots[slot].take() else {
        return -2i64;
    };
    st.sockets.get_mut::<tcp::Socket>(sh).close();
    st.sockets.remove(sh);
    gens[slot] += 1;
    0
}

pub fn usock_listen(port: u16, backlog: usize) -> i64 {
    if NET_STATE.load(Ordering::Relaxed) == 0 {
        return -6i64;
    }
    if backlog == 0 || backlog > 4 {
        return -2i64;
    }
    if LST_N.load(Ordering::Relaxed) > 0 {
        return -5i64;
    }
    let mut g = NET.lock();
    let Some(st) = g.as_mut() else {
        return -6i64;
    };
    let mut slots = US_SLOTS.lock();
    let mut lst = LST_SLOTS.lock();
    for b in 0..backlog {
        let Some(ui) = (0..16usize).find(|i| slots[*i].is_none()) else {
            return -5i64;
        };
        let rx: &'static mut [u8] =
            unsafe { core::slice::from_raw_parts_mut(US_RX[ui].as_mut_ptr(), 8192) };
        let tx: &'static mut [u8] =
            unsafe { core::slice::from_raw_parts_mut(US_TX[ui].as_mut_ptr(), 8192) };
        let mut sk = tcp::Socket::new(tcp::SocketBuffer::new(rx), tcp::SocketBuffer::new(tx));
        if sk.listen(port).is_err() {
            return -6i64;
        }
        let h = st.sockets.add(sk);
        slots[ui] = Some(h);
        lst[b] = ui;
    }
    LST_PORT.store(port as u64, Ordering::Relaxed);
    LST_N.store(backlog as u64, Ordering::Relaxed);
    log::puts("net: listen tcp:");
    log::dec64(port as u64);
    log::puts(" backlog ");
    log::dec64(backlog as u64);
    log::putc(b'\n');
    0
}

pub fn usock_accept(peer_out: *mut u8) -> i64 {
    if NET_STATE.load(Ordering::Relaxed) == 0 {
        return -6i64;
    }
    let port = LST_PORT.load(Ordering::Relaxed) as u16;
    let n = LST_N.load(Ordering::Relaxed) as usize;
    if n == 0 {
        return -2i64;
    }
    let mut g = NET.lock();
    let Some(st) = g.as_mut() else {
        return -6i64;
    };
    let mut slots = US_SLOTS.lock();
    let mut lst = LST_SLOTS.lock();
    let gens = US_GEN.lock();
    for b in 0..n {
        let ui = lst[b];
        if ui >= 16 {
            continue;
        }
        let Some(sh) = slots[ui] else {
            continue;
        };
        let est = st.sockets.get_mut::<tcp::Socket>(sh).state()
            == smoltcp::socket::tcp::State::Established;
        if !est {
            continue;
        }
        let Some(ep) = st.sockets.get_mut::<tcp::Socket>(sh).remote_endpoint() else {
            continue;
        };
        if let smoltcp::wire::IpAddress::Ipv4(a) = ep.addr {
            let o = a.octets();
            unsafe {
                core::ptr::write(peer_out, o[0]);
                core::ptr::write(peer_out.add(1), o[1]);
                core::ptr::write(peer_out.add(2), o[2]);
                core::ptr::write(peer_out.add(3), o[3]);
                core::ptr::write(peer_out.add(4), (ep.port >> 8) as u8);
                core::ptr::write(peer_out.add(5), (ep.port & 0xff) as u8);
                core::ptr::write(peer_out.add(6), 0);
                core::ptr::write(peer_out.add(7), 0);
            }
        }
        let Some(nui) = (0..16usize).find(|i| slots[*i].is_none()) else {
            return -5i64;
        };
        let rx: &'static mut [u8] =
            unsafe { core::slice::from_raw_parts_mut(US_RX[nui].as_mut_ptr(), 8192) };
        let tx: &'static mut [u8] =
            unsafe { core::slice::from_raw_parts_mut(US_TX[nui].as_mut_ptr(), 8192) };
        let mut sk = tcp::Socket::new(tcp::SocketBuffer::new(rx), tcp::SocketBuffer::new(tx));
        if sk.listen(port).is_err() {
            return -6i64;
        }
        let nh = st.sockets.add(sk);
        slots[nui] = Some(nh);
        lst[b] = nui;
        let hret = ((ui as u64) | (gens[ui] << 4)) as i64;
        return hret;
    }
    0
}

struct Rx<'a> {
    buf: &'a mut [u8],
    dev: &'a mut Dev,
}

impl RxToken for Rx<'_> {
    fn consume<R, F>(self, f: F) -> R
    where
        F: FnOnce(&[u8]) -> R,
    {
        let r = f(&self.buf);
        let idx = self.dev.rx_idx;
        unsafe {
            (*self.dev.rx_desc(idx)).sta = 0;
            self.dev.wr(0x2818, idx as u32);
        }
        self.dev.rx_idx = (idx + 1) & (RX_N - 1);
        r
    }
}

struct Tx<'a> {
    dev: *mut Dev,
    _p: core::marker::PhantomData<&'a mut ()>,
}

impl TxToken for Tx<'_> {
    fn consume<R, F>(self, len: usize, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        let dev = unsafe { &mut *self.dev };
        let idx = dev.tx_idx;
        let next = (idx + 1) & (TX_N - 1);
        let buf = unsafe { core::slice::from_raw_parts_mut(dev.tx_va[idx] as *mut u8, len) };
        let r = f(buf);
        unsafe {
            let d = dev.tx_desc(idx);
            (*d).len = len as u16;
            (*d).cmd = 0x0b;
            (*d).sta = 0;
        }
        dev.wr(0x3818, next as u32);
        let mut spins = 0u32;
        while unsafe { (*dev.tx_desc(idx)).sta } & 8 == 0 {
            spins += 1;
            if spins > 20_000_000 {
                break;
            }
        }
        dev.tx_idx = next;
        r
    }
}

impl Device for Dev {
    type RxToken<'a> = Rx<'a> where Self: 'a;
    type TxToken<'a> = Tx<'a> where Self: 'a;

    fn receive(&mut self, _timestamp: Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let d = self.rx_desc(self.rx_idx);
        let sta = unsafe { (*d).sta };
        if sta & 1 == 0 {
            return None;
        }
        let len = unsafe { (*d).len } as usize;
        if len == 0 || len > MTU {
            unsafe {
                (*d).sta = 0;
                self.wr(0x2818, self.rx_idx as u32);
            }
            self.rx_idx = (self.rx_idx + 1) & (RX_N - 1);
            return None;
        }
        let p = self.rx_va[self.rx_idx] as *mut u8;
        let buf = unsafe { core::slice::from_raw_parts_mut(p, len) };
        let d = self as *mut Dev;
        Some((Rx { buf, dev: self }, Tx { dev: d, _p: core::marker::PhantomData }))
    }

    fn transmit(&mut self, _timestamp: Instant) -> Option<Self::TxToken<'_>> {
        let d = self as *mut Dev;
        Some(Tx {
            dev: d,
            _p: core::marker::PhantomData,
        })
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ethernet;
        c.max_transmission_unit = MTU;
        c.max_burst_size = Some(1);
        c
    }
}
