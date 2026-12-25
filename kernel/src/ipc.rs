use crate::sched;

pub const WORDS: usize = 4;

#[derive(Clone, Copy)]
pub struct Message {
    pub words: [u64; WORDS],
}

const CAP: usize = 64;
const MAX_BOXES: usize = 8;

pub struct Mailbox {
    ring: [Option<Message>; CAP],
    head: usize,
    tail: usize,
}

impl Mailbox {
    const fn new() -> Mailbox {
        Mailbox {
            ring: [const { None }; CAP],
            head: 0,
            tail: 0,
        }
    }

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
    boxes: [Option<Mailbox>; MAX_BOXES],
    next: u64,
}

static IPC: spin::Mutex<Ipc> = spin::Mutex::new(Ipc {
    boxes: [const { None }; MAX_BOXES],
    next: 1,
});

pub fn create() -> u64 {
    let mut ipc = IPC.lock();
    let id = ipc.next;
    ipc.next += 1;
    let i = (id - 1) as usize;
    ipc.boxes[i] = Some(Mailbox::new());
    id
}

pub fn send(id: u64, msg: Message) -> bool {
    let mut ipc = IPC.lock();
    let i = (id - 1) as usize;
    let Some(b) = ipc.boxes[i].as_mut() else {
        return false;
    };
    if !b.push(msg) {
        return false;
    }
    drop(ipc);
    sched::wake_mailbox(id);
    true
}

pub fn recv(id: u64) -> Message {
    loop {
        {
            let mut ipc = IPC.lock();
            let i = (id - 1) as usize;
            if let Some(b) = ipc.boxes[i].as_mut() {
                if let Some(m) = b.pop() {
                    return m;
                }
            }
        }
        sched::block_on_mailbox(id);
    }
}
