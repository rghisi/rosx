# Static dispatch roadmap — phased, each phase reassessed before the next starts

> **Status:** living registry (opened 2026-12-14). Base: `main@d4d6b8c`.
> **Origin:** PR #216 (abandoned) and PR #219 (`plans/static-dispatch-platform-v2.md`, closed as too large to review). Both tried to replace boot-time `dyn` injection by compile-time wiring in one plan. #219 reached V with a cumulative performance budget miss and about 40 commits.
> **Evidence base:** the PR #219 impl log (`plans/static-dispatch-platform-v2-impl.md` on branch `claude/plan-static-dispatch-v2-1210`), its review, and the maintainer discussion of 2026-12-14.
> **Audience:** an agent or reviewer that must know which phase is next and what the previous phase changed.

## Goal

Move the kernel from boot-time `dyn` injection (`KConfig`) towards compile-time wiring in small phases. Each phase is its own plan, its own PR and its own gate. The design goal is a wiring error that fails at compile time and a unit test that names its platform as a type. Speed is a constraint, not a goal.

## What the earlier attempts taught

| # | Finding | Evidence | Rule for the phases |
|---|---|---|---|
| R1 | The `Platform` trait replacing `KConfig` was cheap and clean. | #219 S1: `.text` +0.5 % / +0.7 %, no bench miss, no escalation. | Phase A lands alone. |
| R2 | The cost sits in monomorphization. The compiler re-prices the whole crate, and no single symbol explains it. | #219 S2 +19 % `.text`; S4c +6–11 % on all rows; cumulative miss at V. | A phase that monomorphizes ends at its first budget miss. |
| R3 | `dyn` dispatch itself costs nothing measurable. | #219 S5 probe: `GUARD_CPU` as `dyn` was within floor on 41 of 46 rows. | Static dispatch is judged as design, not as speed. |
| R4 | The `Dyn*` wrappers existed only so that the kernel could become generic in small steps. After S4d only tests used them. | #219 `dyn_platform.rs`, review finding 01. | `Dyn*` is scaffolding. See "Dyn scaffolding register". |
| R5 | Five maintainer escalations in one plan made the review slow. | #219 budget decision. | Each plan states its escalation points before it starts. |

## Rules for every phase

1. One phase has one plan file, one impl log and one PR. A plan has one measurable claim and about six commits or fewer.
2. A phase that misses its budget ends there. It does not continue into the next phase. The maintainer decides: accept, change the design or stop.
3. The last milestone of every phase (V) updates this file: the phase status, the measured numbers and the commit SHAs. It also writes a "Reassessment" entry for the next phase.
4. A phase starts only after its entry in this file says `ready`. The first step of its plan re-reads the code and the previous phase's impl log, and the plan changes if reality differs.
5. A phase can be added, split, merged or dropped here without a plan. The change is a commit on this file with its reason.
6. Performance verdicts use `cargo xtask bench-ab` (KVM, at least 3 rounds). Release `.text` is measured with `size -A` on both arches. The per-phase limits are in each plan.

## Phases

