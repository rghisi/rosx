---
status: decided
date: 2026-12-31
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
M1 x86_64-mmu fault stacks: the assembly-owned GDT descriptor slots require an unsafe extern declaration, and one hardware-initialization block writes the static TSS/IST state, reloads the GDT and loads the TSS; the existing IDT unsafe block is reused for IST indices.

- arch/x86/x86_64-mmu: 14 -> 16

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
