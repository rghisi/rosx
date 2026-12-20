---
status: open
date: 2026-12-19
revisit-when: work on a second CPU starts (see `smp-lock-primitive-deferred.md`)
---

# The riscv64 port runs one hart

## Question

How many harts does the riscv64 port use?

## Chosen

One. The runner passes `-smp 1`; if firmware starts more harts, `boot.S` parks every hart whose id is not the boot hart. Kernel code relies on IF=0 as its only lock, as on x86.

## Alternatives

- Run all harts: needs the lock primitive and per-hart state the kernel does not have.

## Consequences

The port is as single-CPU as the x86 ports.
