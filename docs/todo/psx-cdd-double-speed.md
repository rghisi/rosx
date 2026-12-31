---
priority: low
date: 2026-12-31
trigger: the DMA measurement of plans/psx-cdrom-dma.md (M3) is recorded
---

# psx: try double speed for the CD-ROM

`cdd` reads at single speed (13.3 ms per sector). Both reference libraries in
`plans/psx-cdrom-dma.md` can read at double speed (6.7 ms). Try it once the DMA
copy is in place and measured. The claim is an emulator claim.
