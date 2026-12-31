---
status: open
date: 2026-12-31
revisit-when: cdd is changed to interrupt-driven wakeups, or the scheduler's wake-up preemption policy changes
---

## Question

Can `cdd` wait for the CD-ROM interrupt instead of polling HINTSTS and DRQSTS while the drive is idle?

## Chosen

Keep the bounded polling loop for this PR. The read path must first reject stale and spliced sectors; the scheduler is not changed in this PR.

The recorded wake latency is near 20 ms, while a single-speed sector period is about 13.3 ms. `MlfqStrategy::should_preempt` only counts down the quantum, so a woken driver can wait for the running task. Polling is therefore a bounded integrity choice for the current emulator: fresh-`DataReady` and post-copy checks reject stale or spliced sectors, while a late wake-up can still cost a retry. No measurement shows that polling avoids retries, and this is not a performance claim.

## Alternatives

Use the IRQ event source as the primary wait and retain a timer backstop. That alternative needs a separate measurement of wake-up preemption and a fresh-cause protocol; it is not part of the sector-integrity fix.

## Consequences

The driver uses CPU while the drive is idle, with the existing spin and IRQ-backstop bounds. A disc read can still fail while another task uses the CPU all the time; the bounded polling and wake-up path does not guarantee completion under that load. This is a known limitation, not a claim that polling avoids retries. A future interrupt-driven version must preserve the fresh-DataReady, BFRD, and post-copy integrity checks and must not change the scheduler as a side effect. The follow-up load case is tracked in `docs/todo/psx-disc-reads-fail-under-cpu-load.md`.
