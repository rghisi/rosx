---
status: open
date: 2026-12-20
revisit-when: a pipeline needs more than 16 live links, a benchmark shows the 4096-byte ring dominating throughput, or kernel heap pressure shows on a low-memory x86_32 target
---

## Question
How many pipes may exist and how large is each ring?

## Chosen
`MAX_PIPES = 16`, `RING_BYTES = 4096`, allocated at `Create` and freed with the slot, so an idle system holds none.

## Alternatives
Per-group quotas, or a ring sized per pipe at `Create`.

## Consequences
At most 64 KiB of kernel heap is held by pipes. A pipeline of up to 17 stages fits one table. The kernel heap is not group-accounted, so the cap is the only bound.
