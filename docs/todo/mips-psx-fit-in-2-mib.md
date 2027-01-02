---
priority: low
date: 2026-12-23
trigger: the `psx` port is working and stable
---

# Fit the `psx` port in 2 MiB

Measure first. Known weights: the ROM (the bootstrap-plus-daemon set `PSX_ROM_APPS`, no recipe), the app set on the read-only disc — not in RAM until it runs — and 48 KiB per task stack. The disc root removed the ROM's second copy in the ramfs (`plans/psx-cdrom-root.md` M4); M5 records the free RAM at the prompt against 2 MiB. See `docs/decisions/mips-psx-develops-with-8-mib.md`.

**M5 measurement (the record this todo asked for).** At the prompt, settled (`rom_release` reads `mem` twice and takes the second): used 1660 KiB, free 6147 KiB, total 7807 KiB on the 8 MiB dev. The disc root is the step toward this target — the ramfs second copy left the heap and the running footprint fell from 4502 KiB (M0, the apps in RAM) to 1660 KiB. The retail budget is 2 MiB (2048 KiB); the 1660 KiB the running set holds at the prompt leaves no room, against it, for the kernel body and the 48 KiB-per-task stacks a launch needs, so the port does not fit in 2 MiB yet. The disc side is settled — apps are not in RAM until they run — and closing the rest shrinks the running set (fewer or smaller services, smaller stacks), not the disc.
