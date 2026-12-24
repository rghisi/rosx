---
status: open
date: 2026-12-24
revisit-when: the M10 step of plans/usrlib-ipc-api.md starts, or the maintainer states a final position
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

Nothing yet — the concern is recorded while M0–M7 land on the plan's default
(M10 as written). M8 and M9 do not touch the visibility of any `Syscall`
item, so this decision cannot be forced by anything before M10.

## Alternatives

- Plan as written: crate-private IPC `Syscall` items plus a `raw` feature for
  the two deliberate misuse cases (`apps/waitset`, the `random` stale probe).
- Keep the IPC `Syscall` items public forever: the typed API becomes the
  house style (docs, help text, review) instead of an enforced wall; the M10
  gate grep then only pins in-tree callers, not visibility.
- Middle ground: keep the raw items public but mark the typed API as the only
  blessed path in `docs/architecture/ipc-and-futures.md`; no compile-time
  enforcement at all.

## Consequences

If raw access stays, M10 shrinks to moving `ipcprobe`, deleting the dead
value-shaped helpers (`ipc_send_value`, `ipc_receive_value`, `send_data`,
`receive_data`, `ipc_connect_class`) if unused, and the doc update; the
`usrlib` `raw` feature and the M10 gate's privacy grep fall away. If the plan
stands as written, M10 lands as planned. Either way the typed API is complete
before M10, so no in-tree app needs the raw surface except the two deliberate
misuse cases.
