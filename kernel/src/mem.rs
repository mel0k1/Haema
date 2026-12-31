use core::ffi::c_void;

use crate::log;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dest: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    let d = dest as u64;
    let mut n2 = n;
    if d >= 0x4000_0000 && d < 0x6800_0000 {
        log::puts_raw("ucopy t=");
        log::dec_raw(crate::sched::current_id());
        log::puts_raw(" s=");
        log::dec_raw(crate::sched::current_sysnum());
        log::puts_raw(" d=0x");
        log::hex_raw(d);
        log::puts_raw(" n=");
        log::dec_raw(n as u64);
        log::rawc(b'\n');
        if d < 0x6001_0000 && d + (n as u64) > 0x6001_0000 {
            n2 = (0x6001_0000 - d) as usize;
            log::puts_raw("uclip n=");
            log::dec_raw(n2 as u64);
            log::rawc(b'\n');
        }
    }
    unsafe {
        core::arch::asm!(
            "rep movsb",
            in("rdi") dest as usize,
            in("rsi") src as usize,
            in("rcx") n2,
            lateout("rdi") _,
            lateout("rsi") _,
            lateout("rcx") _,
        );
    }
    dest
}

#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove(dest: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    
    core::arch::naked_asm!(
        "mov rax, rdi",
        "mov rcx, rdx",
        "test rcx, rcx",
        "jz 3f",
        "cmp rdi, rsi",
        "jb 2f",
        "lea rdi, [rdi + rcx - 1]",
        "lea rsi, [rsi + rcx - 1]",
        "std",
        "rep movsb",
        "cld",
        "ret",
        "2:",
        "rep movsb",
        "3:",
        "ret",
    );
}

#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dest: *mut c_void, val: i32, n: usize) -> *mut c_void {
    core::arch::naked_asm!(
        "mov rax, rdi",
        "mov rcx, rdx",
        "mov eax, esi",
        "rep stosb",
        "ret",
    );
}

#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    core::arch::naked_asm!(
        "mov rcx, rdx",
        "repe cmpsb",
        "jecxz 2f",
        "movzx eax, byte ptr [rdi - 1]",
        "movzx edx, byte ptr [rsi - 1]",
        "sub eax, edx",
        "ret",
        "2:",
        "xor eax, eax",
        "ret",
    );
}

#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    core::arch::naked_asm!("jmp memcmp");
}
