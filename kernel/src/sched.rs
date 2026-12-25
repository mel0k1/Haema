use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;

use crate::halt;
use crate::log;
use crate::mm;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    Running,
    Blocked,
}

pub struct Task {
    pub state: State,
    pub ctx: u64,
}

const STACK_PAGES: u64 = 16;

pub struct Scheduler {
    tasks: BTreeMap<u64, Task>,
    queue: VecDeque<u64>,
    waiting: BTreeMap<u64, VecDeque<u64>>,
    current: Option<u64>,
    next_id: u64,
}

static SCHED: spin::Mutex<Scheduler> = spin::Mutex::new(Scheduler {
    tasks: BTreeMap::new(),
    queue: VecDeque::new(),
    waiting: BTreeMap::new(),
    current: None,
    next_id: 1,
});

pub fn spawn(entry: fn() -> !) -> u64 {
    let mut s = SCHED.lock();
    let id = s.next_id;
    s.next_id += 1;
    let stack = mm::alloc_stack(STACK_PAGES);
    let top = stack + STACK_PAGES * 4096;
    let ctx = unsafe { build_stack(top, entry) };
    s.tasks.insert(
        id,
        Task {
            state: State::Ready,
            ctx,
        },
    );
    s.queue.push_back(id);
    id
}

unsafe fn build_stack(top: u64, entry: fn() -> !) -> u64 {
    let mut sp = top;
    let mut put = |v: u64| {
        sp -= 8;
        unsafe { core::ptr::write(sp as *mut u64, v) };
    };
    put(entry as usize as u64);
    put(task_trampoline as unsafe extern "C" fn() as usize as u64);
    put(0);
    put(0);
    put(0);
    put(0);
    put(0);
    put(0);
    sp
}

#[unsafe(naked)]
unsafe extern "C" fn task_trampoline() {
    core::arch::naked_asm!(
        "pop rbx",
        "call rbx",
    );
}

#[unsafe(naked)]
unsafe extern "C" fn switch_to(prev: *mut u64, next: *const u64) {
    core::arch::naked_asm!(
        "push rbp",
        "push rbx",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "mov [rdi], rsp",
        "mov rsp, [rsi]",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbx",
        "pop rbp",
        "ret",
    );
}

#[unsafe(naked)]
unsafe extern "C" fn enter_task(ctx: *const u64) -> ! {
    core::arch::naked_asm!(
        "mov rsp, [rdi]",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbx",
        "pop rbp",
        "ret",
    );
}

pub fn dispatch() -> ! {
    let next = {
        let mut s = SCHED.lock();
        let Some(id) = s.queue.pop_front() else {
            log::puts("sched: nothing to dispatch\n");
            halt();
        };
        s.tasks.get_mut(&id).unwrap().state = State::Running;
        s.current = Some(id);
        s.tasks.get(&id).unwrap().ctx
    };
    log::puts("sched: dispatch ctx ");
    log::hex64(next);
    log::putc(b'\n');
    unsafe { enter_task(next as *const u64) }
}

pub fn yield_now() {
    let (prev, next) = {
        let mut s = SCHED.lock();
        let cur = s.current.take();
        let Some(nid) = s.queue.pop_front() else {
            if let Some(cid) = cur {
                s.current = Some(cid);
            }
            return;
        };
        s.tasks.get_mut(&nid).unwrap().state = State::Running;
        s.current = Some(nid);
        if let Some(cid) = cur {
            s.tasks.get_mut(&cid).unwrap().state = State::Ready;
            s.queue.push_back(cid);
        }
        let nctx = s.tasks.get(&nid).unwrap().ctx;
        let pctx = cur.map(|cid| &mut s.tasks.get_mut(&cid).unwrap().ctx as *mut u64);
        (pctx, nctx)
    };
    match prev {
        Some(p) => unsafe { switch_to(p, next as *const u64) },
        None => unsafe { enter_task(next as *const u64) },
    }
}

pub fn block_on_mailbox(mbox: u64) {
    let (prev, next) = {
        let mut s = SCHED.lock();
        let cur = s.current.take();
        let Some(cid) = cur else {
            log::puts("sched: no current task\n");
            halt();
        };
        s.tasks.get_mut(&cid).unwrap().state = State::Blocked;
        s.waiting.entry(mbox).or_default().push_back(cid);
        let Some(nid) = s.queue.pop_front() else {
            log::puts("sched: all tasks blocked\n");
            halt();
        };
        s.tasks.get_mut(&nid).unwrap().state = State::Running;
        s.current = Some(nid);
        let nctx = s.tasks.get(&nid).unwrap().ctx;
        let pctx = &mut s.tasks.get_mut(&cid).unwrap().ctx as *mut u64;
        (pctx, nctx)
    };
    unsafe { switch_to(prev, next as *const u64) };
}

pub fn wake_mailbox(mbox: u64) {
    let mut s = SCHED.lock();
    let woken: Vec<u64> = match s.waiting.get_mut(&mbox) {
        Some(q) => q.drain(..).collect(),
        None => Vec::new(),
    };
    for id in woken {
        if let Some(t) = s.tasks.get_mut(&id) {
            if t.state == State::Blocked {
                t.state = State::Ready;
                s.queue.push_back(id);
            }
        }
    }
}
