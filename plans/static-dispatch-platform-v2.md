# Static Dispatch Platform v2 — measure first, change one type at a time

> **Status:** planned (2026-12-10), DRAFT for maintainer approval. Written against `main@1b76b1d`. Nothing in this plan is built yet.
> **Origin:** the review rounds of PR #216 (`plans/static-dispatch-platform.md`, branch `claude/funny-ritchie-uy1kze`, head `b1e1137`). That attempt delivered the design but a kernel-entry regression with no confirmed cause. This plan keeps the design goal and changes the method.
> **Evidence base:** `plans/static-dispatch-platform-impl.md` on the PR #216 head (M0 probe, M3, M6, Review rounds 1 and 2, friction log), `docs/todo/recover-kernel-entry-regression.md`, `docs/rationale/pit-lapic-calibration.md`, `xtask/tcgprof/README.md` (all on that head), the three PR reviews, `docs/architecture/design-review-checklist.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first (`scheduling-and-interrupts.md`, `486-baseline.md`, `syscall-edge.md`, `boot-media-and-harness.md`). Load `design-review` before S2 and `record-unsafe-or-baseline-raise` before any `unsafe` token changes.

## Goal

A. **Design (primary).** Replace boot-time `dyn` injection by compile-time wiring: `KConfig` becomes a `Platform` trait, the scheduler is `Scheduler<A, W>`, the kernel and its helpers are generic over `Platform`, and arch handlers reach the kernel through one erased context. Every step is a single, bisectable commit.
B. **Performance (constraint, not promise).** No step may regress a kernel-entry row or grow the release `.text` beyond the budgets below. A gain is claimed only when it exceeds the measured noise floor on the performance authority (see Design, "Performance authority").
C. **Measurement foundation.** Land a trustworthy A/B tool and a KVM-capable x86_64 boot as a separate, earlier PR, so no later step is judged by an ad-hoc protocol.

Unchanged: the ABI, `system/`, `protocol/*`, the 486 feature floor, `kernel/` depending only on `system`, no third-party dependency. The only new `unsafe` is the erased-context cast of S4, through `record-unsafe-or-baseline-raise`.

## Lessons from PR #216 and how this plan applies them

Each lesson names the evidence; each row names the plan element that answers it.

| # | What happened in PR #216 | Evidence | Answer in this plan |
|---|---|---|---|
| L1 | The performance premise rested on TCG numbers. TCG prices an indirect call far above hardware (the M0 probe read ~17 ns/hop; a 486 `call [mem]` costs a few cycles more than `call`). Under KVM the whole effect shrank to the ±12 % noise floor, and even P1's gain (+8 % `yield`) is inside it. | impl M0 probe; KVM A/B table, Review round 2 | M0 makes KVM (+ a deterministic icount mode if it works) the performance authority and TCG a functional-only venue. The perf goal is a constraint (Goal B), not a promise. |
| L2 | Performance and design were bundled in one goal. Only P1 (scheduler hops) and P4 (mask hops) had a performance rationale. P2/P3 (`Kernel<P>`, locator) are design work with no measured gain, yet carried the whole regression risk. | plan "Today"; M6 | The plan has two tracks: S1–S3 design with a flatness gate; S4–S6 flips that need a measured reason each. |
| L3 | P2 and P3 landed as one commit because a generic `Kernel<P>` cannot coexist with the non-generic `kernel()`. The plan did not spike this, so the regression sat in an unbisectable 1 000-line commit and needed four ablation rounds. | impl "P2 and P3 land as one commit"; Review round 1 | S3 uses a `DynPlatform` shim so `Kernel<P>` becomes generic while the locator stays concrete. M0 spikes this on a throwaway branch before the plan is approved as buildable. Every step compiles alone; "combine two steps" is a stop-and-replan event, not a deviation. |
| L4 | Measurement was a separate milestone after the change (M6). The regression was found after the commit, then chased. | plan M5–M6 | Every step records its A/B in the same step, before the next step starts. A regression stops the plan (stop rule). |
| L5 | The measurement tool did not exist: ad-hoc chain scripts in `/tmp`, a host boost that doubled control rows twice, KVM could not boot (PIT calibration), a stale-record picker moved a checked-in bench file. ~3 h lost to tooling. | friction log M6, REV, REV2 | M0 builds `cargo xtask bench-ab` and the KVM knob first, and lands them as their own PR with the calibration fix. |
| L6 | The noise floor was learned late (±12 % under KVM from 1 ms quantization, one boot per kernel). Effects of 10 % could not be judged. | KVM table | M0 measures the floor with an A/A run (same kernel twice) and lengthens bench windows so quantization is ≤ 1 %. A claim needs ≥ 3 boots per kernel and the median beyond the A/A floor. |
| L7 | Candidates were named, then tested one by one after merge-ready. The most informative evidence (the M0 probe) came first and was the only clean one. | M0 probe vs Review round 1 | M0 runs a throwaway probe per candidate; only candidates with a native, above-floor effect become flip steps. |
| L8 | Size grew +20 KB (+7.9 %) on x86_32 with attribution impossible across renamed symbols. | M3, M6 size tables | Per-step `size -A` budget (below) and a `cargo xtask`-recorded table, so the step that grows is known. |
| L9 | Claims were stronger than evidence ("does not reproduce", "locates the cost") and needed three reviews to fix. | reviews 1–3 | Claim vocabulary in Design: a result is "above floor", "within floor" or "inconclusive". Nothing else. |
| L10 | Evidence lived in `/tmp` and `/home/...` and could not be re-run. | impl log paths | Tools and raw records the claim depends on are committed (`xtask/`, `benchmarks/`), or the claim is dropped. |

