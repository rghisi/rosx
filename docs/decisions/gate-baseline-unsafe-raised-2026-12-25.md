---
status: decided
date: 2026-12-25
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
The M0 pin test for the ELF32 RELA gap builds a synthetic ELF32 image; its builder writes the synthetic header, program headers and dynamic table through the loader's existing unsafe write_at helper inside one unsafe block in #[cfg(test)] code, mirroring the existing build_elf32_with_rel builder. Test code gets no exemption from the unsafe rule.

- kernel: 382 -> 383

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
