---
status: decided
date: 2026-12-31
revisit-when: none
---

# A fault in app code ends the program; a kernel fault halts

## Question

What does an MMU port do after a CPU fault?

## Chosen

A fault in app code ends the whole program with a new exit reason in `system/`. A fault in kernel code halts. The TSS fault stacks move from roadmap step R3 into R2, so that stack guards can be reported. The maintainer approved both (`plans/x86-64-mmu-hardening.md`).

## Alternatives

- Halt on every fault. One bad app stops the system.
- End only the faulting thread. Its siblings go on with state that may be broken.
- Keep the TSS in R3 and leave stack guards out of R2.

## Consequences

`system::exit` has a fourth reason. R2 cannot recover from a fault in kernel code, even one that a bad user pointer caused.
