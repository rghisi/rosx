---
status: decided
date: 2026-12-25
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
riscv32 port M1: the new arch/riscv/riscv32 crate copies riscv64's firmware seams (7 unsafe: no_mangle entry, kernel_phys_end extern, FDT/initrd raw windows) and riscv-generic gains one unsafe block for the RV32 timeh/time/timeh read_time; both are bare-metal register access with no safe Rust equivalent.

- arch/riscv/riscv-generic: 8 -> 9
- arch/riscv/riscv32: 0 -> 7

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
