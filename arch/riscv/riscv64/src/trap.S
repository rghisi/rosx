.section .text
.balign 4
.globl trap_vector

/* The stvec target. Every GP register except sp lands in the 256-byte
   frame; sp is frame_ptr + 256 on the Rust side. sepc and sstatus.SPP ride
   in the frame's last two slots: a context switch inside trap_dispatch lets
   another hart-wide trap or sret overwrite those per-hart CSRs, so the exit
   restores both before sret. The exit sets sstatus.SPIE unconditionally:
   IF = 0 from entry, IF = 1 only at return. */
trap_vector:
    addi sp, sp, -256
    sd s0, 0(sp)
    sd ra, 8(sp)
    sd gp, 16(sp)
    sd tp, 24(sp)
    sd t0, 32(sp)
    sd t1, 40(sp)
    sd t2, 48(sp)
    sd s1, 56(sp)
    sd a0, 64(sp)
    sd a1, 72(sp)
    sd a2, 80(sp)
    sd a3, 88(sp)
    sd a4, 96(sp)
    sd a5, 104(sp)
    sd a6, 112(sp)
    sd a7, 120(sp)
    sd s2, 128(sp)
    sd s3, 136(sp)
    sd s4, 144(sp)
    sd s5, 152(sp)
    sd s6, 160(sp)
    sd s7, 168(sp)
    sd s8, 176(sp)
    sd s9, 184(sp)
    sd s10, 192(sp)
    sd s11, 200(sp)
    sd t3, 208(sp)
    sd t4, 216(sp)
    sd t5, 224(sp)
    sd t6, 232(sp)
    csrr t0, sepc
    sd t0, 248(sp)
    csrr t0, sstatus
    srli t0, t0, 8
    andi t0, t0, 1
    sd t0, 240(sp)
    mv a0, sp
    call trap_dispatch
    li t1, 0x20
    csrs sstatus, t1
    ld t0, 248(sp)
    csrw sepc, t0
    ld t0, 240(sp)
    slli t0, t0, 8
    csrr t1, sstatus
    andi t1, t1, -0x101
    or t1, t1, t0
    csrw sstatus, t1
    ld s0, 0(sp)
    ld ra, 8(sp)
    ld gp, 16(sp)
    ld tp, 24(sp)
    ld t0, 32(sp)
    ld t1, 40(sp)
    ld t2, 48(sp)
    ld s1, 56(sp)
    ld a0, 64(sp)
    ld a1, 72(sp)
    ld a2, 80(sp)
    ld a3, 88(sp)
    ld a4, 96(sp)
    ld a5, 104(sp)
    ld a6, 112(sp)
    ld a7, 120(sp)
    ld s2, 128(sp)
    ld s3, 136(sp)
    ld s4, 144(sp)
    ld s5, 152(sp)
    ld s6, 160(sp)
    ld s7, 168(sp)
    ld s8, 176(sp)
    ld s9, 184(sp)
    ld s10, 192(sp)
    ld s11, 200(sp)
    ld t3, 208(sp)
    ld t4, 216(sp)
    ld t5, 224(sp)
    ld t6, 232(sp)
    addi sp, sp, 256
    sret
