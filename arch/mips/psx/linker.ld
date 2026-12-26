ENTRY(_start)

SECTIONS
{
    . = 0x80010000;

    .text.init : { *(.text.init) }

    .text : { *(.text .text.*) }

    .rodata : { *(.rodata .rodata.*) }

    .data : { *(.data .data.*) }

    .sdata : { *(.sdata .sdata.*) }

    .scommon : { *(.scommon) }

    .bss (NOLOAD) : {
        __bss_start = .;
        *(.bss .bss.*)
        *(.sbss .sbss.*)
        *(COMMON)
        . = ALIGN(16);
        __bss_end = .;
    }

    .stack (NOLOAD) : {
        . = ALIGN(16);
        _stack_bottom = .;
        . += 0x8000;
        _stack_top = .;
    }

    kernel_end = .;

    . = ALIGN(4096);
    _rom_base = .;

    /DISCARD/ : {
        *(.eh_frame)
        *(.eh_frame_hdr)
        *(.comment)
        *(.note .note.*)
        *(.MIPS.abiflags)
        *(.reginfo)
        *(.gnu.attributes)
    }
}
