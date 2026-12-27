---
status: decided
date: 2026-12-26
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
R_MIPS_REL32 writes the relocated word through a raw pointer: the ElfArch trait hands the arch base plus offset with no slice, and the slot lives inside the image the loader just wrote, whose bounds the kernel checked before the call. One token, the psx arch's relocation writer.

- arch/mips/psx: 20 -> 21

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
