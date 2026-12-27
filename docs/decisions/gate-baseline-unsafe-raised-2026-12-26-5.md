---
status: decided
date: 2026-12-26
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
ll/sc emulation: the #[unsafe(no_mangle)] link-flag static (the context-switch asm stores through its symbol) plus three flat-memory accesses — the instruction word fetched at EPC, the ll's watched-word load and the sc's store — all in kernel-mapped memory whose addresses come from the trap frame and the decoder. Four tokens in the psx arch's cop-0 trap path.

- arch/mips/psx: 21 -> 25

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
