---
status: decided
date: 2026-12-26
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
The M0 pin test for DT_MIPS_LOCAL_GOTNO builds a synthetic ELF32 MIPS PIE; its builder writes the synthetic header, program headers, dynamic table and GOT words through the loader's existing unsafe write_at helper inside one unsafe block in #[cfg(test)] code, mirroring the existing build_elf32_with_rel builder. Test code gets no exemption from the unsafe rule.

- kernel: 384 -> 385

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
