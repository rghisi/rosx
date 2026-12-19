---
priority: low
date: 2026-12-19
trigger: a second hart is wanted
---

# More than one hart on riscv64

The port runs one hart (`docs/decisions/riscv-single-hart-no-smp.md`). SMP needs the lock primitive from `docs/decisions/smp-lock-primitive-deferred.md`, per-hart scheduler state and an IPI path through SBI.
