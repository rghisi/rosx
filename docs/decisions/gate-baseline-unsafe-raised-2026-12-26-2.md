---
status: decided
date: 2026-12-26
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
the x86_64-mmu twin port copies the x86_64 port sources (plans/x86-64-mmu-port.md M2); all 13 unsafe tokens are copied code (cpu.rs, interrupts.rs, main.rs), none is new; the twin does not carry the detached framebuffer.rs, so it counts 4 fewer than the source port

- arch/x86/x86_64-mmu: 0 -> 13

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
