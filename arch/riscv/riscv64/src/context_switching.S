.globl swap_context

/* a0 = where to store the old sp (null: first switch, store nothing),
   a1 = the sp to load. The frame is 15 slots: ra, s0-s11, a0, a1;
   a0 carries the resume return value and the first dispatch's param1,
   a1 the param2. SIE is cleared on the way in, like the x86 pair's cli. */
swap_context:
    li t1, 0x2
    csrc sstatus, t1
    beqz a0, 2f
    addi sp, sp, -120
    sd ra, 0(sp)
    sd s0, 8(sp)
    sd s1, 16(sp)
    sd s2, 24(sp)
    sd s3, 32(sp)
    sd s4, 40(sp)
    sd s5, 48(sp)
    sd s6, 56(sp)
    sd s7, 64(sp)
    sd s8, 72(sp)
    sd s9, 80(sp)
    sd s10, 88(sp)
    sd s11, 96(sp)
    sd a0, 104(sp)
    sd a1, 112(sp)
    sd sp, 0(a0)
2:
    mv sp, a1
    ld a1, 112(sp)
    ld a0, 104(sp)
    ld s11, 96(sp)
    ld s10, 88(sp)
    ld s9, 80(sp)
    ld s8, 72(sp)
    ld s7, 64(sp)
    ld s6, 56(sp)
    ld s5, 48(sp)
    ld s4, 40(sp)
    ld s3, 32(sp)
    ld s2, 24(sp)
    ld s1, 16(sp)
    ld s0, 8(sp)
    ld ra, 0(sp)
    addi sp, sp, 120
    ret
