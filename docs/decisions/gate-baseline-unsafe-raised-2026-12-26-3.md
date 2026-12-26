---
status: decided
date: 2026-12-26
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
M2's exception machinery crosses hardware edges with no safe spelling: CP0 Status reads/writes through asm helpers, the trap frame handed over by exc_handler, I_STAT/I_MASK/RCNT2 MMIO, and the asm extern declarations; the same pattern riscv32's cpu.rs uses. Approved by the plan's M2 scope.

- arch/mips/psx: 6 -> 20

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
