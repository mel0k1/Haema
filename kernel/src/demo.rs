use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::halt;
use crate::ipc::{self, Message};
use crate::irq;
use crate::log;
use crate::sched;

static MBOX: AtomicU64 = AtomicU64::new(0);
static GOT: AtomicU64 = AtomicU64::new(0);
static PREEMPT: AtomicBool = AtomicBool::new(false);
const TOTAL: u64 = 8;

pub fn run() -> ! {
    let mb = ipc::create();
    MBOX.store(mb, Ordering::Relaxed);
    sched::spawn(consumer);
    sched::spawn(producer);
    sched::spawn(spinner);
    log::puts("demo: dispatching tasks\n");
    sched::dispatch();
}

fn spinner() -> ! {
    let start = irq::TICKS.load(Ordering::Relaxed);
    log::puts("spinner wait ");
    log::dec64(start);
    log::putc(b'\n');
    let mut spins: u64 = 0;
    loop {
        let now = irq::TICKS.load(Ordering::Relaxed);
        if now != start {
            PREEMPT.store(true, Ordering::Relaxed);
            log::puts("preempt ok\n");
            loop {
                sched::yield_now();
            }
        }
        spins += 1;
        if spins == 400_000_000 {
            log::puts("spinner alive ticks=");
            log::dec64(now);
            log::putc(b'\n');
            spins = 0;
        }
        core::hint::spin_loop();
    }
}

fn producer() -> ! {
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
            let mut guard = 0u64;
            while !PREEMPT.load(Ordering::Relaxed) && guard < 400_000_000 {
                guard += 1;
                core::hint::spin_loop();
            }
            if PREEMPT.load(Ordering::Relaxed) {
                log::puts("demo complete\n");
            } else {
                log::puts("demo complete without preempt\n");
            }
            halt();
        }
        sched::yield_now();
    }
}
