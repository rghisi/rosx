---
status: decided
date: 2026-12-15
revisit-when: a phase enables LTO or lowers codegen-units and can re-measure the deletion, or phase B's born-wired cell changes the scheduler codegen enough to re-price the deletion
---

## Question

PR #224's review required deleting `SchedulerFactory`, `mfq_scheduler` and `fifo_scheduler` (production items whose only callers are tests). The deletion is semantically free — dead code, tests moved to `Scheduler::new` — but measured on clean deterministic builds it grows release `.text` by +45 856 B (+20.2 %) on x86_64 (227 353 → 273 209 B) and +31 424 B (+17.6 %) on x86_32 (179 067 → 210 491 B), far past phase A's 1.5 % budget. Cause: the release profile has no LTO and cargo's default 16 codegen units, so deleting three functions re-partitions the crate and the inliner re-prices hundreds of unrelated functions (the R2 effect recorded from PR #219). Take the deletion and accept the miss, defer it to phase B with this record, or change the profile?

## Chosen

Take the deletion in PR #224 and accept the `.text` miss. The maintainer decided this on 2026-12-15 after seeing the measurement. The three items are deleted, their tests moved to `Scheduler::new` with a strategy (one wake test per strategy), and the review's other two notes (the `platform.rs` final newline, the `kernel::Platform` re-export) land in the same round.

**The cause, pinned by experiment** (review round 2, 2026-12-15). The question asked which check shows the profile — not the deleted code — causes the growth. Answer: rebuild both code states with the profile override and compare. With `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`, the baseline (`68f3b66` code) and the deleted head produce **byte-identical** `rosx` binaries — `.text` 246 773 B on x86_64 both (`cmp` clean; the dead factory code is eliminated and nothing else moves). The same holds with `CARGO_PROFILE_RELEASE_LTO=fat` plus `codegen-units=1`: byte-identical, `.text` 243 109 B. Under fat LTO with the default 16 units the growth shrinks (224 990 → 246 830 B, +9.7 %) but does not vanish; only a single codegen unit removes it. So the +20.2 % is entirely the 16-CGU partitioner and inliner re-pricing, and the deleted code itself is free the moment the optimizer sees the whole crate. Two cautions the experiment also showed: `codegen-units=1` is not a free improvement — the baseline itself grows to 246 773 B (+8.5 % over the shipping profile) — and under these overrides the stage2 image outgrows its 66 048 B boot-sector budget (71 532 B), so xtask's budget guard panics after the kernel link; a profile change must re-budget stage2 first.

## Alternatives

- Defer the deletion to phase B via this record's escape hatch (the reviewer's own option): rejected by the maintainer, because the deletion is correct under the repository rule and phase B would pay the same re-pricing with less context.
- Change the release profile (LTO or fewer codegen units) so deletions stop re-pricing the crate: rejected for this round — it is an architecture decision affecting every future measurement, owned by the open record `docs/decisions/static-dispatch-lto.md` (re-created from PR #219 in review round 3), whose first step for any profile change is the stage2 re-budget in `docs/todo/release-profile-change-stage2-budget.md`.

## Consequences

- Phase A of `plans/static-dispatch-roadmap.md` misses its `.text` budget by the maintainer's acceptance; the acceptance and the numbers live in `plans/platform-trait-impl.md` (review round 1) and the PR description.
- Every later phase measures against a bigger baseline: x86_64 `.text` 273 209 B, x86_32 210 491 B at PR #224's head.
- The re-pricing effect is deterministic but unpredictable per change: any future small deletion or addition can move `.text` by tens of percent under this profile. Per-phase `.text` gates with an escalation point stay the right control; a profile change is the standing fix if the noise becomes expensive.
