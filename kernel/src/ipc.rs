use alloc::vec::Vec;
use crate::sched;

pub const WORDS: usize = 5;

#[derive(Clone, Copy)]
pub struct Message {
    pub words: [u64; WORDS],
}

const CAP: usize = 128;
pub const REPLY_TAG: u64 = 1 << 63;

pub struct Mailbox {
    ring: [Option<Message>; CAP],
    head: usize,
    tail: usize,
}

impl Mailbox {
    const EMPTY: Mailbox = Mailbox {
        ring: [const { None }; CAP],
        head: 0,
        tail: 0,
    };

    fn push(&mut self, m: Message) -> bool {
        let next = (self.tail + 1) % CAP;
        if next == self.head {
            return false;
        }
        self.ring[self.tail] = Some(m);
        self.tail = next;
        true
    }

    fn pop(&mut self) -> Option<Message> {
        if self.head == self.tail {
            return None;
        }
        let m = self.ring[self.head].take();
        self.head = (self.head + 1) % CAP;
        m
    }
}

pub struct Ipc {
    boxes: Vec<Mailbox>,
    used: Vec<bool>,
    epoch: Vec<u32>,
}

static IPC: spin::Mutex<Ipc> = spin::Mutex::new(Ipc {
    boxes: Vec::new(),
    used: Vec::new(),
    epoch: Vec::new(),
});

fn handle_of(k: usize, epoch: u32) -> u64 {
    ((epoch as u64) << 32) | ((k + 1) as u64)
}

fn decode(id: u64) -> Option<usize> {
    let raw = (id & 0xFFFF_FFFF) as usize;
    if raw == 0 {
        return None;
    }
    Some(raw - 1)
}

fn open_slot(ipc: &Ipc, id: u64, k: usize) -> bool {
    ipc.used[k] && ipc.epoch[k] == (id >> 32) as u32
}

pub fn create() -> u64 {
    let mut ipc = IPC.lock();
    for k in 0..ipc.used.len() {
        if !ipc.used[k] {
            ipc.used[k] = true;
            ipc.boxes[k].head = 0;
            ipc.boxes[k].tail = 0;
            return handle_of(k, ipc.epoch[k]);
        }
    }
    ipc.boxes.push(Mailbox::EMPTY);
    ipc.used.push(true);
    ipc.epoch.push(0);
    handle_of(ipc.used.len() - 1, 0)
}

pub fn destroy(id: u64) {
    let Some(k) = decode(id) else {
        return;
    };
    let mut ipc = IPC.lock();
    if !open_slot(&ipc, id, k) {
        return;
    }
    ipc.used[k] = false;
    ipc.epoch[k] = ipc.epoch[k].wrapping_add(1);
    ipc.boxes[k].head = 0;
    ipc.boxes[k].tail = 0;
}

pub fn send(id: u64, msg: Message) -> bool {
    if id & REPLY_TAG != 0 {
        return sched::deliver_reply(id & !REPLY_TAG, msg);
    }
    let Some(k) = decode(id) else {
        return false;
    };
    let mut ipc = IPC.lock();
    if !open_slot(&ipc, id, k) {
        return false;
    }
    if !ipc.boxes[k].push(msg) {
        return false;
    }
    drop(ipc);
    sched::note_wake();
    sched::wake_mailbox(id);
    true
}

pub fn try_recv(id: u64) -> Option<Message> {
    let Some(k) = decode(id) else {
        return None;
    };
    let mut ipc = IPC.lock();
    if !open_slot(&ipc, id, k) {
        return None;
    }
    ipc.boxes[k].pop()
}

pub fn recv(id: u64) -> Message {
    loop {
        if let Some(m) = try_recv(id) {
            return m;
        }
        sched::block_on_mailbox(id);
    }
}
