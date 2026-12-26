---
status: decided
date: 2026-12-26
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
the x86_64-generic crate takes apic.rs, interrupt_controller.rs, elf_arch.rs and the boot-info readers from the x86_64 port (plans/x86-64-mmu-port.md M1); all 19 unsafe tokens are moved code, none is new

- arch/x86/x86_64-generic: 0 -> 19

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