## Today

- **Unverified:** that vtable hops cost anything measurable natively. PR #216's only native data (x86_64 KVM, one boot per kernel, floor ±12 %): `yield` M0 3.03 M, P1 3.28 M (+8 %), P3-only 3.42 M, M6 2.93 M (−10.7 % vs P1), final 2.91 M ops/s. M0 settles it with the probes of S0.3.
- **Unverified:** that `Kernel<DynPlatform>` can keep a concrete, non-erased locator while every internal type is generic over `P`, and that the existing `stub_kernel`-style tests survive with small edits (M0 spike).
- **Unverified:** that `-icount` (deterministic guest time) works with this harness and the LAPIC/PIT calibration. If it does, the guest instruction count per row becomes a deterministic gate; if not, KVM medians are the gate.
- **Unverified:** KVM on x86_32 (`qemu-system-i386 -accel kvm` running the 486-floor kernel). The previous round measured x86_64 only.
- Known from PR #216 (verified there, reused here as inputs, each re-checked by the step that depends on it):
  - P1 form (`Scheduler<A, W>`, `SchedulerWiring`, ZST `ProductionWiring`, no `noop()` two-phase init) compiles, passes `cargo xtask test`, and its TCG `yield` is +12.3 % (x86_64) / +15.7 % (x86_32) over M0 (commit `3d51f35`).
  - The erased locator alone (`0054c9d`, branch `experiment/p3-only`) runs at P1 speed under TCG.
  - A generic `Kernel<P>` with `ExecutionState` back on `&dyn Cpu` still regressed (`8017501`), so the cost is the genericization, not the removed `dyn Cpu`.
  - `ProductionWiring<P>`, `KernelContextSwitcher<P>`, `TaskFactory<E>` and the generic hosts were never varied separately.
  - M6 executes fewer guest TBs and bytes per syscall than P1 (37.5 vs 45.9 TB/op); the wall loss under TCG is not extra guest work.
  - PIT channel-2 calibration fails under KVM; the channel-0 read-back (`312d18c`) fixes it (527 696 vs 514 587 ticks/ms).
