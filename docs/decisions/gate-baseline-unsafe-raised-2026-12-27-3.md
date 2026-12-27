---
status: decided
date: 2026-12-27
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
Move, not a raise: the boot unsafe seams (the initrd ROM window, the window_at raw slice over firmware-held RAM, the FDT header and blob reads) leave the duplicated riscv64/riscv32 main.rs copies and live once in arch/riscv/riscv-generic-kernel/src/boot.rs. The ports drop 7 -> 2 each (keeping only the kernel_phys_end extern and the no_mangle kernel_main export) and the three-crate total falls 25 -> 20; the new boot.rs lines read as additions only because the ratchet is path-keyed. No new unsafe code exists.

- arch/riscv/riscv-generic-kernel: 11 -> 16

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
