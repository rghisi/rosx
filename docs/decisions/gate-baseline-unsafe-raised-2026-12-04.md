---
status: decided
date: 2026-12-04
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
read_message borrows the user Message instead of copying it onto the kernel stack (review 4803379133); the new borrow primitive is one unsafe block in the UserMemory adapter

- kernel: 379 -> 380

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
