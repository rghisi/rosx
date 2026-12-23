---
status: decided
date: 2026-12-22
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
M0 of plans/memory-request-purpose.md pins that a heap block stamped by KernelMemoryHost::alloc_for_caller_group is reclaimed by the group sweep; the test must call the unsafe port method ForGroupMemory::sweep_group, which safe Rust cannot call, and tests get no exemption from the unsafe rule. The added unsafe block is recorded in plans/memory-request-purpose-impl.md; the plan and its PR authorize the pin.

- kernel: 380 -> 381

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.

M1 of the same plan deleted a test that carried one `unsafe` token, and the ratchet went back down with it: `xtask/style-baseline.txt` allows `unsafe kernel 380` at the head of plans/memory-request-purpose.md, so the raise above was transient and the crate ends at zero net new tokens against main.
