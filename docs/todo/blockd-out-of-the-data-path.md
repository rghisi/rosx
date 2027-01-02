---
priority: low
date: 2026-12-30
trigger: disk hops show in a measurement, or a second block driver is planned
---

# blockd-out-of-the-data-path

`blockd` could stay the owner of discovery and partitions and leave the data path: it registers a window (drive, start, length) with the driver at mount time, the driver does the range check, and `vfsd` talks to the driver. A rescan must invalidate old windows. It changes the invariant that consumers dial `blockd` only (`docs/architecture/disk-and-blockd.md`) and the block protocol.

Noted in `plans/ipc-copy-reduction.md`.
