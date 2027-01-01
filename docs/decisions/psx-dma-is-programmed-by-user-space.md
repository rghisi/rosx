---
status: open
date: 2026-12-31
revisit-when: a port with memory protection wants DMA, or psx gains a second DMA user
---

# psx: a user driver programs its DMA channel

## Question

`plans/psx-cdrom-dma.md` moves CD sectors with DMA. A DMA channel writes physical memory without a check. Who programs it?

## Chosen

The driver (`cdd`) programs channel 3 through an `IoAcquire` grant. The kernel enables the channel in `DPCR` and keeps `DPCR` for itself. psx has no MMU, so a user task can already write all RAM.

## Alternatives

A kernel transfer service that checks the buffer before it starts the channel. It is safer on a machine with memory protection. It needs a new syscall (an ABI change in `system`) and protects little on psx.

## Consequences

This choice is for psx only. A port with memory protection must not reuse it. The plan is implemented; see `plans/psx-cdrom-dma-impl.md`.
