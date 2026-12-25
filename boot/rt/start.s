.text
.global _start
.global rt.halt
_start:
	xor %rbp, %rbp
	andq $-16, %rsp
	call rt.start_hare

rt.halt:
	cli
1:
	hlt
	jmp 1b
