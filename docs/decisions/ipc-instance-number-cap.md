---
status: open
date: 2026-12-20
revisit-when: a deployment needs more than 16 instances of one service type
---

## Question
How many instances does `bind_instance(class, stem)` try before it gives up?

## Chosen
16 (`stem0` to `stem15`), a constant in `usrlib`. Default taken so the plan can proceed.

## Alternatives
No cap: a bug that always answers `AlreadyBound` loops forever. A kernel-side cap: puts policy in the kernel.

## Consequences
The 17th instance of a class fails loudly with the last `AlreadyBound`.
