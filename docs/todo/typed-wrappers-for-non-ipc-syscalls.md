---
priority: low
date: 2026-12-24
trigger: the first app needs a non-IPC syscall domain and would otherwise hand-roll numbers, or the raw-surface closure is revisited by decision
---

# Typed wrappers for the non-IPC syscalls

Parked in `plans/usrlib-ipc-api.md`'s out-of-scope list: M10 closed the raw IPC
surface, but the other syscall domains still reach user code as raw numbers and
structs. Typed wrappers would extend the same house style — owning handles,
typed errors, no token arithmetic — beyond IPC, domain by domain.
