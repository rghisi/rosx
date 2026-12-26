---
status: decided
date: 2026-12-25
revisit-when: none
---

## Question

`x86_64` and `x86_64-mmu` share code. Where does that code live? `x86-generic` holds code that is not bit-width-specific.

## Chosen

A library crate `arch/x86/x86_64-generic`, chosen by the maintainer. It takes only the code that stays the same when user mode arrives (`plans/x86-64-mmu-port.md`).

## Alternatives

- Copy all the code into the new port.
- One crate with two binaries. It brings back conditional compilation.

## Consequences

The naming rule in `AGENTS.md` grows: `<architecture>-generic` holds code shared by the ports of one architecture. The CPU, interrupt and entry code starts as two copies.
