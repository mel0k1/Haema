.section .text.arch.lgdt, "ax"
.global arch.lgdt
arch.lgdt:
        lgdt (%rdi)
        pushq $0x08
        leaq 1f(%rip), %rax
        pushq %rax
        lretq
1:
        movw $0x10, %ax
        movw %ax, %ds
        movw %ax, %es
        movw %ax, %fs
        movw %ax, %gs
        movw %ax, %ss
        ret

.section .text.arch.lidt, "ax"
.global arch.lidt
arch.lidt:
        lidt (%rdi)
        ret

.section .text.arch.out8, "ax"
.global arch.out8
arch.out8:
        movq %rdi, %rdx
        movl %esi, %eax
        outb %al, %dx
        ret

.section .text.arch.in8, "ax"
.global arch.in8
arch.in8:
        xorl %eax, %eax
        movq %rdi, %rdx
        inb %dx, %al
        ret

.section .text.arch.out16, "ax"
.global arch.out16
arch.out16:
        movq %rdi, %rdx
        movl %esi, %eax
        outw %ax, %dx
        ret

.section .text.arch.in16, "ax"
.global arch.in16
arch.in16:
        xorl %eax, %eax
        movq %rdi, %rdx
        inw %dx, %ax
        ret

.section .text.arch.out32, "ax"
.global arch.out32
arch.out32:
        movq %rdi, %rdx
        movl %esi, %eax
        outl %eax, %dx
        ret

.section .text.arch.in32, "ax"
.global arch.in32
arch.in32:
        xorl %eax, %eax
        movq %rdi, %rdx
        inl %dx, %eax
        ret

.section .text.arch.halt, "ax"
.global arch.halt
arch.halt:
        cli
1:
        hlt
        jmp 1b

.macro isr_stub n
        .section .text.arch.isr_\n, "ax"
arch.isr_\n:
        pushq %rsi
        pushq %rdi
        pushq $\n
        jmp arch.idt_common
.endm

isr_stub 0
isr_stub 1
isr_stub 2
isr_stub 3
isr_stub 4
isr_stub 5
isr_stub 6
isr_stub 7
isr_stub 8
isr_stub 9
isr_stub 10
isr_stub 11
isr_stub 12
isr_stub 13
isr_stub 14
isr_stub 15
isr_stub 16
isr_stub 17
isr_stub 18
isr_stub 19
isr_stub 20
isr_stub 21
isr_stub 22
isr_stub 23
isr_stub 24
isr_stub 25
isr_stub 26
isr_stub 27
isr_stub 28
isr_stub 29
isr_stub 30
isr_stub 31

.section .text.arch.idt_common, "ax"
.global arch.idt_common
arch.idt_common:
        movq (%rsp), %rdi
        movq 8(%rsp), %r8
        movq 16(%rsp), %r9
        movq 24(%rsp), %rcx
        movq 32(%rsp), %rdx
        movq 72(%rsp), %r10
        movq 56(%rsp), %rax
        pushq %rax
        pushq %r10
        xorl %esi, %esi
        cmpq $14, %rdi
        jne 1f
        movq %cr2, %rsi
1:
        call arch.fault

.section .rodata.arch.isr_stub_table, "a"
.global arch.isr_stub_table
arch.isr_stub_table:
        .quad arch.isr_0
        .quad arch.isr_1
        .quad arch.isr_2
        .quad arch.isr_3
        .quad arch.isr_4
        .quad arch.isr_5
        .quad arch.isr_6
        .quad arch.isr_7
        .quad arch.isr_8
        .quad arch.isr_9
        .quad arch.isr_10
        .quad arch.isr_11
        .quad arch.isr_12
        .quad arch.isr_13
        .quad arch.isr_14
        .quad arch.isr_15
        .quad arch.isr_16
        .quad arch.isr_17
        .quad arch.isr_18
        .quad arch.isr_19
        .quad arch.isr_20
        .quad arch.isr_21
        .quad arch.isr_22
        .quad arch.isr_23
        .quad arch.isr_24
        .quad arch.isr_25
        .quad arch.isr_26
        .quad arch.isr_27
        .quad arch.isr_28
        .quad arch.isr_29
        .quad arch.isr_30
        .quad arch.isr_31
