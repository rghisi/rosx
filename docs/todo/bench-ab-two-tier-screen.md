---
priority: low
date: 2026-12-15
trigger: plan `bench-ab-wall-time` closes and the default judge is still slower than a few minutes, or a change needs the full sweep only when a quick screen flags it
---

# A two-tier bench-ab: quick screen first, full sweep when flagged

Run the parallel one-round quick-row screen first; run the full sweep only when a row is flagged or the change touches the allocator. Depends on the `--quick` row set of `plans/bench-ab-wall-time.md` (M6) or an equivalent row-class selection. Settle how the screen decides "flagged" before building it.
