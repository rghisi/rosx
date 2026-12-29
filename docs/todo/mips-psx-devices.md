---
priority: low
date: 2026-12-23
trigger: the `psx` shell and its integration suite are stable
---

# Controllers, graphics and sound on `psx`

The first port (`plans/mips-psx-port.md`) has a serial console, a RAM disk, and — on the dev path — a CD-ROM driver (`cdd`, served through `blockd` as `cd0`). Each remaining device is its own driver daemon.
