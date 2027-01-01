---
status: decided
date: 2026-12-31
revisit-when: the cost of registering and consuming a future shows up in a contended-lock measurement
---

## Question

Does `FutexWait` block in the syscall, or answer a future?

## Chosen

A future, like `TimerStart` and IPC receive, so that waitsets, timeouts and `FutureCancel` work with it (`plans/futex-locks.md`).

## Alternatives

A blocking syscall, one call instead of two per contended wait; kernel semaphore objects held by handle, which keep kernel state while nobody waits.

## Consequences

A contended wait takes a future slot and two syscalls.
