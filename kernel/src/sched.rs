use core::sync::atomic::{AtomicU64, Ordering};

use alloc::boxed::Box;
use alloc::vec::Vec;
use crate::cpu;
use crate::halt;
use crate::ipc;
use crate::log;
use crate::mm;

pub const QUANTUM: u64 = 10;

const MAX_CPUS: usize = 8;
static QUANTUM_LEFT: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(QUANTUM) }; MAX_CPUS];
static BLOCK_REQ: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static BLOCK_SNAP: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static WAKE_SEQ: AtomicU64 = AtomicU64::new(0);
static CPU_RAN: AtomicU64 = AtomicU64::new(0);
static CPU_TICKED: AtomicU64 = AtomicU64::new(0);
static CPU_EMPTY: AtomicU64 = AtomicU64::new(0);
static mut IDLE_FRAMES: [[u64; FRAME_SLOTS]; MAX_CPUS] = [[0; FRAME_SLOTS]; MAX_CPUS];
static mut IDLE_IRQ: [[u64; 512]; MAX_CPUS] = [[0; 512]; MAX_CPUS];

#[unsafe(naked)]
pub extern "C" fn haema_ap_halt() -> ! {
    core::arch::naked_asm!("haema_ap_halt_loop:", "hlt", "jmp haema_ap_halt_loop");
}

pub fn build_idle(idx: usize) {
    if idx >= MAX_CPUS {
        return;
    }
    unsafe {
        let f = core::ptr::addr_of_mut!(IDLE_FRAMES[idx]) as *mut u64;
        let top = core::ptr::addr_of_mut!(IDLE_IRQ[idx]) as *mut u64 as usize as u64
            + 512u64 * 8;
        core::ptr::write_volatile(f.add(17), haema_ap_halt as extern "C" fn() -> ! as usize as u64);
        core::ptr::write_volatile(f.add(18), 0x08);
        core::ptr::write_volatile(f.add(19), 0x202);
        core::ptr::write_volatile(f.add(20), top);
        core::ptr::write_volatile(f.add(21), 0x10);
    }
}

pub fn ap_idle_ctx(idx: usize) -> u64 {
    unsafe { core::ptr::addr_of_mut!(IDLE_FRAMES[idx]) as usize as u64 }
}

pub fn arm_ap_idle(idx: usize) -> u64 {
    build_idle(idx);
    cpu::set_irq_stack(idle_stack_top(idx));
    ap_idle_ctx(idx)
}

fn idle_stack_top(idx: usize) -> u64 {
    unsafe {
        core::ptr::addr_of_mut!(IDLE_IRQ[idx]) as *mut u64 as usize as u64 + 512u64 * 8
    }
}

fn go_idle(idx: usize) -> u64 {
    cpu::set_cur(0);
    mm::load_root(crate::mm::paging::kernel_root());
    cpu::set_irq_stack(idle_stack_top(idx));
    ap_idle_ctx(idx)
}

