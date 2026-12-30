---
priority: low
date: 2026-12-30
trigger: disk or network throughput is measured and the relay copies show in it
---

# ipc-data-pass-through

`blockd` reads a payload only to attach it again. A kernel operation that moves a data object to another connection of the caller would save both copies on a read. It needs a new syscall (`system` ABI, maintainer approval).

A write can skip the copy today: `blockd` can pass `vfsd`'s token on to `atad`, because any task that holds the token of a client-written object may read or release it (`docs/decisions/data-release-follows-read-rule.md`). Do not build on that rule. The new operation should tighten it.

Noted in `plans/ipc-copy-reduction.md`.
