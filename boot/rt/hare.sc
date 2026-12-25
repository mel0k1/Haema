OUTPUT_FORMAT(elf64-x86-64)

ENTRY(_start)

PHDRS
{
	limine_requests PT_LOAD FLAGS(0x06);
	text PT_LOAD FLAGS(0x05);
	rodata PT_LOAD FLAGS(0x04);
	data PT_LOAD FLAGS(0x06);
}

	INCLUDE kobjs.sc

SECTIONS
{
	. = 0xffffffff80000000;

	.limine_requests : {
		KEEP(*(.limine_requests_start))
		KEEP(*(.limine_requests))
		KEEP(*(.limine_requests_end))
	} :limine_requests

	. = ALIGN(CONSTANT(MAXPAGESIZE));

	.text : {
		*(.text .text.*)
	} :text

	. = ALIGN(CONSTANT(MAXPAGESIZE));

	.rodata : {
		*(.rodata .rodata.*)
	} :rodata

	.note.gnu.build-id : {
		*(.note.gnu.build-id)
	} :rodata

	. = ALIGN(CONSTANT(MAXPAGESIZE));

	.got : {
		*(.got)
	} :data

	.got.plt : {
		*(.got.plt)
	} :data

	.data : {
		*(.data .data.*)
		__init_array_start = .;
		KEEP(*(.init_array))
		__init_array_end = .;
		__fini_array_start = .;
		KEEP(*(.fini_array))
		__fini_array_end = .;
	} :data

	.bss : {
		*(.bss .bss.*)
		*(COMMON)
	} :data

	/DISCARD/ : {
		*(.eh_frame*)
		*(.note .note.*)
	}

}
