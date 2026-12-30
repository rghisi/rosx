---
priority: low
date: 2026-12-23
trigger: the `psx` port is working and stable
---

# Fit the `psx` port in 2 MiB

Measure first. Known weights: the ROM (the bootstrap-plus-daemon set `PSX_ROM_APPS`, no recipe), the app set on the read-only disc — not in RAM until it runs — and 48 KiB per task stack. The disc root removed the ROM's second copy in the ramfs (`plans/psx-cdrom-root.md` M4); M5 records the free RAM at the prompt against 2 MiB. See `docs/decisions/mips-psx-develops-with-8-mib.md`.
