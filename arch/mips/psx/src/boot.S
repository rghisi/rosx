.section .text.init
.globl _start
_start:
    /* $gp for small-data access, $sp for the stack, then clear .bss.
       Delay slots are written out: the delay filler is off. */
    la $gp, _gp
    la $sp, _stack_top
    la $t0, __bss_start
    la $t1, __bss_end
1:
    sltu $t2, $t0, $t1
    beq $t2, $zero, 2f
    nop
    sw $zero, 0($t0)
    addiu $t0, $t0, 4
    j 1b
    nop
2:
    jal kernel_main
    nop
3:
    j 3b
    nop
