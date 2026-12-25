use core::sync::atomic::{AtomicU64, Ordering};

use crate::halt;
use crate::ipc::{self, Message};
use crate::log;
use crate::sched;

static MBOX: AtomicU64 = AtomicU64::new(0);
static GOT: AtomicU64 = AtomicU64::new(0);
const TOTAL: u64 = 8;

pub fn run() -> ! {
    let mb = ipc::create();
    MBOX.store(mb, Ordering::Relaxed);
    sched::spawn(consumer);
    sched::spawn(producer);
    log::puts("demo: dispatching tasks\n");
    sched::dispatch();
}

fn producer() -> ! {
    log::puts("producer online\n");
    let mb = MBOX.load(Ordering::Relaxed);
    let mut i = 0u64;
    while i < TOTAL {
        let msg = Message {
            words: [i, i * i, 0, 0],
        };
        while !ipc::send(mb, msg) {
            sched::yield_now();
        }
        log::puts("producer sent ");
        log::dec64(i);
        log::putc(b'\n');
        i += 1;
        sched::yield_now();
    }
    log::puts("producer done\n");
    loop {
        sched::yield_now();
    }
}

fn consumer() -> ! {
    log::puts("consumer online\n");
    let mb = MBOX.load(Ordering::Relaxed);
    loop {
        let m = ipc::recv(mb);
        let n = GOT.fetch_add(1, Ordering::Relaxed) + 1;
        log::puts("consumer got ");
        log::dec64(m.words[0]);
        log::puts(" sq=");
        log::dec64(m.words[1]);
        log::putc(b'\n');
        if n == TOTAL {
            log::puts("demo complete\n");
            halt();
        }
        sched::yield_now();
    }
}
