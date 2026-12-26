---
status: decided
date: 2026-12-26
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
The psx port kernel touches emulator MMIO (RAM_SIZE_REG, debug and exit ports) and the physical-RAM aliasing probe through volatile reads/writes, and usrlib's mips syscall stub issues the syscall instruction via inline asm; both are hardware edges with no safe Rust spelling. Tokens recorded in plans/mips-psx-port-impl.md M1.

- arch/mips/psx: 0 -> 6
- usrlib: 72 -> 73

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
