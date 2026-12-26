---
priority: low
date: 2026-12-26
trigger: a disc needs more than plain read-only ISO9660
---

# ISO9660 extensions

`plans/iso9660-engine.md` leaves out Joliet and Rock Ridge names, XA Form 2 sectors, multi-extent files and a directory cache (measure the seek cost on a real drive driver first). The VFS wire has no unmount, so a changed disc stays mounted with its old content.
