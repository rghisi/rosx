/* a0 = where to store the old sp (null: first switch, store nothing),
   a1 = the sp to load. The frame is 12 slots: ra, s0-s7, fp, a0, a1;
   a0 carries the resume return value and the first dispatch's param1,
   a1 the param2. IE and EXL are cleared on the way in, like the other
   ports' cli: a task's first dispatch and every resumed task enter with
   IF=0, and EXL clears so a task suspended inside a trap handler leaves
   the machine in the canonical state for whoever runs next.
   The mfc0/andi/mtc0 chain keeps three instructions between the CP0 read
   and its first consumer: the pinned emulator commits mfc0 results one
   instruction late (see trap.S). */

    .set FRAME_BYTES, 48

    .section .text
    .globl swap_context
    .align 2
swap_context:
    mfc0 $t0, $12
    nop
    nop
    andi $t0, $t0, 0xfffc
    nop
    mtc0 $t0, $12
    lui $t0, %hi(LLSC_LINK)
    ori $t0, $t0, %lo(LLSC_LINK)
    addiu $t1, $zero, -1
    sw $t1, 0($t0)
    beqz $a0, 2f
    nop
    addiu $sp, $sp, -FRAME_BYTES
    sw $ra, 0($sp)
    sw $s0, 4($sp)
    sw $s1, 8($sp)
    sw $s2, 12($sp)
    sw $s3, 16($sp)
    sw $s4, 20($sp)
    sw $s5, 24($sp)
    sw $s6, 28($sp)
    sw $s7, 32($sp)
    sw $fp, 36($sp)
    sw $a0, 40($sp)
    sw $a1, 44($sp)
    sw $sp, 0($a0)
2:
    move $sp, $a1
    lw $a1, 44($sp)
    lw $a0, 40($sp)
    lw $fp, 36($sp)
    lw $s7, 32($sp)
    lw $s6, 28($sp)
    lw $s5, 24($sp)
    lw $s4, 20($sp)
    lw $s3, 16($sp)
    lw $s2, 12($sp)
    lw $s1, 8($sp)
    lw $s0, 4($sp)
    lw $ra, 0($sp)
    addiu $sp, $sp, FRAME_BYTES
    nop
    jr $ra
    nop
