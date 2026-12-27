---
status: decided
date: 2026-12-26
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
psx sio.rs owns the SIO1 console seam: init() writes the bring-up register sequence (RESET, MODE, BAUD, CTRL) and write_str() polls STAT then writes DATA — volatile device MMIO at the pinned emulator's fixed addresses, with no safe Rust equivalent

- arch/mips/psx: 27 -> 29

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
