---
status: decided
date: 2026-12-25
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
riscv32 port M2: the trap/context-switch/tick/PLIC seams of the new port are bare-metal register and frame access with no safe Rust equivalent (riscv32 7 -> 18); the ELF32 RELA test builder adds one unsafe block (kernel 383 -> 384); usrlib/src/arch/riscv32.rs is the copy-first ebreak stub, one unsafe asm block (usrlib 71 -> 72). Each token is recorded in plans/riscv32-virt-port-impl.md.

- arch/riscv/riscv32: 7 -> 18
- kernel: 383 -> 384
- usrlib: 71 -> 72

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
