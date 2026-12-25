---
status: open
date: 2026-12-23
revisit-when: a riscv32 board with a narrower ISA than rv32imac is targeted, or the port gains a second platform
---

# The riscv32 port is rv32imac on QEMU virt

## Question

Which ISA floor and which machine does the riscv32 port target?

## Chosen

`rv32imac`, ABI `ilp32` (soft float), no `F`/`D`, atomics of at most 32 bits, on `qemu-system-riscv32 -machine virt -cpu rv32` under OpenSBI, mirroring the riscv64 port's `+m,+a,+c`.

## Alternatives

- A lower floor (no `c`, or no `a`) as the x86_32 port pins the 486: needs an ISA audit, which `riscv-has-no-isa-audit-yet.md` defers.
- A second machine such as `sifive_u`: tracked in `docs/todo/riscv-sifive-u-runner.md`.

## Consequences

The target JSON pins the floor and the build fails if code needs more. No `AtomicU64` exists on this port; `check-style` enforces it.
