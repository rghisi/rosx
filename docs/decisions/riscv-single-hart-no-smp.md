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

## Revisit (2026-12-25, M4 of `plans/riscv32-virt-port.md`)

The riscv32 port inherits this choice unchanged: the runner passes `-smp 1` for both widths and `boot.S` parks every hart but 0 there too. The single-hart property is load-bearing for one riscv32-specific mechanism as well — the high-low-high retry on the two-word clock is sound only because the timer handler is the sole writer and runs with SIE=0 on the one hart (`docs/architecture/riscv32-virt.md`). The revisit trigger stands: work on a second hart reopens both ports together.
