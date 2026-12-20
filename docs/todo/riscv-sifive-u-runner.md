---
priority: low
date: 2026-12-19
trigger: real-board fidelity matters, or the virt port is stable and a second riscv platform is wanted
---

# A `sifive_u` runner as the second riscv platform

`qemu-system-riscv64 -machine sifive_u` models the FU540 with SPI SD, a SiFive UART and a Cadence GEM. It needs its own `virt.rs`-style board module, a UART driver variant and an SPI SD block provider. Default until then: only `virt`.
