---
status: decided
date: 2026-12-19
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
The new riscv64 kernel crate crosses its machine seams: #[unsafe(no_mangle)] exports kernel_main that boot.S calls, an unsafe extern block names the linker-provided kernel_phys_end symbol, and window_at plus its three call sites turn firmware-supplied physical addresses (the FDT at a1, the initrd the FDT names) into slices. Firmware handoff addresses have no safe Rust path; every unsafe block is the smallest window and links docs/rationale/riscv-machine-seams.md. Baseline 0 -> 7 for arch/riscv/riscv64.

- arch/riscv/riscv64: 0 -> 7

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
