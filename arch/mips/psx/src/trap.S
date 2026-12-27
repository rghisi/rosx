/* Exception machinery for the psx port, against PCSX-Redux b9df8e0d.
 *
 * The frame is 37 words on the interrupted task's own stack: the 32 GPR
 * slots (numbered, $0 never written), then HI, LO, Cause, EPC, Status.
 * The frame rides the stack because a context switch inside exc_dispatch
 * lets another task take its own exception and overwrite any shared save
 * area.
 *
 * Entry state (set by the hardware): Cause, EPC and BadVAddr loaded;
 * Status bits 0-3 moved up to 2-5 (the pinned emulator shifts the old
 * IE/EXL/ERL/U left by two, so the interrupted context's IE rides in
 * bit 2), IE and EXL cleared; PC = 0x80000080, where exc_install parked
 * a two-word trampoline. The prologue touches only $sp and the saved
 * registers: building the frame base into any other register first would
 * clobber that register's live value before its slot records it.
 *
 * The pinned emulator commits mfhi/mflo/mfc0/lw results one instruction
 * late: the instruction immediately after one of them reads the OLD
 * register value (the classic delay-slot rule, and it bit this port once —
 * a mfc0 whose sw sat in its delay slot stored stale data and the EPC slot
 * came back holding Cause). Every consumer below sits at least three
 * instructions past its producer; ALU pairs (lui/ori/addiu/andi) commit
 * immediately and may stay adjacent, as boot.S and the M0 spikes prove.
 *
 * The epilogue restores HI/LO and every GPR except $0, puts the interrupted
 * context's Status bits back from the frame, then rfe (0x42000010 — this
 * assembler rejects the mnemonic) with a nop delay slot, then jumps to the
 * EPC slot, which exc_dispatch may have advanced. The rfe-before-jump
 * ordering leaves a real-MIPS-I window: a pending interrupt taken between
 * the two overwrites $k1 in the nested epilogue with the address of this
 * very jump, and the outer jump loops onto itself. The fix that closes the
 * window — rfe in the jump's delay slot — hangs the pinned emulator (boot
 * times out), and no other carrier survives the nested epilogue, because
 * that is the same code. The order the emulator proves stays; the window is
 * recorded in docs/todo/mips-psx-real-hardware.md. The Status restore is
 * not optional: Status is per-machine, so a context switch inside
 * exc_dispatch lets the next task's entry overwrite the saved IE, and the
 * resumed task's rfe would hand back the wrong IE — idle once came back
 * with IE=0 and the tick line never fired again. With the restore, the
 * only IF=1 contexts on this port (idle, user code) get IE=1 back and
 * kernel code gets IE=0, matching the one contract every port meets.
 */

    .set FRAME_BYTES, 148
    .set F_HI, 128
    .set F_LO, 132
    .set F_CAUSE, 136
    .set F_EPC, 140
    .set F_STATUS, 144
    .set noat

    .section .text
    .globl exc_trampoline
    .align 2
exc_trampoline:
    j exc_handler
    nop

/* Park the trampoline at 0x80000080 (the BEV=0 general vector) and set
   Status IM2 with IE and EXL clear; IE rises only at Kernel::start. */
    .globl exc_install
    .align 2
exc_install:
    lui $t0, %hi(exc_trampoline)
    ori $t0, $t0, %lo(exc_trampoline)
    lw $t1, 0($t0)
    lw $t2, 4($t0)
    lui $t3, 0x8000
    sw $t1, 0x80($t3)
    sw $t2, 0x84($t3)
    mfc0 $t1, $12
    nop
    nop
    andi $t1, $t1, 0xfffc
    ori $t1, $t1, 0x400
    nop
    mtc0 $t1, $12
    jr $ra
    nop

    .globl exc_handler
    .align 2
exc_handler:
    addiu $sp, $sp, -FRAME_BYTES
    sw $at, 4($sp)
    sw $v0, 8($sp)
    sw $v1, 12($sp)
    sw $a0, 16($sp)
    sw $a1, 20($sp)
    sw $a2, 24($sp)
    sw $a3, 28($sp)
    sw $t0, 32($sp)
    sw $t1, 36($sp)
    sw $t2, 40($sp)
    sw $t3, 44($sp)
    sw $t4, 48($sp)
    sw $t5, 52($sp)
    sw $t6, 56($sp)
    sw $t7, 60($sp)
    sw $s0, 64($sp)
    sw $s1, 68($sp)
    sw $s2, 72($sp)
    sw $s3, 76($sp)
    sw $s4, 80($sp)
    sw $s5, 84($sp)
    sw $s6, 88($sp)
    sw $s7, 92($sp)
    sw $t8, 96($sp)
    sw $t9, 100($sp)
    sw $gp, 112($sp)
    sw $fp, 120($sp)
    sw $ra, 124($sp)
    mfc0 $t0, $12
    nop
    nop
    andi $t0, $t0, 0x3c
    sw $t0, F_STATUS($sp)
    mfhi $t0
    mflo $t1
    mfc0 $t2, $13
    mfc0 $t3, $14
    nop
    sw $t0, F_HI($sp)
    sw $t1, F_LO($sp)
    sw $t2, F_CAUSE($sp)
    sw $t3, F_EPC($sp)
    move $a0, $sp
    jal exc_dispatch
    nop
    lw $t0, F_HI($sp)
    lw $t1, F_LO($sp)
    nop
    mthi $t0
    mtlo $t1
    lw $t0, F_STATUS($sp)
    mfc0 $t1, $12
    nop
    nop
    andi $t1, $t1, 0xffc3
    or $t1, $t1, $t0
    nop
    mtc0 $t1, $12
    nop
    lw $v0, 8($sp)
    lw $v1, 12($sp)
    lw $a0, 16($sp)
    lw $a1, 20($sp)
    lw $a2, 24($sp)
    lw $a3, 28($sp)
    lw $t1, 36($sp)
    lw $t2, 40($sp)
    lw $t3, 44($sp)
    lw $t4, 48($sp)
    lw $t5, 52($sp)
    lw $t6, 56($sp)
    lw $t7, 60($sp)
    lw $s0, 64($sp)
    lw $s1, 68($sp)
    lw $s2, 72($sp)
    lw $s3, 76($sp)
    lw $s4, 80($sp)
    lw $s5, 84($sp)
    lw $s6, 88($sp)
    lw $s7, 92($sp)
    lw $t8, 96($sp)
    lw $t9, 100($sp)
    lw $gp, 112($sp)
    lw $fp, 120($sp)
    lw $ra, 124($sp)
    lw $at, 4($sp)
    lw $t0, 32($sp)
    lw $k1, F_EPC($sp)
    addiu $sp, $sp, FRAME_BYTES
    .word 0x42000010
    nop
    jr $k1
    nop

/* Status register access: the helpers keep the CP0 window out of inline
   asm, where register constraints are not expressible. $a0 in, $v0 out. */
    .globl read_status
    .align 2
read_status:
    mfc0 $v0, $12
    jr $ra
    nop

    .globl write_status
    .align 2
write_status:
    mtc0 $a0, $12
    jr $ra
    nop
