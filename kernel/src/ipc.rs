use crate::sched;

pub const WORDS: usize = 5;

#[derive(Clone, Copy)]
pub struct Message {
    pub words: [u64; WORDS],
}

const CAP: usize = 128;
pub const MAX_BOXES: usize = 8;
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
    boxes: [Mailbox; MAX_BOXES],
    used: [bool; MAX_BOXES],
    next: u64,
}

static IPC: spin::Mutex<Ipc> = spin::Mutex::new(Ipc {
    boxes: [Mailbox::EMPTY; MAX_BOXES],
    used: [false; MAX_BOXES],
    next: 1,
});

pub fn create() -> u64 {
    let mut ipc = IPC.lock();
    for k in 0..MAX_BOXES {
        if !ipc.used[k] {
            ipc.used[k] = true;
            ipc.boxes[k].head = 0;
            ipc.boxes[k].tail = 0;
            return (k + 1) as u64;
        }
    }
    let id = ipc.next;
    if (id as usize) > MAX_BOXES {
        return 0;
    }
    ipc.next += 1;
    let i = (id - 1) as usize;
    ipc.used[i] = true;
    ipc.boxes[i].head = 0;
    ipc.boxes[i].tail = 0;
    id
}

pub fn destroy(id: u64) {
    if id == 0 {
        return;
    }
    let mut ipc = IPC.lock();
    let i = (id - 1) as usize;
    if i < MAX_BOXES {
        ipc.used[i] = false;
        ipc.boxes[i].head = 0;
        ipc.boxes[i].tail = 0;
    }
}

pub fn send(id: u64, msg: Message) -> bool {
    if id & REPLY_TAG != 0 {
        return sched::deliver_reply(id & !REPLY_TAG, msg);
    }
    let mut ipc = IPC.lock();
    let i = (id - 1) as usize;
    if i >= MAX_BOXES || !ipc.used[i] {
        return false;
    }
    if !ipc.boxes[i].push(msg) {
        return false;
    }
    drop(ipc);
    sched::note_wake();
    sched::wake_mailbox(id);
    true
}

pub fn try_recv(id: u64) -> Option<Message> {
    let mut ipc = IPC.lock();
    let i = (id - 1) as usize;
    if i >= MAX_BOXES || !ipc.used[i] {
        return None;
    }
    ipc.boxes[i].pop()
}

pub fn recv(id: u64) -> Message {
    loop {
        if let Some(m) = try_recv(id) {
            return m;
        }
        sched::block_on_mailbox(id);
    }
}
