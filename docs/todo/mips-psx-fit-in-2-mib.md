---
priority: low
date: 2026-12-23
trigger: the `psx` port is working and stable
---

# Fit the `psx` port in 2 MiB

Measure first. Known weights: the ROM (3.0 MB stripped), its second copy in the ramfs, and 48 KiB per task stack. See `docs/decisions/mips-psx-develops-with-8-mib.md`.
