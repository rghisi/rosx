---
priority: low
date: 2026-12-30
trigger: a measurement shows the data syscalls in disk or network time, or IF=0 latency from them matters
---

# ipc-data-syscalls-bounce-buffer

`Request::ReadData` and `Request::WriteData` (`kernel/src/syscall/ipc.rs`) each allocate a zeroed temporary buffer of the caller's length and copy twice: object to temporary to user, or user to temporary to object. It runs with IF=0. Removing the temporary must keep `UserMemory` as the only adapter that dereferences user addresses (`docs/architecture/syscall-edge.md`).

Noted in `plans/ipc-copy-reduction.md`.
