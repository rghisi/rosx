---
status: decided
date: 2026-12-19
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
usrlib MmioWindow's read_register and write_register perform volatile device-register accesses over a kernel-granted MMIO window; register semantics cannot be expressed in safe Rust, the plan pre-approves these as the wrapper's only unsafe, and every address is bounds-checked against the acquired window before the pointer is formed (docs/rationale/mmio-window-volatile-access.md).

- usrlib: 65 -> 67

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
