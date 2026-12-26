---
priority: low
date: 2026-12-26
trigger: `plans/riscv-generic-kernel.md` is finished
---

# Rename `riscv-generic` to `riscv-generic-user`

`plans/riscv-generic-kernel.md` adds `riscv-generic-kernel` beside `riscv-generic`. The
maintainer wants the older crate renamed to `riscv-generic-user` later, so the two names
say who may link them.

Before the rename, sort its modules: `uartd` and `tests-integration` use `virt` and
`ansi_input`, while `csr`, `sbi`, `plic`, `fdt`, `memmap` and `tick` serve the kernel ports
and may belong in `riscv-generic-kernel`.
