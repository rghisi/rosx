---
priority: low
date: 2026-12-26
trigger: the kstats memory question is picked up, or a 64 KiB allocation is being hunted
---

# psx: a transient +64 KiB used-bytes spike lands in the second `mem` snapshot

`tests-integration/tests/kstats_mem.rs::repeated_mem_runs_report_stable_used_bytes`
takes five `mem` snapshots and asserts the spread stays under 6 KiB. On psx the
observed sequence is `[4982, 5046, 4982, 4982, 4982]` — one transient +64 KiB
allocation (exactly one 64 KiB page-bucket) caught in the second snapshot,
returned by the third. The sibling test
`load_run_kill_cycles_do_not_erode_used_memory` passes on psx, so this is not
reclaim erosion; the assertion fails on snapshot timing. The test carries a psx
skip guard naming this file.

Not known: what allocates the 64 KiB transiently around the second `mem` run
(pipe buffer, shell read buffer, a deferred free-list coalescing) and whether
the x86 ports simply never land a snapshot inside the window because their
guests run faster. The follow-up should name the allocation, then decide
whether the psx guard stays or the assertion moves to a settle-then-compare
shape that is timing-independent on every port.
