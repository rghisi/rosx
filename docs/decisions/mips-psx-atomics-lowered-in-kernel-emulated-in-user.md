---
status: open
date: 2026-12-23
revisit-when: user atomics show up in a profile, or kernel code starts doing a read-modify-write with interrupts on
---

# `psx` atomics: lowered in the kernel, emulated in user space

## Question

The PS1 has no `ll`/`sc`. How do atomics work?

## Chosen

The kernel builds with `-C passes=lower-atomic`; user ELFs keep `ll`/`sc` and the exception handler emulates them.

## Alternatives

- Emulate on both sides: one trap per instruction, in kernel code too.
- `atomic-cas: false` with our own atomics: call sites change in `kernel` and `usrlib`.
- `portable-atomic`: a third-party crate, not allowed in `kernel/`.

## Consequences

Kernel atomics are correct only with IF=0 on one core. A user atomic costs two exceptions.
