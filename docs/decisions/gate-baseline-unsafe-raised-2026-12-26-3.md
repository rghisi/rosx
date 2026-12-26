---
status: decided
date: 2026-12-26
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
M3 of plans/x86-64-mmu-port.md: install_kernel_tables in arch/x86/x86_64-mmu/src/main.rs adds one unsafe block — it takes the mutable address of the static table set, loads CR3 through the x86_64 crate and reads it back; the mappings equal the loader's by construction (the same fill_identity_map the chain uses)

- arch/x86/x86_64-mmu: 13 -> 14

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