fn note_run() {
    let idx = cpu::cur_idx();
    let bit = 1u64 << idx;
    if CPU_RAN.fetch_or(bit, Ordering::AcqRel) & bit == 0 {
        let mut msg: [u8; 24] = [0; 24];
        let mut mp = 0usize;
        for ch in b"smp: run cpu " {
            msg[mp] = *ch;
            mp += 1;
        }
        mp += put_dec_buf(idx, &mut msg[mp..]);
        msg[mp] = b'\n';
        mp += 1;
        log::puts(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
    }
}

const STACK_PAGES: u64 = 16;
const FRAME_SLOTS: usize = 22;
const QUEUE_CAP: usize = 256;
const PENDING_CAP: usize = 512;

const USER_CS: u64 = 0x33;
const USER_SS: u64 = 0x2b;
const USER_RFLAGS: u64 = 0x202;

pub struct Task {
    pub state: u8,
    pub ctx: u64,
    pub kstack: u64,
    pub mbox: u64,
    pub caps: u64,
    pub sysc: bool,
    pub sysnum: u64,
    pub page_next: u64,
    pub mod_idx: u64,
    pub root: u64,
    pub pending: [crate::ipc::Message; PENDING_CAP],
    pub pending_len: usize,
    pub reply: Option<crate::ipc::Message>,
}

const READY: u8 = 0;
const RUNNING: u8 = 1;
const BLOCKED: u8 = 2;
const DEAD: u8 = 3;
const NO_MOD: u64 = u64::MAX;

pub struct Scheduler {
    tasks: Vec<Option<Box<Task>>>,
    queue: [u64; QUEUE_CAP],
    qhead: usize,
    qtail: usize,
    wait_mbox: Vec<u64>,
}

impl Scheduler {
    const fn new() -> Scheduler {
        Scheduler {
            tasks: Vec::new(),
            queue: [0; QUEUE_CAP],
            qhead: 0,
            qtail: 0,
            wait_mbox: Vec::new(),
        }
    }

    fn push(&mut self, id: u64) {
        self.queue[self.qtail % QUEUE_CAP] = id;
        self.qtail += 1;
    }

    fn pop(&mut self) -> Option<u64> {
        if self.qhead == self.qtail {
            return None;
        }
        let id = self.queue[self.qhead % QUEUE_CAP];
        self.qhead += 1;
        Some(id)
    }

    fn get(&mut self, id: u64) -> &mut Task {
        let i = (id - 1) as usize;
        match self.tasks.get_mut(i).and_then(|t| t.as_mut()) {
            Some(t) => t,
            None => {
                log::puts("sched: no task ");
                log::dec64(id);
                log::putc(b'\n');
                halt();
            }
        }
    }
}

static SCHED: spin::Mutex<Scheduler> = spin::Mutex::new(Scheduler::new());

pub fn task_count() -> u64 {
    let s = SCHED.lock();
    s.tasks.len() as u64
}

pub fn current_id() -> u64 {
    cpu::cur_id()
}

pub fn current_mod() -> u64 {
    let cur = cpu::cur_id();
    if cur == 0 {
        return u64::MAX;
    }
    let s = SCHED.lock();
    match s.tasks[(cur - 1) as usize].as_ref() {
        Some(t) => t.mod_idx,
        None => u64::MAX,
    }
}

fn register_task(caps: u64, entry: u64, ss: u64, rsp: u64, cs: u64, rflags: u64, mod_idx: u64, root: u64) -> u64 {
    let mut s = SCHED.lock();
    let mut i = None;
    for k in 0..s.tasks.len() {
        if s.tasks[k].is_none() {
            i = Some(k);
            break;
        }
    }
    let i = match i {
        Some(i) => i,
        None => {
            s.tasks.push(None);
            s.wait_mbox.push(0);
            s.tasks.len() - 1
        }
    };
    let id = (i + 1) as u64;
    let stack = mm::alloc_stack(STACK_PAGES);
    let top = stack + STACK_PAGES * 4096;
    let base = top - (FRAME_SLOTS as u64 * 8);
    unsafe { build_frame(base, entry, ss, rsp, cs, rflags) };
    let mbox = ipc::create();
    s.tasks[i] = Some(Box::new(Task {
        state: READY,
        ctx: base,
        kstack: top,
        mbox,
        caps,
        sysc: false,
        sysnum: 0,
        page_next: 0,
        mod_idx: mod_idx,
        root,
        pending: [const { crate::ipc::Message { words: [0; 5] } }; PENDING_CAP],
        pending_len: 0,
        reply: None,
    }));
    s.push(id);
    id
}

pub fn spawn_user(entry: u64, ustack: u64, caps: u64, mod_idx: u64, root: u64) -> u64 {
    register_task(caps, entry, USER_SS, ustack, USER_CS, USER_RFLAGS, mod_idx, root)
}

unsafe fn build_frame(base: u64, entry: u64, ss: u64, rsp: u64, cs: u64, rflags: u64) {
    let p = base as *mut u64;
    for i in 0..FRAME_SLOTS {
        unsafe { core::ptr::write_volatile(p.add(i), 0u64) };
    }
    unsafe {
        core::ptr::write_volatile(p.add(17), entry);
        core::ptr::write_volatile(p.add(18), cs);
        core::ptr::write_volatile(p.add(19), rflags);
        core::ptr::write_volatile(p.add(20), rsp);
        core::ptr::write_volatile(p.add(21), ss);
    }
}

#[unsafe(naked)]
pub unsafe extern "C" fn enter_first(ctx: u64) -> ! {
    core::arch::naked_asm!(
        "mov rsp, rdi",
        "add rsp, 8",
        "mov rax, [rsp+136]",
        "test al, 3",
        "jz 9f",
        "mov ax, 0x2b",
        "mov ds, ax",
        "mov es, ax",
        "9:",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rbp",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "pop rbx",
        "pop rax",
        "add rsp, 8",
        "iretq",
    );
}

pub fn dispatch() -> ! {
    build_idle(0);
    let next = {
        let mut s = SCHED.lock();
        let Some(id) = s.pop() else {
            log::puts("sched: nothing to dispatch\n");
            halt();
        };
        let next = {
            let t = s.get(id);
            t.state = RUNNING;
            t.ctx
        };
        let root = s.get(id).root;
        cpu::set_cur(id);
        let kstack = s.get(id).kstack;
        mm::load_root(root);
        cpu::enter_task(kstack);
        next
    };
    unsafe { enter_first(next) }
}

pub fn task_caps(id: u64) -> u64 {
    let mut s = SCHED.lock();
    let i = (id - 1) as usize;
    match s.tasks[i].as_ref() {
        Some(t) => t.caps,
        None => 0,
    }
}

pub fn task_mbox(id: u64) -> u64 {
    let s = SCHED.lock();
    let i = (id - 1) as usize;
    match &s.tasks[i] {
        Some(t) => t.mbox,
        None => 0,
    }
}





pub fn stash_current(m: crate::ipc::Message) {
    let mut s = SCHED.lock();
    let cur = cpu::cur_id();
    let t = s.get(cur);
    if t.pending_len < PENDING_CAP {
        t.pending[t.pending_len] = m;
        t.pending_len += 1;
    }
}


pub fn take_pending_current() -> Option<crate::ipc::Message> {
    let mut s = SCHED.lock();
    let cur = cpu::cur_id();
    let t = s.get(cur);
    if t.pending_len == 0 {
        return None;
    }
    let m = t.pending[0];
    let mut i = 1;
    while i < t.pending_len {
        t.pending[i - 1] = t.pending[i];
        i += 1;
    }
    t.pending_len -= 1;
    Some(m)
}



pub fn take_reply_current() -> Option<crate::ipc::Message> {
    let mut s = SCHED.lock();
    let cur = cpu::cur_id();
    s.get(cur).reply.take()
}

pub fn current_mbox() -> u64 {
    let mut s = SCHED.lock();
    let cur = cpu::cur_id();
    s.get(cur).mbox
}

pub fn current_caps() -> u64 {
    let mut s = SCHED.lock();
    let cur = cpu::cur_id();
    s.get(cur).caps
}

pub fn fork_current(frame: *mut u64) -> u64 {
    let mut s = SCHED.lock();
    let cur = cpu::cur_id();
    let (caps, mod_idx, root) = {
        let t = s.get(cur);
        (t.caps, t.mod_idx, t.root)
    };
    let child_root = crate::mm::fork_tree(root);
    let i = match s.tasks.iter().position(|t| t.is_none()) {
        Some(i) => i,
        None => {
            s.tasks.push(None);
            s.wait_mbox.push(0);
            s.tasks.len() - 1
        }
    };
    let id = (i + 1) as u64;
    let stack = mm::alloc_stack(STACK_PAGES);
    let top = stack + STACK_PAGES * 4096;
    let base = top - (FRAME_SLOTS as u64 * 8);
    unsafe {
        let srcp = frame as *const u64;
        let dst = base as *mut u64;
        for k in 0..FRAME_SLOTS {
            dst.add(k).write_volatile(srcp.add(k).read_volatile());
        }
        dst.add(15).write_volatile(0);
    }
    let mbox = ipc::create();
    s.tasks[i] = Some(Box::new(Task {
        state: READY,
        ctx: base,
        kstack: top,
        mbox,
        caps,
        sysc: false,
        sysnum: 0,
        page_next: 0,
        mod_idx,
        root: child_root,
        pending: [const { crate::ipc::Message { words: [0; 5] } }; PENDING_CAP],
        pending_len: 0,
        reply: None,
    }));
    s.push(id);
    id
}

pub fn page_target(mbox: u64) -> (u64, u64) {
    let mut s = SCHED.lock();
    let mut i = 0usize;
    while i < s.tasks.len() {
        if let Some(t) = s.tasks[i].as_mut() {
            if t.mbox == mbox {
                let slot = t.page_next % crate::mm::PAGE_IN_SLOTS;
                t.page_next += 1;
                return (t.root, slot);
            }
        }
        i += 1;
    }
    (0, 0)
}

pub fn grant_caps(mbox: u64, caps: u64) -> bool {
    let mut s = SCHED.lock();
    for i in 0..s.tasks.len() {
        let mut hit = false;
        if let Some(t) = s.tasks[i].as_mut() {
            if t.mbox == mbox {
                t.caps |= caps;
                hit = true;
            }
        }
        if hit {
            return true;
        }
    }
    false
}

pub fn revoke_caps(mbox: u64, caps: u64) -> bool {
    let mut s = SCHED.lock();
    for i in 0..s.tasks.len() {
        let mut hit = false;
        if let Some(t) = s.tasks[i].as_mut() {
            if t.mbox == mbox {
                t.caps &= !caps;
                hit = true;
            }
        }
        if hit {
            return true;
        }
    }
    false
}

pub fn block_on_mailbox(mbox: u64) {
    let idx = cpu::cur_idx() as usize;
    BLOCK_SNAP[idx].store(WAKE_SEQ.load(Ordering::SeqCst), Ordering::SeqCst);
    BLOCK_REQ[idx].store(mbox, Ordering::SeqCst);
    unsafe { core::arch::asm!("int 0x40", options(nomem, nostack)) };
}

pub fn note_wake() {
    WAKE_SEQ.fetch_add(1, Ordering::SeqCst);
}

pub fn wake_mailbox(mbox: u64) {
    let mut s = SCHED.lock();
    let mut i = 0usize;
    while i < s.wait_mbox.len() {
        if s.wait_mbox[i] == mbox {
            let id = (i + 1) as u64;
            let state = s.get(id).state;
            if state == BLOCKED {
                s.get(id).state = READY;
                s.push(id);
            }
        }
        i += 1;
    }
}

pub fn deliver_reply(mbox: u64, m: crate::ipc::Message) -> bool {
    if mbox == 0 {
        return false;
    }
    let mut s = SCHED.lock();
    for i in 0..s.tasks.len() {
        let mut hit = false;
        let mut wake = false;
        if let Some(t) = s.tasks[i].as_mut() {
            if t.mbox == mbox {
                if t.reply.is_some() {
                    log::puts("sched: reply slot taken\n");
                    return false;
                }
                t.reply = Some(m);
                WAKE_SEQ.fetch_add(1, Ordering::SeqCst);
                wake = t.state == BLOCKED;
                hit = true;
            }
        }
        if hit {
            if wake {
                let id = (i + 1) as u64;
                s.get(id).state = READY;
                s.push(id);
            }
            return true;
        }
    }
    log::puts("sched: reply no task\n");
    false
}

fn switch_to(s: &mut Scheduler, nid: u64) -> u64 {
    let next = {
        let t = s.get(nid);
        t.state = RUNNING;
        t.ctx
    };
    let root = s.get(nid).root;
    cpu::set_cur(nid);
    let kstack = s.get(nid).kstack;
    mm::load_root(root);
    cpu::enter_task(kstack);
    let sysc = s.get(nid).sysc;
    next | (sysc as u64)
}

pub fn mark_syscall(on: bool) {
    let mut s = SCHED.lock();
    let cur = cpu::cur_id();
    s.get(cur).sysc = on;
}

pub fn set_sysnum(num: u64) {
    let mut s = SCHED.lock();
    let cur = cpu::cur_id();
    s.get(cur).sysnum = num;
}

fn pick_next(s: &mut Scheduler, frame: *mut u64, mbox: u64) -> u64 {
    let cur = cpu::cur_id();
    let idx = cpu::cur_idx() as usize;
    if cur == 0 {
        match s.pop() {
            Some(id) => {
                note_run();
                return switch_to(s, id);
            }
            None => {
                let bit = 1u64 << idx;
                if CPU_EMPTY.fetch_or(bit, Ordering::AcqRel) & bit == 0 {
                    let mut msg: [u8; 32] = [0; 32];
                    let mut mp = 0usize;
                    for ch in b"sched: cpu " {
                        msg[mp] = *ch;
                        mp += 1;
                    }
                    mp += put_dec_buf(idx as u64, &mut msg[mp..]);
                    for ch in b" empty\n" {
                        msg[mp] = *ch;
                        mp += 1;
                    }
                    log::puts(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
                }
                return 0;
            }
        }
    }
    if mbox != 0 {
        let t = s.get(cur);
        t.state = BLOCKED;
        t.ctx = frame as usize as u64;
        let i = (cur - 1) as usize;
        s.wait_mbox[i] = mbox;
    } else {
        let t = s.get(cur);
        t.state = READY;
        t.ctx = frame as usize as u64;
    }
    let Some(nid) = s.pop() else {
        QUANTUM_LEFT[idx].store(QUANTUM, Ordering::Relaxed);
        if mbox != 0 {
            return go_idle(idx);
        }
        let t = s.get(cur);
        t.state = RUNNING;
        return 0;
    };
    if nid == cur {
        QUANTUM_LEFT[idx].store(QUANTUM, Ordering::Relaxed);
        let t = s.get(cur);
        t.state = RUNNING;
        return 0;
    }
    if mbox == 0 {
        s.push(cur);
    }
    QUANTUM_LEFT[idx].store(QUANTUM, Ordering::Relaxed);
    switch_to(s, nid)
}

pub fn yield_handler(frame: *mut u64) -> u64 {
    let idx = cpu::cur_idx() as usize;
    let mbox = BLOCK_REQ[idx].swap(0, Ordering::SeqCst);
    let mut s = SCHED.lock();
    if mbox != 0 && WAKE_SEQ.load(Ordering::SeqCst) != BLOCK_SNAP[idx].load(Ordering::SeqCst) {
        return 0;
    }
    pick_next(&mut s, frame, mbox)
}

pub fn kill_current(frame: *mut u64) -> u64 {
    let next = {
        let mut s = SCHED.lock();
        let cur = cpu::cur_id();
        let t_mbox = s.get(cur).mbox;
        let dead_root = s.get(cur).root;
        let dead_kstack = s.get(cur).kstack;
        {
            let t = s.get(cur);
            t.state = DEAD;
            t.ctx = frame as usize as u64;
        }
        let i = (cur - 1) as usize;
        s.wait_mbox[i] = 0;
        s.tasks[i] = None;
        crate::ipc::destroy(t_mbox);
        crate::mm::free_stack(dead_kstack);
        match s.pop() {
            Some(nid) => {
                QUANTUM_LEFT[cpu::cur_idx() as usize].store(QUANTUM, Ordering::Relaxed);
                let nid_root = s.get(nid).root;
                mm::load_root(nid_root);
                mm::free_user_tree(dead_root);
                switch_to(&mut s, nid)
            }
            None => {
                drop(s);
                log::puts("sched: tasks done\n");
                if dead_root != 0 {
                    crate::mm::window_teardown(dead_root);
                    mm::free_user_tree(dead_root);
                }
                return go_idle(cpu::cur_idx() as usize);
            }
        }
    };
    next
}

static RESPAWN_Q: spin::Mutex<[(u64, u64); 16]> = spin::Mutex::new([(0, 0); 16]);
static RESPAWN_LEN: spin::Mutex<usize> = spin::Mutex::new(0);
static RESTART_COUNT: [core::sync::atomic::AtomicU64; 8] = [const { core::sync::atomic::AtomicU64::new(0) }; 8];

pub fn put_dec_buf(v: u64, buf: &mut [u8]) -> usize {
    let mut u = v;
    let mut i = buf.len();
    if u == 0 {
        i -= 1;
        buf[i] = b'0';
        buf.copy_within(i.., 0);
        return buf.len() - i;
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

pub fn fault_kill(frame: *mut u64, vector: u64) -> ! {
    let queued;
    let mut dead_root: u64 = 0;
    {
        let mut s = SCHED.lock();
        let cur = cpu::cur_id();
        let (mod_idx, caps, t_mbox, root_in, kstack_in) = {
            let i = (cur - 1) as usize;
            match s.tasks[i].as_ref() {
                Some(t) => {
                    let cr2 = x86_64::registers::control::Cr2::read().map(|a| a.as_u64()).unwrap_or(0);
                    let mut msg: [u8; 128] = [0; 128];
                    let mut mp = 0usize;
                    for ch in b"supervisor: task " {
                        msg[mp] = *ch;
                        mp += 1;
                    }
                    mp += put_dec_buf(cur, &mut msg[mp..]);
                    for ch in b" died on vec " {
                        msg[mp] = *ch;
                        mp += 1;
                    }
                    mp += put_dec_buf(vector, &mut msg[mp..]);
                    for ch in b" cr2=" {
                        msg[mp] = *ch;
                        mp += 1;
                    }
                    mp += put_dec_buf(cr2, &mut msg[mp..]);
                    for ch in b" cr3=0x" {
                        msg[mp] = *ch;
                        mp += 1;
                    }
                    let cur_cr3 = x86_64::registers::control::Cr3::read().0.start_address().as_u64();
                    let mut hp = 16usize;
                    while hp > 0 {
                        hp -= 1;
                        msg[mp] = b"0123456789abcdef"[((cur_cr3 >> (hp * 4)) & 0xf) as usize];
                        mp += 1;
                    }
                    msg[mp] = b'\n';
                    mp += 1;
                    msg[mp] = b'\n';
                    mp += 1;
                    log::puts(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
                    (t.mod_idx, t.caps, t.mbox, t.root, t.kstack)
                }
                None => (NO_MOD, 0, 0, 0, 0),
            }
        };
        let i = (cur - 1) as usize;
        s.wait_mbox[i] = 0;
        crate::ipc::destroy(t_mbox);
        s.tasks[i] = None;
        if kstack_in != 0 {
            crate::mm::free_stack(kstack_in);
        }
        queued = (mod_idx, caps);
        dead_root = root_in;
    }
    if queued.0 != NO_MOD && (queued.0 as usize) < 8 {
        let c = RESTART_COUNT[queued.0 as usize].fetch_add(1, Ordering::Relaxed);
        if c >= 3 {
            let mut msg: [u8; 40] = [0; 40];
            let mut mp = 0usize;
            for ch in b"crash task gave up (mod " {
                msg[mp] = *ch;
                mp += 1;
            }
            mp += put_dec_buf(queued.0, &mut msg[mp..]);
            msg[mp] = b')';
            mp += 1;
            for ch in b"\n" {
                msg[mp] = *ch;
                mp += 1;
            }
            log::puts(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
        } else {
            let mut n = RESPAWN_LEN.lock();
            if *n < 16 {
                RESPAWN_Q.lock()[*n] = queued;
                *n += 1;
            }
        }
    }
    let next = {
        let mut s = SCHED.lock();
        match s.pop() {
            Some(nid) => {
                QUANTUM_LEFT[cpu::cur_idx() as usize].store(QUANTUM, Ordering::Relaxed);
                let nid_root = s.get(nid).root;
                mm::load_root(nid_root);
                if dead_root != 0 {
                    crate::mm::window_teardown(dead_root);
                    mm::free_user_tree(dead_root);
                }
                switch_to(&mut s, nid)
            }
            None => {
                drop(s);
                log::puts("supervisor: no tasks\n");
                let ctx = go_idle(cpu::cur_idx() as usize);
                unsafe { enter_first(ctx & !1) };
            }
        }
    };
    unsafe { enter_first(next & !1) }
}

pub fn try_respawn() {
    loop {
        let item = {
            let mut q = RESPAWN_LEN.lock();
            if *q == 0 {
                return;
            }
            *q -= 1;
            RESPAWN_Q.lock()[*q]
        };
        let (mod_idx, caps) = item;
        if mod_idx == NO_MOD {
            continue;
        }
        let mut msg: [u8; 40] = [0; 40];
        let mut mp = 0usize;
        for ch in b"supervisor: restart mod " {
            msg[mp] = *ch;
            mp += 1;
        }
        mp += put_dec_buf(mod_idx, &mut msg[mp..]);
        msg[mp] = b'\n';
        mp += 1;
        log::puts(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
        crate::elf::spawn_image(mod_idx, caps);
    }
}

pub fn tick(frame: *mut u64) -> u64 {
    let idx = cpu::cur_idx() as usize;
    let bit = 1u64 << idx;
    if CPU_TICKED.fetch_or(bit, Ordering::AcqRel) & bit == 0 {
        let mut msg: [u8; 32] = [0; 32];
        let mut mp = 0usize;
        for ch in b"sched: tick cpu " {
            msg[mp] = *ch;
            mp += 1;
        }
        mp += put_dec_buf(idx as u64, &mut msg[mp..]);
        msg[mp] = b'\n';
        mp += 1;
        log::puts(unsafe { core::str::from_utf8_unchecked(&msg[..mp]) });
    }
    let prev = QUANTUM_LEFT[idx].fetch_sub(1, Ordering::Relaxed);
    if prev > 1 {
        return 0;
    }
    let mut s = match SCHED.try_lock() {
        Some(g) => g,
        None => {
            QUANTUM_LEFT[idx].store(QUANTUM, Ordering::Relaxed);
            return 0;
        }
    };
    pick_next(&mut s, frame, 0)
}



