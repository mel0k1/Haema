unsafe extern "C" {
    #[link_name = "arch.write"]
    fn serial_write(byte: u8);
}

pub fn putc(b: u8) {
    unsafe { serial_write(b) }
}

pub fn puts(s: &str) {
    for b in s.as_bytes() {
        putc(*b);
    }
}

const HEX: &[u8; 16] = b"0123456789abcdef";

pub fn hex64(v: u64) {
    for i in 0..16 {
        let s = 60 - i * 4;
        putc(HEX[((v >> s) & 0xf) as usize]);
    }
}

pub fn dec64(mut v: u64) {
    if v == 0 {
        putc(b'0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    for b in &buf[i..] {
        putc(*b);
    }
}
