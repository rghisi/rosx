---
priority: low
date: 2026-12-23
trigger: the riscv32 port passes its integration suite
---

# Extract the shared riscv port code into riscv-generic

`arch/riscv/riscv32` is a copy of `arch/riscv/riscv64` (`docs/decisions/riscv32-copies-riscv64-before-extracting.md`). Plan the refactor once both pass: `memory_blocks` and `window_at` from `main.rs`, the trap-dispatch skeleton, `PlicController`, the runner body, and a shared 64-bit time type (`docs/decisions/riscv32-time-is-per-port-32-bit-atomics.md`). Delete this file in the commit that completes it.
