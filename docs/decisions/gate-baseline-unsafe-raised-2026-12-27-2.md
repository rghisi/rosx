---
status: decided
date: 2026-12-27
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
Move, not a raise: the cpu and trap unsafe seams (the frame slice write, the swap_context register-tying asm, wfi, the swap_context extern, the no_mangle trap_dispatch export, the trap-frame dereference, the trapped-instruction read and the PLIC register frame) leave the duplicated riscv64/riscv32 copies and live once in arch/riscv/riscv-generic-kernel. The ports drop 15 -> 7 each and the three-crate total (riscv-generic-kernel, riscv32, riscv64) falls 33 -> 25; the new lines in the shared trap.rs read as additions only because the ratchet is path-keyed. No new unsafe code exists.

- arch/riscv/riscv-generic-kernel: 3 -> 11

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
