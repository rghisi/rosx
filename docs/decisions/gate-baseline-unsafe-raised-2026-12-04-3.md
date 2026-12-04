---
status: decided
date: 2026-12-04
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
the real-layout test requested by review 4805326895 compares the fake's recorded bytes with core::slice::from_raw_parts of the written value; one test-only unsafe block

- kernel: 384 -> 385

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
