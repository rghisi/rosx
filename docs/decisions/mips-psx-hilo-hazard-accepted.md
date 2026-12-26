---
status: open
date: 2026-12-23
revisit-when: the pinned nightly carries llvm-project PR 245689, or hardware or an emulator shows a wrong HI/LO result
---

# MIPS I HI/LO hazards are accepted for now

## Question

LLVM writes HI/LO within two instructions of `mfhi`/`mflo`, which MIPS I forbids, and no flag fixes it. Does the `psx` port wait for a fix?

## Chosen

No. The hazard audit does not check HI/LO, and results are claimed for the emulator only.

## Alternatives

- Wait for a nightly with the upstream fix (merged 2026-11-26, not in LLVM 23.1.8).
- Post-process the assembly to insert `nop`s.

## Consequences

A wrong multiply or divide result is possible on silicon. Effect there is not tested.
