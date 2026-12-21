---
status: open
date: 2026-12-21
revisit-when: a service needs a longer name, or PR #238 defines service name rules
---

# IPC service names are capped at 64 bytes

## Question

How long may the name passed to `IpcConnect` and `IpcBind` be once it arrives as `(ptr, len)`?

## Chosen

64 bytes, a kernel-side constant. A longer or empty name answers `IpcServerNotFound`. The kernel copies the name into a fixed stack buffer, which needs a bound (`plans/syscall-four-arguments.md`).

## Alternatives

- No cap, copy into a heap buffer: a caller-chosen allocation size at the syscall edge.
- A constant in `system/`: user space has no use for it.

## Consequences

A name over 64 bytes, accepted today, is refused.
