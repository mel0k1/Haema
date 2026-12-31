.section .limine_requests_start, "a"
.quad 0xf6b8f4b39de7d1ae, 0xfab91a6940fcb9cf, 0x785c6ed015d3e316, 0x181e920a7852b9d9

.section .limine_requests, "aw"
limine.base_revision:
.quad 0xf9562b2d5c95a6c8, 0x6a7b384944536bdc, 6

.align 8
limine.hhdm_request:
.quad 0xc7b1dd30df4c8b88, 0x0a82e883a194f07b, 0x48dcf1cb8ad2b852, 0x63984e959a98244b
.quad 0, 0

.align 8
limine.memmap_request:
.quad 0xc7b1dd30df4c8b88, 0x0a82e883a194f07b, 0x67cf3d9d378a806f, 0xe304acdfc50c3c62
.quad 0, 0

.align 8
limine.fb_request:
.quad 0xc7b1dd30df4c8b88, 0x0a82e883a194f07b, 0x9d5827dcd881dd75, 0xa3148604f6fab11b
.quad 0, 0

.align 8
limine.kaddr_request:
.quad 0xc7b1dd30df4c8b88, 0x0a82e883a194f07b, 0x71ba76863cc55f63, 0xb2644a48c516a487
.quad 0, 0

.align 8
limine.kfile_request:
.quad 0xc7b1dd30df4c8b88, 0x0a82e883a194f07b, 0xad97e90e83f1ed67, 0x31eb5d1c5ff23b69
.quad 0, 0

.align 8
limine.stack_request:
.quad 0xc7b1dd30df4c8b88, 0x0a82e883a194f07b, 0x224ef0460a8e8926, 0xe1cb0fc25f46ea3d
.quad 0, 0, 65536

.align 8
limine.smp_request:
.quad 0xc7b1dd30df4c8b88, 0x0a82e883a194f07b, 0x95a67b819a1b857e, 0xa0b61b723b6a73e0
.quad 0, 0

.align 8
limine.module_request:
.quad 0xc7b1dd30df4c8b88, 0x0a82e883a194f07b, 0x3e7e279702be32af, 0xca1c4f3bd1280cee
.quad 0, 0

.section .limine_requests_end, "a"
.quad 0xadc0e0531bb10d03, 0x9572709f31764c62
