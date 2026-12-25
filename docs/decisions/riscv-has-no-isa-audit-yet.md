---
status: open
date: 2026-12-19
revisit-when: a riscv baseline other than rv64imac is wanted, or a hardware board with a narrower ISA is targeted
---

# The riscv64 port has no ISA audit in the gate

## Question

Does `cargo xtask check` audit the riscv binaries the way `check-isa` audits x86_32?

## Chosen

No. `check-isa` is a 486 mnemonic allow-list and has no riscv counterpart. The target JSON pins `+m,+a,+c` and no `f`/`d`, and the build fails if the code needs more.

## Alternatives

- A riscv mnemonic allow-list in `xtask/src/check_isa.rs`: worth it once a board with a narrower or odd ISA is a goal.

## Consequences

A stray compressed or atomic instruction outside the pinned feature set is caught by the compiler, not by an audit of the finished ELF.

## Revisit (2026-12-25, M4 of `plans/riscv32-virt-port.md`)

The riscv32 port inherits this choice unchanged: its target JSON pins the same feature floor (`+m,+a,+c`, no `f`/`d`), and the no-`f`/`d` half is gate-enforced there anyway — `arch/riscv/riscv32/` is a `HAZARD_ROOTS` entry, so `f32`/`f64` tokens fail `check-style` on sight. The revisit trigger stands: a board with a narrower or odd ISA would force an audit for both ports at once.
