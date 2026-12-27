---
priority: low
date: 2026-12-26
trigger: the kstats memory question is picked up, or a 64 KiB allocation is being hunted, or a psx size flag is revisited
---

# psx: a 64 KiB used-bytes delta lands in `mem` snapshot windows — and one shape of it is persistent

`tests-integration/tests/kstats_mem.rs::repeated_mem_runs_report_stable_used_bytes`
takes five `mem` snapshots and asserts the spread stays under 6 KiB. On psx the
observed sequence (O2 tree) is `[4982, 5046, 4982, 4982, 4982]` — one transient
+64 KiB allocation (exactly one 64 KiB page-bucket) caught in the second
snapshot, returned by the third. That test carries a psx skip guard naming this
file.

The sibling `load_run_kill_cycles_do_not_erode_used_memory` caught the same
64 KiB quantum inside its own before/after window on 2026-12-27 (before 3638,
after 3702 KiB) — but only on a tree built with `-C opt-level=s` in
`[target.rosx-psx-user]`. There it was **persistent**: still 3702 after a 15 s
settle, deterministic across runs, while the O2 tree passes 5/5. The size flag
was reverted because of it
(`docs/decisions/psx-user-apps-stay-at-opt-level-2.md`). The sibling test keeps
a settle-then-compare shape: erosion is memory that does not come back, and the
re-sample only fires on the delta, so every port keeps the coverage.

Two questions, now one hunt:

1. What allocates the 64 KiB around `mem`/command activity (pipe buffer, shell
   read buffer, a deferred free-list coalescing), and why does it return within
   ~1 s on the O2 tree (boot-time snapshots 3702 -> 3638 between uptime 3 s and
   4 s) but never return on the `opt-level=s` tree after the load-run-kill
   cycles? Naming the allocation is the prerequisite for revisiting any psx
   size flag.
2. Whether the x86 ports simply never land a snapshot inside the window because
   their guests run faster.
