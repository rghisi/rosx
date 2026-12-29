---
status: decided
date: 2026-12-27
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
Move, not a raise: the three unsafe seams (the PLIC register construction in interrupt_controller, the relocation write and the fence.i in elf_arch) leave the duplicated riscv64/riscv32 copies and live once in the new shared crate arch/riscv/riscv-generic-kernel. The port counts drop 18 -> 15 each and the new crate's key starts at zero, so over the three crates this change moves (riscv-generic-kernel, riscv32, riscv64) the total falls 36 -> 33 and the ratchet reads the move as a rise; riscv-generic (untouched, 9) is outside the set. No new unsafe code exists.

- arch/riscv/riscv-generic-kernel: 0 -> 3

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
