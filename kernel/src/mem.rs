use core::ffi::c_void;

#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dest: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    core::arch::naked_asm!(
        "mov rax, rdi",
        "mov rcx, rdx",
        "rep movsb",
        "ret",
    );
}

#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove(dest: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    // Overlap-safe: copy backwards when dest > src, forwards otherwise.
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
