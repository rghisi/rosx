.section .text
.balign 4
.globl trap_vector

/* The stvec target. Every GP register except sp lands in the 128-byte
   frame; sp is frame_ptr + 128 on the Rust side. sepc and sstatus.SPP ride
   in the frame's last two slots: a context switch inside trap_dispatch lets
   another hart-wide trap or sret overwrite those per-hart CSRs, so the exit
   restores both before sret. The exit sets sstatus.SPIE unconditionally:
   IF = 0 from entry, IF = 1 only at return. */
trap_vector:
    addi sp, sp, -128
    sw s0, 0(sp)
    sw ra, 4(sp)
    sw gp, 8(sp)
    sw tp, 12(sp)
    sw t0, 16(sp)
    sw t1, 20(sp)
    sw t2, 24(sp)
    sw s1, 28(sp)
    sw a0, 32(sp)
    sw a1, 36(sp)
    sw a2, 40(sp)
    sw a3, 44(sp)
    sw a4, 48(sp)
    sw a5, 52(sp)
    sw a6, 56(sp)
    sw a7, 60(sp)
    sw s2, 64(sp)
    sw s3, 68(sp)
    sw s4, 72(sp)
    sw s5, 76(sp)
    sw s6, 80(sp)
    sw s7, 84(sp)
    sw s8, 88(sp)
    sw s9, 92(sp)
    sw s10, 96(sp)
    sw s11, 100(sp)
    sw t3, 104(sp)
    sw t4, 108(sp)
    sw t5, 112(sp)
    sw t6, 116(sp)
    csrr t0, sepc
    sw t0, 124(sp)
    csrr t0, sstatus
    srli t0, t0, 8
    andi t0, t0, 1
    sw t0, 120(sp)
    mv a0, sp
    call trap_dispatch
    li t1, 0x20
    csrs sstatus, t1
    lw t0, 124(sp)
    csrw sepc, t0
    lw t0, 120(sp)
    slli t0, t0, 8
    csrr t1, sstatus
    andi t1, t1, -0x101
    or t1, t1, t0
    csrw sstatus, t1
    lw s0, 0(sp)
    lw ra, 4(sp)
    lw gp, 8(sp)
    lw tp, 12(sp)
    lw t0, 16(sp)
    lw t1, 20(sp)
    lw t2, 24(sp)
    lw s1, 28(sp)
    lw a0, 32(sp)
    lw a1, 36(sp)
    lw a2, 40(sp)
    lw a3, 44(sp)
    lw a4, 48(sp)
    lw a5, 52(sp)
    lw a6, 56(sp)
    lw a7, 60(sp)
    lw s2, 64(sp)
    lw s3, 68(sp)
    lw s4, 72(sp)
    lw s5, 76(sp)
    lw s6, 80(sp)
    lw s7, 84(sp)
    lw s8, 88(sp)
    lw s9, 92(sp)
    lw s10, 96(sp)
    lw s11, 100(sp)
    lw t3, 104(sp)
    lw t4, 108(sp)
    lw t5, 112(sp)
    lw t6, 116(sp)
    addi sp, sp, 128
    sret
