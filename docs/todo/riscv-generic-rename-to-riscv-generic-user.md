---
priority: low
date: 2026-12-26
trigger: `plans/riscv-generic-kernel.md` is finished
---

# Rename `riscv-generic` to `riscv-generic-user`

`plans/riscv-generic-kernel.md` adds `riscv-generic-kernel` beside `riscv-generic`. The
maintainer wants the older crate renamed to `riscv-generic-user` later, so the two names
say who may link them.

Before the rename, sort its modules: the crate's modules are `csr`, `fdt`, `memmap`,
`plic`, `sbi`, `tick` and `virt`; `ansi_input` is a separate crate at the repository
root, not a module of this one. `uartd` uses only `virt` from this crate;
`tests-integration` does not depend on it at all. The modules that serve the kernel
ports may belong in `riscv-generic-kernel`, which is where the extraction plan
(`plans/riscv-generic-kernel.md`) already put the kernel-side consumers.