- Call-site counts at `main@1b76b1d`: 23 `dyn (Cpu|ElfArch|PortIo|SchedulingAlgorithm)` hits, five `&'static dyn For*` scheduler ports, four `kernel().maybe_resched()` arch sites, release profile `opt-level = 2`, no LTO (from the PR #216 M0 log; M0 re-runs the greps).

## Design

**Performance authority.** Gate verdicts come from, in order: (1) the icount guest-instruction count per bench row if M0 proves it works; (2) KVM medians of ≥ 3 alternating boots per kernel with an A/A-derived floor; (3) neither TCG wall time nor one-boot numbers. TCG stays the functional venue (`cargo xtask test`). Real hardware stays an open claim ("Not verified" in every PR) until the x86_32 checklist runs.

**Claim vocabulary.** `above floor` (|Δ| > A/A floor, ≥ 3 boots), `within floor`, `inconclusive` (floor larger than the effect asked about). A PR body, impl log or todo uses only these words for a performance result.

**Budgets.** Per step: no kernel-entry row (`yield`, `alloc`, `alloc_cached` ≥ 4097) below the A/A floor; release `.text` growth ≤ 1 % on either arch. Cumulative: `.text` ≤ +3 %, and ≥ 90 % of the growth attributed to named monomorphs or recorded as codegen re-pricing with section totals. A budget miss stops the plan (stop rule).

**Stop rule.** If a step breaks a budget, do not start the next step. Revert the step or bisect it into smaller commits (one type per commit), re-measure, and record the finding. A step that cannot be split smaller than a budget miss is a plan defect: stop and ask.

**Shape.**

- `trait Platform { type Cpu; type ElfArch; type PortIo; type Algorithm; const PORT_POOL; }`, one impl per arch (as M4 of PR #216, `91f8c41`).
- `Scheduler<A: SchedulingAlgorithm, W: SchedulerWiring>` with one `SchedulerWiring` trait carrying the five port types (as P1, `3d51f35`); `ActiveScheduler<P>` in the kernel crate.
- **`DynPlatform` (kernel crate).** A `Platform` whose associated types are forwarding wrappers over `&'static dyn Cpu`/`ElfArch`/`PortIo` and a boxed algorithm. With it `Kernel<DynPlatform>` is today's behaviour expressed generically, and `kernel()` can name `Kernel<DynPlatform>` directly, so S3 needs no erased cast, no new `unsafe` and no SCHED_CTX slot. Flipping an arch from `DynPlatform` to its own `Platform` (S4) is where the erased context becomes necessary (kernel code can no longer name `P`).
- **One associated type per flip commit** in S4 (Algorithm, Cpu, ElfArch, PortIo in that order), each followed by its A/B, so the culprit of any regression is the last commit.
- Hot path rule for generics: monomorphized dispatch roots (`handle_syscall`, scheduler `step`) keep an explicit inline decision; a generic function with a body over ~1 KB gets a thin generic shell over a non-generic or `#[inline(never)]` core. The decision is made per function and recorded with its A/B, not blanket.
- Stays `dyn`: `lifecycle/` ports, `mailbox_manager`/`ipc_manager` ports, `timer_handler`, `ForGroupMemory`, `Box<dyn Future>`, `KernelOutput` (`docs/decisions/keep-hexagonal-ports-dyn.md`).
- P4 (interrupt-mask seam, LTO) stays a separate plan and is decided by S0.3's mask probe.

**Decisions to record at M0:** `bench-performance-authority` (icount vs KVM medians), `static-dispatch-flip-policy` (flip a cold-port type only if neutral and uniformity is wanted), reuse `static-dispatch-lto` and `keep-hexagonal-ports-dyn` from PR #216 (cherry-picked).

## Milestones

### M0 — measurement foundation and probes (own PR, lands before any refactor)

1. **Cherry-pick the foundation commits from PR #216** as a PR with no kernel behaviour change except the calibration: `a86422c` (skill-smoke git env), `72a796a` (shared-session prompt anchor), `f223af8` (tcgprof), `312d18c` (PIT channel-0 calibration, its rationale and `arch/x86_64` unsafe ratchet 38→36), plus the harness-doc facts of `301adcf`. Re-run the gate on the new base; if the calibration review question (stale first latch read) is still open, answer it in this PR.
2. **A real accel knob.** Replace the PATH shim by a harness option (`ROSX_QEMU_ACCEL=kvm|tcg` read by `tests-integration`), which aborts instead of falling back and records the QEMU command line in the bench record header.
3. **`cargo xtask bench-ab <elf>...`.** Boots the given kernels alternately, ≥ 3 rounds, same disk, same window; reads the pure-user `alloc_cached` ≤ 2048 rows as window controls and invalidates a window whose controls drift > 3 %; prints medians, percent differences, the floor and the verdict word of the claim vocabulary; writes the record under `benchmarks/` (never picks a record by `ls -t`). `bench-ab A A` is the A/A calibration and is run first.
4. **Bench resolution.** Lengthen `apps/bench` windows so `Syscall::now()` ms quantization is ≤ 1 % at KVM speed; keep the TCG sizes working.
5. **icount spike.** Boot with `-icount shift=0,sleep=off` (TCG) and decide whether bench rows become a deterministic function of guest instructions. Record the decision `bench-performance-authority`.
6. **Baselines on `main`.** Both arches where KVM allows (x86_32 KVM is unverified; if it fails record why and use icount/TCG for x86_32), A/A floor, release `size -A` both arches. Values with commit SHAs in the impl log.
7. **Candidate probes (throwaway, uncommitted, recorded).** For each candidate flip alone on `main`: (a) scheduler algorithm + five ports; (b) `GUARD_CPU` mask; (c) `Cpu` in `ExecutionState`/`Task::prepare_entry`; (d) `ElfArch`; (e) `PortIo`. Measure with `bench-ab`. A candidate is **in** if its gain is above floor on the authority, **out** otherwise (design-only).
8. **Spikes (throwaway branch).** (i) `Kernel<DynPlatform>` with a concrete `kernel()` compiles and the 1 100-line `kernel.rs` test module survives with only constructor edits; (ii) a per-step-compilable ordering of the S3 sub-commits exists (list it in the impl log). If (i) or (ii) fails, stop and rewrite S3 before approval.

Gate: `cargo xtask check`; `cargo xtask test`; `bench-ab main main` prints `within floor` on every row; the decisions, baselines, probe table and spike results are in the impl log; the foundation PR is green on CI.

### S1 — `trait Platform` over `KConfig`

`Platform` with four associated types and `PORT_POOL`, one impl per arch; `Kernel::new::<P>()` builds the same `&'static dyn` fields from `P::*::default()`; `KConfig` deleted (the shape of `91f8c41`). Boot seam only; docs (`disk-and-blockd.md` port-pool line) in the same commit.

Gate: `cargo xtask check`; `bench-ab main S1` verdict `within floor` on every row; size budget row recorded.

### S2 — static scheduler (only if probe 7a is **in**; otherwise design-only form below)

`Scheduler<A, W>`, `SchedulerWiring`, ZST `ProductionWiring`, `ActiveScheduler`, delete `SchedulerFactory`, `noop()` two-phase init and `KConfig`-era scheduler factory (the shape of `3d51f35`, cherry-picked and adapted). Scheduler tests: the M0 pins move with only wiring edits. If 7a is **out**, still land it as a design change (it removes the two-phase init and the factory), with the same flatness gate; its claim is then "within floor", not a gain.

Gate: `cargo xtask check`; `cargo xtask test`; `bench-ab S1 S2` verdict recorded per row; size budget.

### S3 — generic kernel over `DynPlatform`, one type per commit

Sub-steps, each its own commit with its own `bench-ab` (order fixed by the M0 spike):
- S3a `ExecutionState<C>`; S3b `TaskFactory<E>` and the five `elf/mod.rs` functions (`impl ElfArch`); S3c `PortAccess<P>`; S3d `ProductionWiring<P>` and `KernelContextSwitcher<P>`; S3e `handle_syscall<P>` and the six `hosts.rs` structs; S3f `Kernel<P>` and `kernel_services` generic, `kernel()` returns `&mut Kernel<DynPlatform>`.
- The arch crates still instantiate `DynPlatform`; behaviour is identical to S2.

Gate (each sub-step): `cargo xtask check`; unit suite; `bench-ab prev this` verdict recorded. **This milestone is where PR #216's regression is expected to reappear if it lives in the genericization.** The first sub-step that is not `within floor` stops the plan (stop rule): bisect it with the inline policy from Design (thin shell over cold core), re-measure, and record before continuing.

### S4 — flip the arch to its own `Platform`, one associated type per commit (only candidates marked **in** at M0.7, plus uniformity flips by policy)

Introduce the erased context (`KERNEL_CTX` slot, `kernel::<P>()`, the shape of `b6123d9`'s locator without the genericization) in S4a with its `unsafe` record; then S4b Algorithm, S4c Cpu, S4d ElfArch, S4e PortIo, each flipping `type X = DynX` to the arch type. The arch timer handlers and `maybe_resched` sites move to the context in S4a; delete `docs/todo/arch-timer-handlers-reach-the-kernel-through-two-globals.md` there.

Gate (each): `cargo xtask check` (including `check-arch`, `check-isa`); `cargo xtask test`; `[IRQGUARD]` silent; `bench-ab prev this`. A flip with a result `within floor` and no design reason is skipped and recorded, not forced.

### S5 — recorded decision on P4

If probe 7b is **in** and the flips of S4 left a native effect above floor on the allocator rows, write the P4 plan; otherwise write `docs/todo/route-the-interrupt-mask-through-a-statically-dispatched-cpu.md` with the probe numbers.

Gate: the todo or the new plan exists; `cargo xtask check`.

### V — merge evidence

`cargo xtask verify` through `xtask-verify` on the final head. The PR body carries one table: each step, its commit SHA, `bench-ab` verdict per kernel-entry row, `.text` delta on both arches, and the verdict words only. No result is written as "does not reproduce" or "locates"; an `inconclusive` row says so. `Not verified` lists real hardware and every arch/accel combination not run.

## Out of scope

- LTO, `codegen-units = 1` and text-region ordering: `docs/decisions/static-dispatch-lto.md`; reopening is a maintainer call after S4.
- A runtime scheduler-selection layer: `docs/todo/runtime-scheduler-selection-layer.md`.
- The remaining boot stalls under KVM: `docs/todo/chase-the-remaining-boot-stalls-under-kvm.md` (from PR #216, cherry-picked with M0).
- Hexagonal ports in `lifecycle/` and `ipc/*`, `Box<dyn Future>`, `KernelOutput`: `docs/decisions/keep-hexagonal-ports-dyn.md`.
- Real-hardware performance: open until the x86_32 hardware checklist runs.
