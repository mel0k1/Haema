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

.section .text.arch.ltr, "ax"
.global arch.ltr
arch.ltr:
        ltr %di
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
        pushq $\n
        jmp arch.fault_plain
.endm

.macro isr_err_stub n
        .section .text.arch.isr_\n, "ax"
arch.isr_\n:
        pushq $\n
        jmp arch.fault_err
.endm

.macro user_seg
        movq 136(%rsp), %rax
        testb $3, %al
        jz 8f
        movw $0x33, %ax
        movw %ax, %ds
        movw %ax, %es
8:
.endm

.macro user_fix
        movq 136(%rsp), %rax
        testb $3, %al
        jz 8f
        movw $0x33, %ax
        movw %ax, %ds
        movw %ax, %es
8:
.endm

.macro irq_stub n
        .section .text.arch.isr_\n, "ax"
arch.isr_\n:
        pushq $\n
        pushq %rax
        pushq %rbx
        pushq %rcx
        pushq %rdx
        pushq %rsi
        pushq %rdi
        pushq %rbp
        pushq %r8
        pushq %r9
        pushq %r10
        pushq %r11
        pushq %r12
        pushq %r13
        pushq %r14
        pushq %r15
        subq $8, %rsp
        movq %rsp, %rdi
        call haema_irq
        testq %rax, %rax
        jz 1f
6:
        andq $-16, %rax
        movq %rax, %rsp
        addq $8, %rsp
        user_seg
        popq %r15
        popq %r14
        popq %r13
        popq %r12
        popq %r11
        popq %r10
        popq %r9
        popq %r8
        popq %rbp
        popq %rdi
        popq %rsi
        popq %rdx
        popq %rcx
        popq %rbx
        popq %rax
        addq $8, %rsp
        iretq
1:
        addq $8, %rsp
        user_fix
        popq %r15
        popq %r14
        popq %r13
        popq %r12
        popq %r11
        popq %r10
        popq %r9
        popq %r8
        popq %rbp
        popq %rdi
        popq %rsi
        popq %rdx
        popq %rcx
        popq %rbx
        popq %rax
        addq $8, %rsp
        iretq
.endm

isr_stub 0
isr_stub 1
isr_stub 2
isr_stub 3
isr_stub 4
isr_stub 5
isr_stub 6
isr_stub 7
isr_err_stub 8
isr_stub 9
isr_err_stub 10
isr_err_stub 11
isr_err_stub 12
isr_err_stub 13
isr_err_stub 14
isr_stub 15
isr_stub 16
isr_err_stub 17
isr_stub 18
isr_stub 19
isr_stub 20
isr_err_stub 21
isr_stub 22
isr_stub 23
isr_stub 24
isr_stub 25
isr_stub 26
isr_stub 27
isr_stub 28
isr_err_stub 29
isr_err_stub 30
isr_stub 31
irq_stub 48
irq_stub 49
irq_stub 50
irq_stub 51
irq_stub 52
irq_stub 53
irq_stub 54
irq_stub 55
irq_stub 56
irq_stub 57
irq_stub 58
irq_stub 59
irq_stub 60
irq_stub 61
irq_stub 62
irq_stub 63
irq_stub 64
irq_stub 32
irq_stub 33
irq_stub 34
irq_stub 35
irq_stub 36
irq_stub 37
irq_stub 38
irq_stub 39
irq_stub 40
irq_stub 41
irq_stub 42
irq_stub 43
irq_stub 44
irq_stub 45
irq_stub 46
irq_stub 47

.section .text.arch.fault_plain, "ax"
.global arch.fault_plain
arch.fault_plain:
        testb $3, 16(%rsp)
        jz 1f
        movq %rsp, %rdi
        call haema_pfault
        addq $8, %rsp
        iretq
1:
        movq (%rsp), %rdi
        movq 8(%rsp), %rdx
        xorl %esi, %esi
        xorl %ecx, %ecx
        cmpq $14, %rdi
        jne 2f
        movq %cr2, %rsi
2:
        call arch.fault

.section .text.arch.fault_err, "ax"
.global arch.fault_err
arch.fault_err:
        testb $3, 24(%rsp)
        jz 1f
        movq %rsp, %rdi
        call haema_pfault
        addq $16, %rsp
        iretq
1:
        movq (%rsp), %rdi
        movq 8(%rsp), %rcx
        movq 16(%rsp), %rdx
        xorl %esi, %esi
        cmpq $14, %rdi
        jne 2f
        movq %cr2, %rsi
2:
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
        .quad arch.isr_32
        .quad arch.isr_33
        .quad arch.isr_34
        .quad arch.isr_35
        .quad arch.isr_36
        .quad arch.isr_37
        .quad arch.isr_38
        .quad arch.isr_39
        .quad arch.isr_40
        .quad arch.isr_41
        .quad arch.isr_42
        .quad arch.isr_43
        .quad arch.isr_44
        .quad arch.isr_45
        .quad arch.isr_46
        .quad arch.isr_47
        .quad arch.isr_48
        .quad arch.isr_49
        .quad arch.isr_50
        .quad arch.isr_51
        .quad arch.isr_52
        .quad arch.isr_53
        .quad arch.isr_54
        .quad arch.isr_55
        .quad arch.isr_56
        .quad arch.isr_57
        .quad arch.isr_58
        .quad arch.isr_59
        .quad arch.isr_60
        .quad arch.isr_61
        .quad arch.isr_62
        .quad arch.isr_63
        .quad arch.isr_64
