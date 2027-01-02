---
status: open
date: 2026-12-31
revisit-when: cdd is changed to interrupt-driven wakeups, or the scheduler's wake-up preemption policy changes
---

## Question

Can `cdd` wait for the CD-ROM interrupt instead of polling HINTSTS and DRQSTS while the drive is idle?

## Chosen

Keep the bounded polling loop for this PR. `drain_sector` arms `BFRD`, waits for `DRQSTS`, and calls `CdPorts::dma_sector` to transfer the whole 2340-byte sector through DMA channel 3 into the aligned `SectorBuffer`; `BFRD` is disarmed after both success and failure. `dma_sector` programs `MADR`, `BCR`, and `CHCR`, then polls CHCR bit 24 with a bound. The header check compares the transferred sector address with the requested block and rejects a newer sector that replaced the FIFO before the transfer. The old post-copy status/cause checks are removed; a sector arriving after the DMA copy does not mix with the copied sector. The scheduler is not changed in this PR.

The earlier wake-latency measurement was near 20 ms. `cdd` now starts in double-speed 924h mode (`0xA0`), whose sector period is about 6.7 ms (13.3 ms at single speed). `MlfqStrategy::should_preempt` only counts down the quantum, so a woken driver can wait for the running task. A late wake-up can still cost a retry. No measurement shows that polling avoids retries, and this is not a performance claim.

## Alternatives

Use the IRQ event source as the primary wait and retain a timer backstop. That alternative needs a separate measurement of wake-up preemption and a fresh-cause protocol; it is not part of the sector-integrity fix.

## Consequences

The driver uses CPU while the drive is idle, with the existing spin and IRQ-backstop bounds. A disc read can still fail while another task uses the CPU all the time; the bounded polling and wake-up path does not guarantee completion under that load. This is a known limitation, not a claim that polling avoids retries. A future interrupt-driven version must preserve the header check, BFRD disarming, and bounded failure handling, and must not change the scheduler as a side effect. The follow-up load case is tracked in `docs/todo/psx-disc-reads-fail-under-cpu-load.md`.
