---
status: decided
date: 2027-01-02
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
M0 faultprb cli probe needs inline assembly to execute the deliberate privileged instruction; the architecture-specific pushf*/popf* sequence restores flags on ring 0 and ring 3 faults at cli. The plan requires this characterization probe and its unsafe record.

- apps/faultprb: 2 -> 3

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
