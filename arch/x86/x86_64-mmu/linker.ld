ENTRY(_start)

SECTIONS
{
    . = 0xFFFF800000100000;
    . = ALIGN(4096);
    text_start = .;

    .text : AT(. - 0xFFFF800000000000) {
        *(.text .text.*)
        *(.ltext .ltext.*)
    }
    text_end = .;

    . = ALIGN(4096);
    rodata_start = .;
    .rodata : AT(. - 0xFFFF800000000000) {
        *(.rodata .rodata.*)
        *(.lrodata .lrodata.*)
    }
    rodata_end = .;

    . = ALIGN(4096);
    .data : AT(. - 0xFFFF800000000000) {
        *(.data .data.*)
        *(.ldata .ldata.*)
    }

    . = ALIGN(4096);
    .got : AT(. - 0xFFFF800000000000) {
        *(.got .got.plt)
    }

    . = ALIGN(4096);
    .bss : AT(. - 0xFFFF800000000000) {
        *(.bss .bss.*)
        *(COMMON)
        *(.lbss .lbss.*)
    }

    . = ALIGN(4096);
    kernel_end = .;
    kernel_phys_end = kernel_end - 0xFFFF800000000000;

    /DISCARD/ : {
        *(.eh_frame)
        *(.eh_frame_hdr)
        *(.comment)
        *(.note .note.*)
        *(.debug .debug.*)
    }
}
