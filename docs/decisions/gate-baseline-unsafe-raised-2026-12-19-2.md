---
status: decided
date: 2026-12-19
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
M3 of plans/riscv64-virt-port.md: riscv-generic's six unsafe tokens are the machine seams — SBI ecall (1) and supervisor CSR asm (2) gated to riscv64 targets, and the PLIC register frame (3: base-pointer cast plus its two volatile register helpers) whose offsets are bounded and checked; all documented in docs/rationale/riscv-machine-seams.md.

- arch/riscv/riscv-generic: 0 -> 6

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
