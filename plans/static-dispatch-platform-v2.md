# Static Dispatch Platform v2 — a clean design, built one type at a time, with a priced performance budget

> **Status:** planned (2026-12-10), DRAFT for maintainer approval. Written against `main@de9a630`. Nothing in this plan is built yet.
> **Origin:** the review rounds of PR #216 (`plans/static-dispatch-platform.md`, branch `claude/funny-ritchie-uy1kze`, head `b1e1137`), which is abandoned. That attempt delivered the design with a kernel-entry regression of unconfirmed cause. This plan restarts from `main` and keeps the design goal. PR #216 is a reference for ideas and for failure modes only; none of its commits is cherry-picked, and none of its numbers is a baseline.
> **Evidence base:** `plans/static-dispatch-platform-impl.md` on the PR #216 head (M0 probe, M3, M6, Review rounds 1 and 2, friction log), its three PR reviews, `docs/rationale/pit-lapic-calibration.md`, `xtask/tcgprof/README.md` (both on `main` since PR #217), `docs/architecture/design-review-checklist.md`, `docs/architecture/scheduling-and-interrupts.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first (`scheduling-and-interrupts.md`, `486-baseline.md`, `syscall-edge.md`, `boot-media-and-harness.md`). Load `design-review` before S1 and `record-unsafe-or-baseline-raise` before any `unsafe` token changes.

## Goal

A. **Design and ergonomics first.** Replace boot-time `dyn` injection by compile-time wiring, so that a wrong wiring is a compile error and tests state their platform as a type:
   1. `KConfig` becomes a `Platform` trait, implemented once per arch.
   2. The scheduler is `Scheduler<A, W>`; the two-phase `noop()`-then-replace init and the scheduler factory disappear.
   3. The kernel, its task factory, the ELF loader, the port access and the syscall hosts are generic over `Platform`; no `&dyn Cpu`, `&dyn ElfArch` or `&dyn PortIo` field is left in the kernel struct graph.
   4. Arch handlers reach the kernel through one registered, erased context instead of `KERNEL_PTR` and a second global.
   5. Unit tests build a `TestPlatform` type instead of patching globals.
B. **Performance is a priced budget, not a promise.** The design is worth its cost up to a stated budget (Design, "Budget"). A native gain is welcome and not required; "no measurable gain, design improved" is a good result. A cost beyond the budget goes to the maintainer with numbers; it is not hidden and not silently accepted.
C. **Trustworthy measurement.** Every claim about speed or size comes from one tool, run in the same step that makes the change.

Unchanged: the ABI, `system/`, `protocol/*`, the 486 feature floor, `kernel/` depending only on `system`, no third-party dependency. The only new `unsafe` is the erased-context cast of S4, through `record-unsafe-or-baseline-raise`.

## Lessons from PR #216 and how this plan applies them

