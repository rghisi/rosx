---
status: decided
date: 2027-01-01
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
The new host test deliberately calls the unsafe release_stack route on a heap block to pin the wrong-route debug guard and release-build non-free behavior; raw pointer release is the trait's unsafe contract.

- memory/guarded: 13 -> 14

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
