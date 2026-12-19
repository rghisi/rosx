---
priority: low
date: 2026-12-17
trigger: the next change to `protocol/input` or to the `WATCH`/`UNWATCH` handling in `apps/inputd/src/mux.rs`
---

# `UNWATCHED` exists only to release a pending receive

`inputd` answers every `UNWATCH` with `UNWATCHED` because a pending receive can only be
released by a message completing it (`docs/architecture/input.md`). After
`plans/future-cancel.md` the shell cancels its pending control receive and no longer reads
the ack. The reply stays on the wire so no wire changes in that plan.

Follow-up: remove `TAG_UNWATCHED` and the reply in `mux.rs` (an ABI change in
`protocol/input`, so it needs the maintainer's approval), or keep it as an optional
acknowledgement and say so in the doc.
