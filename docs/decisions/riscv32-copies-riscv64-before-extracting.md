---
status: open
date: 2026-12-23
revisit-when: the riscv32 port passes its integration suite, or a third riscv port is planned
---

# riscv32 copies riscv64 instead of extracting to riscv-generic

## Question

Is the width-independent code of the riscv64 port moved into `riscv-generic` before the riscv32 port exists?

## Chosen

No. `arch/riscv/riscv32` starts as a copy of `arch/riscv/riscv64` at 32-bit widths; `riscv-generic` changes only where a register width or a `cfg` forces it. The refactor is planned on its own once both ports pass their suites (`docs/todo/riscv-generic-extraction-after-riscv32.md`).

## Alternatives

- Extract first: the right shape is easier to see with two working ports than with one.

## Consequences

Duplicated Rust and a second `unsafe` baseline entry until the refactor lands; the `unsafe` ratchet rises with a record.
