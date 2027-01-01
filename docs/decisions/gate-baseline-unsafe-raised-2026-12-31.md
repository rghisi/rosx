---
status: decided
date: 2026-12-31
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
PR review 5113294917: the mutex guard derives shared and mutable references from UnsafeCell inside Deref/DerefMut; the atomic state and guard borrows provide exclusion that safe Rust cannot express.

- usrlib: 73 -> 74

Enable PSX CD-ROM DMA channel 3 at boot with one volatile DPCR read/write; the kernel owns DPCR and cdd uses only the granted channel window.

- arch/mips/psx: 29 -> 30

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
