---
status: decided
date: 2026-12-31
revisit-when: a program needs to stop itself and all its threads through Kill, or a second caller of Kill appears besides the shell
---

## Question

`Kill` ends the whole program of its target (`plans/futex-locks.md`). What does it do when the target is a thread of the caller's own program?

## Chosen

It ends that one task, as before. Ending the program would end the caller, which `Kill` refuses.

## Alternatives

Refuse the call; a separate syscall for stopping one thread.

## Consequences

The effect of `Kill` depends on whether the target shares the caller's group.
