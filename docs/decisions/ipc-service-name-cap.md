---
status: decided
date: 2026-12-23
revisit-when: a service needs a longer name
---

# IPC service names are capped at 32 bytes

## Question

How long may the name passed to `IpcConnect` and `IpcBind` be once it arrives as `(ptr, len)`?

## Chosen

32 bytes: #238's `MAX_SERVICE_NAME_BYTES` in `kernel/src/ipc/ipc_manager.rs`, lifted `pub(crate)` so the syscall edge and the manager share one bound (`plans/syscall-four-arguments.md`'s fallback clause fires — #238 defines the rules). The edge copies the name through `copy_in` into a fixed 32-byte stack buffer: an over-cap or non-UTF-8 name answers `IpcInvalidName` at the edge, a bad pointer surfaces `UserPointerInvalid` from the adapter, and the empty name passes through to the manager, which already refuses it with `IpcInvalidName` (#238's `valid_service_name`). `ListServices`' class filter follows the same rules.

## Alternatives

- The plan's new 64-byte constant: one bound in the kernel, not two; #238's rules win.
- No cap, copy into a heap buffer: a caller-chosen allocation size at the syscall edge.
- A constant in `system/`: user space has no use for it.

## Consequences

A name over 32 bytes, accepted under the cell wire, is refused; the edge no longer allocates a cell for the name.
