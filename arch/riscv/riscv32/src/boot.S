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
    sw zero, 0(t0)
    addi t0, t0, 4
    j 1b
2:
    /* M1 has no trap handler yet: a trap parks the hart instead of running
       on a corrupt state (M2 replaces this with trap.S). */
    la t0, trap_park
    csrw stvec, t0

    call kernel_main

park:
    wfi
    j park

    /* stvec[1:0] must be 0b00 (direct mode); a 2-byte-aligned handler would
       land in reserved mode and re-enter forever (M0 spike lesson). */
    .align 2
trap_park:
    wfi
    j trap_park
