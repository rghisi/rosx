---
status: decided
date: 2026-12-17
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
xtask kill_process_group sends SIGKILL to a failed bench-ab sibling's process group via libc::killpg; std cannot signal a process group, Child::kill would orphan the sibling's QEMU, and a failed killpg on an already-dead group is ignored by design; rationale docs/rationale/bench-ab-sibling-kill.md

- xtask: 0 -> 1

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
