---
priority: low
date: 2026-12-06
trigger: none
---

# Drop `GroupId::from_value` by letting the kstatsd process row carry a `GroupId`

PR #210 review nit: `GroupId::from_value` (kernel/src/task.rs) exists only so `kstatsd`
can rebuild a `GroupId` from the `usize` its process-table row keeps (`kstatsd.rs`, the
`group_bytes(GroupId::from_value(row.group))` join). The round trip `GroupId -> usize ->
GroupId` is the only consumer of the constructor, and an integer constructor for an
opaque identity invites misuse elsewhere.

Make the snapshot row carry the `GroupId` directly (the row is kernel-side state joined
before `system::kstats::encode_process_table`, so the wire format does not change), then
delete `GroupId::from_value`.
