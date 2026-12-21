---
status: open
date: 2026-12-19
revisit-when: a riscv board without OpenSBI is targeted, or the kernel needs M-mode (for example a PMP or CLINT use the firmware does not expose)
---

# The riscv64 kernel runs in S-mode under OpenSBI

## Question

Which privilege level does the riscv64 port run in, and who owns M-mode?

## Chosen

S-mode under the firmware QEMU `virt` ships by default (the spikes measured OpenSBI v1.3 on QEMU 8.2.2; every later run, the integration suites and CI run OpenSBI v1.8 on QEMU 10.2.1). The kernel enters at `0x80200000` with `a0` = hart id and `a1` = FDT. The syscall is `ebreak`, which the firmware delegates to S-mode (`medeleg` bit 3 measured set), so no M-mode code is written.

## Alternatives

- M-mode with `-bios none`: simplest bring-up but the kernel then owns the CLINT and hart parking, matches no real board, and replaces the firmware real boards ship.
- U-mode for tasks: needs an MMU or PMP setup and a per-task address space; the x86 ports have none either (`docs/decisions/rom-map-assumes-flat-address-space.md`).

## Consequences

The kernel depends on a few SBI calls (TIME, legacy console putchar, system reset later). The port is portable across OpenSBI-based boards, but nothing here is hardware evidence.
