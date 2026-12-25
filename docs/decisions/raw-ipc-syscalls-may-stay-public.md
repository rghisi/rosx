---
status: decided
date: 2026-12-24
revisit-when: the maintainer states the opposite final position, or an app beyond apps/waitset and the shell stale probe needs the raw IPC surface
---

# Raw IPC syscalls may stay public

## Question

Plan M10 (`plans/usrlib-ipc-api.md`) closes the migration by making the IPC
functions of `Syscall` and the binding, connection and data handle types
crate-private, giving `apps/waitset` and the stale-handle probe the smallest
opt-in (`usrlib` feature `raw`). The maintainer is not sure about that closing
move: the raw syscalls arguably should always be available to user code, even
after every in-tree caller rides the typed API.

## Chosen

The plan's default, resolved when M10 started (the record's own revisit
trigger): the raw IPC surface is crate-private by default. The ten IPC entries
of `Syscall`, the three handle types, and the value-shaped helpers
(`ipc_send_value`, `ipc_connect_class` and its walker) are `pub(crate)` unless
the `usrlib` feature `raw` is on; `apps/waitset` and `apps/shell` opt in
through their dependency on usrlib. The maintainer's doubt stays on record as
the first alternative below — nothing forces it now that the typed API is
complete, and reopening is a visibility change in usrlib plus one feature line
per opting-in app. The plan's gate grep became a permanent check stage
(`check-raw-surface`), and `cargo xtask check` also checks usrlib without the
feature so the default surface cannot drift back to public unnoticed.

## Alternatives

- Keep the IPC `Syscall` items public forever: the typed API becomes the
  house style (docs, help text, review) instead of an enforced wall; the M10
  gate grep then only pins in-tree callers, not visibility.
- Middle ground: keep the raw items public but mark the typed API as the only
  blessed path in `docs/architecture/ipc-and-futures.md`; no compile-time
  enforcement at all.

## Consequences

M10 landed as the plan wrote it. A future misuse probe gets the raw face by
declaring the feature, not by widening the public API; a stray `Syscall::ipc_`
call in any other app fails `cargo xtask check` even though feature
unification makes it compile. The typed API is the only in-tree path to IPC:
`Message` answers `has_connection()` instead of handing out the handle, and
`DataObject` owns its data object by token with release-on-drop, so no public
signature names a handle type.
