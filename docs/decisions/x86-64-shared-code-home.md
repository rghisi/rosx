---
status: open
date: 2026-12-22
revisit-when: roadmap step R1 (the x86_64-mmu port) is planned
---

## Question

`x86_64` and `x86_64-mmu` share drivers, APIC, framebuffer and interrupt code. Where does that code live? `x86-generic` holds code that is not bit-width-specific.

## Chosen

Nothing yet. The default is a new library crate under `arch/x86/` that both port crates use.

## Alternatives

- Copy the code into the new port.
- One crate with two binaries. It brings back conditional compilation.

## Consequences

The default adds one crate and one set of dependency arrows.
