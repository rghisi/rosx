---
status: decided
date: 2026-12-26
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
psx rom_window builds two &[u8] views over the runner-packed ROM at the linker symbol _rom_base — a lenient view to the top of RAM for the pure length walk and the validated exact view; a slice from a linker-symbol address and a runtime length has no safe Rust equivalent

- arch/mips/psx: 25 -> 27

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
