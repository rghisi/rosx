.section .text.init
.globl _start
_start:
    /* QEMU virt enters here on every hart with a0 = hartid, a1 = FDT pointer;
       only hart 0 continues (riscv-single-hart-no-smp), the rest park. */
    li t0, 0
    bne a0, t0, park

    la sp, _stack_top
    andi sp, sp, -16

    la t0, __bss_start
    la t1, __bss_end
1:  bgeu t0, t1, 2f
    sd zero, 0(t0)
    addi t0, t0, 8
    j 1b
2:
    /* trap_vector carries the .balign 4 that keeps stvec[1:0] = 0b00
       (direct mode); a 2-byte-aligned target lands in reserved mode and
       re-enters forever (M0 spike lesson). */
    la t0, trap_vector
    csrw stvec, t0

    call kernel_main

park:
    wfi
    j park
