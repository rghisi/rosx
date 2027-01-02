---
status: decided
date: 2027-01-01
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
M3 adds volatile fault-probe recursion, raw reserved-page-table access and TLB alias handling, plus the typed stack-release unsafe contract and guarded allocator forwarding; these hardware and allocator operations cannot be expressed in safe Rust without changing the design.

- apps/faultprb: 1 -> 2
- arch/x86/x86_64-mmu: 16 -> 17
- kernel: 385 -> 387
- memory/guarded: 0 -> 13

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
