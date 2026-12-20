---
status: decided
date: 2026-12-20
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
M5 trap/context-switch/ELF/syscall seams: riscv-generic +2 (read-only scause/stval accessors, read_time), riscv64 +11 (trap.S/context_switching.S seams, CSR/sstatus ops, PLIC claim-EOI, fence.i, relocation write), usrlib +1 net (ebreak syscall stub; argv CStr cast)

- arch/riscv/riscv-generic: 6 -> 8
- arch/riscv/riscv64: 7 -> 18
- usrlib: 67 -> 68

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
