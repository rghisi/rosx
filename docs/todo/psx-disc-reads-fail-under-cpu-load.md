---
priority: low
date: 2026-12-31
trigger: a future PSX acceptance case must verify disc reads while a task uses the CPU all the time
---

# PSX disc reads can fail under sustained CPU load

`cdd` can exhaust its bounded retries when another task keeps the CPU busy. The checksum acceptance in this PR deliberately runs without `spinner busy`; `spinner busy` remains available for a follow-up load case.

Evidence: PSX CI job 163883966603 in run 52934139527 and PSX job 163893205152 in run 52936904553 both failed the busy-load checksum case after `read block 444 refused (Media)`. The second run also had a separate SIO quit-key failure, addressed by the harness key-delivery fix.

Follow-up: reintroduce a non-yielding, non-printing load only as a separately scoped measurement. Do not mark the checksum test ignored or change `cdd`/the scheduler as part of this PR. A future fix must establish whether the limit comes from wake-up scheduling, retry policy, or the drive protocol and must preserve the existing sector-integrity checks.
