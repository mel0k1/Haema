#![no_std]
#![no_main]

use core::panic::PanicInfo;

use haemalib::{S_KLOG_READ, S_SEND, S_WHOIS, S_YIELD, WIRE_BATCH, WIRE_CHUNK, WIRE_DATA, WIRE_IDLE, klog, pack64, put_dec, sys};

const WHO_JOURNAL: &[u8] = b"kjournal";

#[panic_handler]
fn pd(_i: &PanicInfo) -> ! {
    loop {}
}

#[link_section = ".text.start"]
#[no_mangle]
extern "C" fn _start() -> ! {
    run()
}




fn send_frames(mbox: u64, batch_no: u64, data: &[u8]) {
    let n = ((data.len() + WIRE_CHUNK - 1) / WIRE_CHUNK) as u64;
    let h = [WIRE_BATCH, batch_no, data.len() as u64, n, 0];
    while sys(S_SEND, mbox, h.as_ptr() as u64, 0) < 0 {
        sys(S_YIELD, 0, 0, 0);
    }
    let mut off = 0usize;
    while off < data.len() {
        let f = [
            WIRE_DATA,
            pack64(data, off),
            pack64(data, off + 8),
            pack64(data, off + 16),
            pack64(data, off + 24),
        ];
        while sys(S_SEND, mbox, f.as_ptr() as u64, 0) < 0 {
            sys(S_YIELD, 0, 0, 0);
        }
        off += WIRE_CHUNK;
    }
}

fn run() -> ! {
    klog(b"klogd: ring reader up\n");
    let mut buf = [0u8; 512];
    let mut drained: u64 = 0;
    let mut batches: u64 = 0;
    let mut journaled: u64 = 0;
    let mut was_busy = false;
    let mut idle_reads: u64 = 0;
    let mut mbox: u64 = 0;
    loop {
        if mbox == 0 {
            let w = sys(S_WHOIS, WHO_JOURNAL.as_ptr() as u64, WHO_JOURNAL.len() as u64, 0);
            if w <= 0 {
                sys(S_YIELD, 0, 0, 0);
                continue;
            }
            mbox = w as u64;
            klog(b"klogd: journal mailbox found\n");
        }
        let n = sys(S_KLOG_READ, buf.as_mut_ptr() as u64, 512, 0);
        if n <= 0 {
            
            
            if was_busy {
                idle_reads += 1;
                if idle_reads >= 16 {
                    let h = [WIRE_IDLE, 0, 0, 0, 0];
                    while sys(S_SEND, mbox, h.as_ptr() as u64, 0) < 0 {
                        sys(S_YIELD, 0, 0, 0);
                    }
                    was_busy = false;
                    idle_reads = 0;
                }
            }
            sys(S_YIELD, 0, 0, 0);
            continue;
        }
        idle_reads = 0;
        was_busy = true;
        drained += n as u64;
        batches += 1;
        send_frames(mbox, batches, &buf[..n as usize]);
        
        
        sys(S_YIELD, 0, 0, 0);
        journaled += n as u64;
        if batches % 100 == 1 {
            klog(b"klogd: drained ");
            put_dec(drained);
            klog(b" bytes, journaled ");
            put_dec(journaled);
            klog(b" bytes\n");
        }
    }
}

