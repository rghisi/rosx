---
status: open
date: 2026-12-19
revisit-when: user space runs outside a single flat address space or gets its own page tables (the same trigger as `rom-map-assumes-flat-address-space.md`)
---

# MmioAcquire returns the physical address

## Question

What address does `MmioAcquire` hand to the caller?

## Chosen

The window's physical base, used directly. Sound while the address space is flat and every task shares it, as on all three ports today. `usrlib::mmio::MmioWindow` is the only place that dereferences it.

## Alternatives

- A separate `MmioMap` that returns a virtual address: needs page tables that do not exist.
- Mediated per-access `MmioRead`/`MmioWrite` syscalls: no user `unsafe`, but a syscall per register access, which hurts queue-style devices later.

## Consequences

If tasks ever get their own tables, `MmioAcquire` must map the window into the caller; the wire (base and length in, base out) survives that change.
