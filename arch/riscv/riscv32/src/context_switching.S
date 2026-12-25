.globl swap_context

/* a0 = where to store the old sp (null: first switch, store nothing),
   a1 = the sp to load. The frame is 15 slots: ra, s0-s11, a0, a1;
   a0 carries the resume return value and the first dispatch's param1,
   a1 the param2. SIE is cleared on the way in, like the x86 pair's cli. */
swap_context:
    li t1, 0x2
    csrc sstatus, t1
    beqz a0, 2f
    addi sp, sp, -60
    sw ra, 0(sp)
    sw s0, 4(sp)
    sw s1, 8(sp)
    sw s2, 12(sp)
    sw s3, 16(sp)
    sw s4, 20(sp)
    sw s5, 24(sp)
    sw s6, 28(sp)
    sw s7, 32(sp)
    sw s8, 36(sp)
    sw s9, 40(sp)
    sw s10, 44(sp)
    sw s11, 48(sp)
    sw a0, 52(sp)
    sw a1, 56(sp)
    sw sp, 0(a0)
2:
    mv sp, a1
    lw a1, 56(sp)
    lw a0, 52(sp)
    lw s11, 48(sp)
    lw s10, 44(sp)
    lw s9, 40(sp)
    lw s8, 36(sp)
    lw s7, 32(sp)
    lw s6, 28(sp)
    lw s5, 24(sp)
    lw s4, 20(sp)
    lw s3, 16(sp)
    lw s2, 12(sp)
    lw s1, 8(sp)
    lw s0, 4(sp)
    lw ra, 0(sp)
    addi sp, sp, 60
    ret
