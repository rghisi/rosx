---
priority: normal
date: 2026-12-14
trigger: PR #220 (`bench-ab --arch x86_32`) merges, or any x86_32 bench judgment is needed
---

# x86_32 icount run exceeds the 600 s sweep budget

Under `docs/decisions/bench-ab-icount-is-the-default-judge.md` icount is the default judge. On the 486 guest, the `--icount` command exceeded the harness's `SWEEP_BUDGET` of 600 s (`tests-integration/tests/bench_baseline.rs`): kernel A completed only the `alloc` family in 601.35 s (M2 of PR #220's `plans/release-profile-size-ab-impl.md`, not yet merged).

The default cannot extend to x86_32 until one of these holds: a larger budget for x86_32 only, shorter windows for x86_32 only (`MIN_WINDOW_MS` and `TARGET_WINDOW_MS` in `apps/bench/src/windows.rs`; the tick-grid floor grows as the window shrinks), or a split sweep.

Needs `bench-ab --arch`, which PR #220 adds. After the change, run an A/A pair on x86_32 with icount and check that the rows are bit-identical, as `bench-performance-authority.md` did on x86_64.