| # | What happened in PR #216 | Evidence | Answer in this plan |
|---|---|---|---|
| L1 | The speed premise rested on TCG numbers. TCG prices indirect calls far above hardware. Under KVM the whole effect shrank into the ±12 % noise floor; even the scheduler step's gain (+8 % `yield`) was inside it. | impl M0 probe; KVM table, Review round 2 | Speed is a constraint with a budget. KVM medians (plus icount if it works) judge it; TCG is a functional venue only. |
| L2 | Design and performance were one goal. Only the scheduler hops and the interrupt-mask hops had a speed argument; the generic `Kernel<P>` and the locator did not, yet carried all the regression risk. | plan "Today"; M6 | Design steps (S1–S4) are justified by design and gated by the budget. No step needs a speed argument to land. |
| L3 | Two steps landed as one 1 000-line commit, because a generic `Kernel<P>` cannot coexist with the non-generic `kernel()`. The plan had not spiked it. The regression could not be bisected. | impl "P2 and P3 land as one commit"; Review round 1 | S3 uses a `DynPlatform` shim so every type becomes generic one commit at a time while `kernel()` stays concrete. M0 spikes it before approval. "Combine two steps" is a stop-and-replan event. |
| L4 | Measurement was a later milestone. The regression was found after the change, then chased through four ablations. | M5–M6 | Each step records its A/B in the step that makes the change, before the next step starts. |
| L5 | The tooling did not exist: ad-hoc scripts in `/tmp`, a host clock boost that doubled control rows twice, KVM could not boot, a record picker moved a checked-in file. About 3 hours lost. | friction log | KVM boot and the profiler are on `main` (PR #217). M0 builds the A/B tool and the accel knob before any refactor commit. |
| L6 | The noise floor was learned late: ±12 % under KVM from 1 ms quantization and one boot per kernel. | KVM table | M0 measures the floor with an A/A run and lengthens bench windows so quantization is ≤ 1 %. A claim needs ≥ 3 boots per kernel. |
| L7 | Claims ran ahead of evidence ("does not reproduce", "locates the cost"). Evidence lived in `/tmp` and could not be re-run. | reviews 1–3 | Fixed claim vocabulary (Design). Every tool a claim depends on is committed. |
| L8 | Size grew +20 KB (+7.9 %) on x86_32; attribution failed because mangling renames symbols. | M3, M6 | Per-step `size -A` row and a cumulative budget; each step's growth is known. |

## Today

All numbers from PR #216 are **historical inputs, not baselines**. M0 re-records every number on `main@de9a630`.

- **Unverified:** that `Kernel<DynPlatform>` can keep a concrete, non-erased `kernel()` while every internal type is generic over `P`, and that the `stub_kernel`-style tests (`kernel/src/kernel.rs` test module) survive with constructor edits only (M0 spike).
- **Unverified:** that `-icount` (deterministic guest time) works with this harness and the LAPIC/PIT calibration of PR #217. If it does, guest instruction count per bench row is a deterministic gate; if not, KVM medians are the gate.
- **Unverified:** KVM on x86_32 (`qemu-system-i386 -accel kvm` with the 486-floor kernel). PR #216 measured x86_64 only.
- **Unverified:** the noise floor after longer bench windows and ≥ 3 boots per kernel.
- On `main` now (PR #217): the PIT channel-0 LAPIC calibration (the kernel boots under KVM; ~2–3 s boot stalls remain, `docs/todo/chase-the-remaining-boot-stalls-under-kvm.md`), `xtask/tcgprof/` (exec-log profiler and the `-accel` PATH shim), the shared-session prompt anchor, the skill-smoke git-env fix.
- **Not on `main`:** an accel knob in the harness (the shim is a PATH hack), a bench A/B tool, bench windows long enough for KVM speed, an icount decision.
- Current code facts, to re-grep at M0: `KConfig` runtime struct with `&'static dyn Cpu/ElfArch/PortIo` and `scheduler_factory`; `Scheduler` holds `Box<dyn SchedulingAlgorithm + Send>` and five `&'static dyn For*` ports; `SchedulerPorts::noop()` replaced in `Kernel::new`; `KERNEL_PTR` and `KERNEL_SERVICES` as non-generic globals; four `kernel().maybe_resched()` arch sites; `GUARD_CPU` for the interrupt mask; release profile `opt-level = 2`, no LTO.
- Inputs from PR #216, to be re-derived, not trusted:
  - a `SchedulerWiring` trait with the five port types as associated types and a ZST production bundle compiled and passed the suites;
  - an erased `*mut ()` locator alone ran at the speed of the step before it;
  - a generic `Kernel<P>` with `ExecutionState` back on `&dyn Cpu` still regressed under TCG, so the cost sat in the genericization, not in the removed `dyn`;
  - the generic kernel executed fewer guest TBs and bytes per syscall, so the TCG wall loss was not extra guest work;
  - a Rust static whose type names `P` is rejected (E0401) and is shared across monomorphizations, so a per-`P` cell needs an erased slot.

## Design

**Performance authority.** Verdicts come from, in order: (1) icount guest-instruction counts per bench row, if M0 proves them deterministic; (2) KVM medians of ≥ 3 alternating boots per kernel against an A/A-derived floor; never (3) TCG wall time or a single boot. TCG remains the functional venue (`cargo xtask test`). Real hardware stays an open claim ("Not verified" in every PR) until the x86_32 hardware checklist runs.

**Claim vocabulary.** A performance result is `above floor`, `within floor` or `inconclusive`. Nothing else. A PR body, impl log or todo uses only these words.

**Budget (proposed, for the maintainer to confirm or change at approval).**

- Per step: no kernel-entry row (`yield`, `alloc`, `alloc_cached` ≥ 4097) worse than `max(A/A floor, 3 %)`; release `.text` growth ≤ 1.5 % on either arch.
- Cumulative at V: kernel-entry rows ≤ 5 % worse than the M0 baseline; `.text` ≤ +5 % on either arch. These numbers price "acceptable" for the design in Goal A.
- A step that misses its limit does not start the next step. The agent bisects it into smaller commits, applies the inline policy below, re-measures, and then either stays inside the limit or **asks the maintainer** with the table: accept as the price of the design, or change the design. The agent never decides this alone.
- A gain above floor is recorded and not required.

**Shape.**

- `trait Platform { type Cpu; type ElfArch; type PortIo; type Algorithm; const PORT_POOL; }`, one impl per arch.
- `Scheduler<A: SchedulingAlgorithm, W: SchedulerWiring>`; one `SchedulerWiring` trait with the five port types as associated types; a ZST production wiring over `kernel_ports.rs`; tests supply their own. `ActiveScheduler<P>` is the kernel-crate alias.
- **`DynPlatform` (kernel crate).** A `Platform` whose associated types are forwarding wrappers over `&'static dyn Cpu/ElfArch/PortIo` and a boxed algorithm. `Kernel<DynPlatform>` is today's behaviour expressed generically, so `kernel()` can name `Kernel<DynPlatform>` directly: S3 needs no erased cast, no new `unsafe` and no extra slot. Flipping an arch from `DynPlatform` to its own `Platform` (S4) is where the erased context appears, because kernel code can no longer name `P`.
- **One associated type per flip commit** in S4 (Algorithm, Cpu, ElfArch, PortIo), each followed by its A/B, so a regression names its commit. Flips land by default: uniform static wiring is the design goal. A flip is skipped only if its A/B misses the budget and the maintainer decides so.
- **Inline policy.** Monomorphized dispatch roots (`handle_syscall`, the scheduler `step`) keep an explicit inline decision. A generic function with a body over about 1 KB gets a thin generic shell over a non-generic or `#[inline(never)]` core. The decision is per function and is recorded with its A/B, not applied blanket.
- Stays `dyn` (`docs/decisions/keep-hexagonal-ports-dyn.md`, to be re-created from the PR #216 text): `lifecycle/` ports, `mailbox_manager`/`ipc_manager` ports, `timer_handler`, `ForGroupMemory`, `Box<dyn Future>`, `KernelOutput`.
- The interrupt-mask seam (`GUARD_CPU`, `IrqCell`) is the one remaining global `dyn Cpu`. It is a design smell, but a clean fix needs either the Platform route or a link-time seam with `unsafe` and an LTO decision. It is S5: a decision with numbers, not a build step.

**Decisions to record at M0:** `bench-performance-authority` (icount or KVM medians), `static-dispatch-budget` (the numbers above as approved), `keep-hexagonal-ports-dyn`, `static-dispatch-lto` (default: no LTO), `static-dispatch-irqcell-mechanism` (default: the Platform route, open).

## Milestones

### M0 — remaining measurement tooling, fresh baselines and spikes (own PR, before any refactor)

Part 1 is done: PR #217 (calibration, profiler, harness fixes). Remaining:

1. **Harness accel knob.** `tests-integration` reads `ROSX_QEMU_ACCEL=kvm|tcg`, aborts instead of falling back, and writes the QEMU command line into the bench record header. The PATH shim of `xtask/tcgprof/` stays for the profiler only.
2. **`cargo xtask bench-ab <elf>...`.** Boots the given kernels alternately, ≥ 3 rounds, same disk, same window. Reads the pure-user `alloc_cached` ≤ 2048 rows as window controls and invalidates a window whose controls drift > 3 %. Prints medians, percent differences, the floor and one claim-vocabulary word per row. Writes its record under `benchmarks/`, picked by an explicit path, never by `ls -t`. `bench-ab main main` is the A/A calibration and runs first.
3. **Bench resolution.** Lengthen `apps/bench` windows so `Syscall::now()` quantization is ≤ 1 % at KVM speed. TCG sizes keep working.
4. **icount spike.** Boot with `-icount shift=0,sleep=off` and decide whether bench rows become a deterministic function of guest instructions. Record `bench-performance-authority`.
5. **Fresh baselines on `main@de9a630`.** x86_64 under KVM and x86_32 where KVM allows (otherwise icount or TCG, stated). A/A floor, release `size -A` for both arches, with commit SHAs, in the impl log.
6. **Spikes on a throwaway branch.** (i) `Kernel<DynPlatform>` with a concrete `kernel()` compiles and the kernel test module survives with only constructor edits. (ii) A per-commit-compilable order for the S3 sub-steps exists; write it in the impl log. If (i) or (ii) fails, stop and rewrite S3 before approval.
7. **Maintainer budget.** Put the Budget numbers to the maintainer with the measured floor and record the answer in `static-dispatch-budget`.

Gate: `cargo xtask check`; `cargo xtask test`; `bench-ab main main` prints `within floor` on every row; the decisions, baselines and spike results are in the impl log; CI green.

### S1 — `trait Platform` replaces `KConfig`

Four associated types and `PORT_POOL`, one impl per arch; `Kernel::new::<P>()` builds today's `&'static dyn` fields from the `P::*` types; `KConfig` and its statics are deleted. Boot seam only. Docs in the same commit (`disk-and-blockd.md` port-pool line, subsystem map).

Gate: `cargo xtask check`; `cargo xtask test`; `bench-ab main S1` recorded per row; size row recorded.

### S2 — static scheduler

`Scheduler<A, W>`, `SchedulerWiring`, ZST production wiring, `ActiveScheduler`; delete `SchedulerFactory`, the factory functions, `SchedulerPorts::noop()` and the two-phase init in `Kernel::new`. Scheduler tests move with only wiring edits; a test that cannot express its case through the new shape is recorded as a plan defect, not reshaped silently. Docs: `scheduling-and-interrupts.md`, the `AGENTS.md` pluggable-subsystem line.

Gate: `cargo xtask check`; `cargo xtask test`; `bench-ab S1 S2` recorded per row; size row; `FifoStrategy` keeps a production caller or the maintainer decides on its fate.

### S3 — generic kernel over `DynPlatform`, one type per commit

The order is fixed by M0.6: `ExecutionState<C>`; `TaskFactory<E>` and the five `elf/mod.rs` functions; `PortAccess<P>`; the production wiring and `KernelContextSwitcher<P>`; `handle_syscall<P>` and the six `hosts.rs` structs; `Kernel<P>` and `kernel_services`. Arch crates still instantiate `DynPlatform`; behaviour equals S2.

Gate (each sub-step): `cargo xtask check`; unit suite; `bench-ab prev this` recorded per row. If the genericization is where PR #216's regression lives, it appears here at one named commit. The first sub-step over its limit stops the plan (Budget).

### S4 — arch `Platform`, erased context, one associated type per commit

S4a: the erased context (`KERNEL_CTX` slot, `kernel::<P>()`), the arch handlers and `maybe_resched` sites move onto it, `docs/todo/arch-timer-handlers-reach-the-kernel-through-two-globals.md` is deleted, the `unsafe` record is written. If a per-`P` scheduler cell needs its own slot, record why. Then S4b Algorithm, S4c Cpu, S4d ElfArch, S4e PortIo: each flips `type X = DynX` to the arch type. All four land unless a flip misses the budget and the maintainer decides otherwise.

Gate (each): `cargo xtask check` (including `check-arch` and `check-isa`); `cargo xtask test`; `[IRQGUARD]` silent; `bench-ab prev this`.

### S5 — decision on the interrupt-mask seam

Write the decision with numbers from the allocator rows: the Platform route, a link-time seam, or leave `GUARD_CPU` as `dyn`. If the maintainer wants it built, it is its own plan (it needs the `unsafe` record and the LTO decision). Output: a decision record and, if built later, a plan.

Gate: the record exists; `cargo xtask check`.

### V — merge evidence

`cargo xtask verify` through `xtask-verify` on the final head. The PR body carries one table: each step, its commit SHA, the `bench-ab` verdict word per kernel-entry row, the `.text` delta on both arches, and the cumulative result against the Budget. `Not verified` lists real hardware and every arch/accel combination not run.

## Out of scope

- LTO, `codegen-units = 1` and text-region ordering: `docs/decisions/static-dispatch-lto.md` (created at M0); reopening is a maintainer call.
- A runtime scheduler-selection layer: `docs/todo/runtime-scheduler-selection-layer.md` (created at M0; the text exists on the PR #216 branch).
- Hexagonal ports in `lifecycle/` and `ipc/*`, `Box<dyn Future>`, `KernelOutput`: `docs/decisions/keep-hexagonal-ports-dyn.md`.
- Real-hardware performance: open until the x86_32 hardware checklist runs.
