---
priority: low
date: 2026-12-07
trigger: the next change to kernel/src/port_authority.rs that touches GrantTable::covers or Grant::covers
---

# `GrantTable::covers` duplicates the span test in `Grant::covers`

`kernel/src/port_authority.rs` compares a task's grant span against a requested span in two
places: `Grant::covers(self, first, last)` (used by the acquire overlap/idempotent checks) and
`GrantTable::covers(task, first, last)` (used by `authorize_single`/`authorize_block`), which
re-derives the same `base <= first && last <= end` test inline instead of calling
`Grant::covers`. The duplication predates PR #212; the PR moved the code verbatim and left it.

Fix: make `GrantTable::covers` delegate to `Grant::covers` —
`self.entries.iter().flatten().any(|existing| existing.task == task && existing.covers(first, last))`.
Behaviour is unchanged; the existing grant tests pin both callers.