| Phase | Plan | Claim | Status |
|---|---|---|---|
| A | `plans/platform-trait.md` | `trait Platform` replaces `KConfig`. The kernel stays non-generic. | **done** (PR #224, 2026-12-14) |
| B | not written | The scheduler cell is born wired. No two-phase init, no `noop()` placeholder. The algorithm stays `Box<dyn SchedulingAlgorithm>` and `Scheduler` stays non-generic. | **ready** (plan not written yet) |
| C | not written | Decision phase: the complexity and cost of a generic `Kernel<P>`, with numbers from B. Output: a record in `docs/decisions/` that says go, no-go or defer. | blocked on B |
| D | not written | Generic leaf types one type per PR (`ExecutionState<C>`, `TaskFactory<E>`, `PortAccess<P>`, and so on), with `Dyn*` as scaffolding. May split into several plans. | blocked on a go from C |
| E | not written | The arch crates name their own `Platform`. The erased kernel context replaces `KERNEL_PTR`. `Dyn*` leaves production code. | blocked on D |

### Reassessment log

Each finished phase appends one entry: what changed in the facts, what changes in the next phase, and the new status of every later phase.

- **Phase A (PR #224, 2026-12-14/15).** `trait Platform` (`kernel/src/platform/platform.rs`) replaced `KConfig` at the boot seam: `Kernel::new::<P>()` leaks the platform types into the existing `&'static dyn` fields and builds the scheduler from `P::Algorithm::default()`. Commits: `aee2ba2` (M0 baselines), `0023227` (the seam), `071416d` (M2 measurement), `46da5e5` (review round 1: the factory deletion behind the +20.2 % growth), V verdict in `plans/platform-trait-impl.md`. The seam itself measured `.text` +0.75 % (x86_64, 225 657 → 227 353 B) and +0.70 % (x86_32, 177 819 → 179 067 B), every bench-ab kernel-entry row within floor on the TCG+icount judge, and the kernel `unsafe` count dropped 381 → 380 with `KConfig`'s `unsafe impl Sync`. Review round 1 then deleted `SchedulerFactory`, `mfq_scheduler` and `fifo_scheduler` (the AGENTS rule: no production caller) — a dead-code deletion whose R2 crate re-pricing grew `.text` +20.2 % (x86_64, → 273 209 B) and +17.6 % (x86_32, → 210 491 B) over the seam; the maintainer accepted the budget miss in `docs/decisions/scheduler-factory-deletion-text-cost.md`. Answers to the A-to-B questions: (1) `Platform::Algorithm` still has a production reader — `Kernel::new::<P>()` reads `P::Algorithm::default()`; (2) `Scheduler` still boxes `Box<dyn SchedulingAlgorithm + Send>` and the two-phase init (`kernel_services.rs` seeds a `FifoStrategy` + `noop()` cell, `Kernel::new` replaces it) is untouched, and the factory wrappers are gone, so B's born-wired cell starts from exactly the facts phase A left; (3) the born-wired cell's `.text` cost is not measured here — phase A's context is that under the no-LTO/16-CGU profile even a dead-code deletion re-prices the crate by tens of percent, so B must measure its own cell change and expect re-pricing noise. Phase B is `ready`; its plan must re-read the code, because the unsafe baseline (380), the judge (TCG+icount default), the two-phase init and the new size baselines (273 209 B / 210 491 B) are its starting facts. No later phase changes status: C stays blocked on B, D on C, E on D.

### Questions the reassessments must answer

- A to B: does `Platform::Algorithm` still have a production reader? If B keeps `Box<dyn SchedulingAlgorithm>`, does the associated type stay, move or go? Does the `.text` cost of a born-wired cell stay near zero?
- B to C: what did the cell change cost in `.text` and in the kernel-entry rows? Does a test now state its scheduler without a global patch?
- C to D: is a typed test platform worth the measured cost? Is a second consumer, such as another arch or a test that cannot state its platform, now present?
- D to E: which `Dyn*` types remain, and which phase removes each?

## Dyn scaffolding register

A `Dyn*` wrapper exists only while a phase needs it. Each entry names the phase that adds it and the phase that removes it. A phase cannot reach V with an entry that has no removal phase. The register is empty today.

| Type | Added in | Removed in | Production callers at removal |
|---|---|---|---|
| (none) | | | |

## Decisions and todos tied to this roadmap

- Performance budget numbers: restated in each plan. The PR #219 record `docs/decisions/static-dispatch-budget.md` is a reference and is not on `main`.
- Reference from PR #219 that may return in later phases: the decisions `keep-hexagonal-ports-dyn`, `keep-unwired-pluggable-strategies`, `static-dispatch-lto` and `static-dispatch-irqcell-mechanism`. A phase that needs one re-creates it and cites the source. `static-dispatch-lto` was re-created on `main` in PR #224's review round 3 (2026-12-15), updated with the measured re-pricing facts.
