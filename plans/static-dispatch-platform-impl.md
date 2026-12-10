# Static Dispatch Platform — implementation evidence log

Parent document: `plans/static-dispatch-platform.md`. Base: `main@1b76b1d`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The M0.2 scheduler tests live in `scheduler.rs`'s own `tests` module and use its existing `ports_ctx_and_tasks` / `ports_with_tasks` helpers rather than `SchedulerPorts::test_ports`: `FakeTaskManager` lives there and `test_ports` is `pub(super)` for `scheduler/mod.rs`, which already covers the factory route. The helpers build the same five-port bundle. The timer-order tests use `SchedulerPorts::new` because `test_ports` wires the no-op timer ports and the pin needs the recording ones.
- The M0.2 pin "the `elf/mod.rs` relocation path calls `apply_relocation` through a stub `ElfArch`" already exists on unchanged code: `elf::tests::load_into64_applies_relocations_against_the_destination` and `load_into32_applies_relocations_against_the_destination` assert the exact `(base, offset, info, addend)` the stub records, and `no_relocations_called_without_dynamic_segment` pins the negative. They take the arch as a plain `&mock`, so they survive the P2 `impl ElfArch` change unchanged. No new test added.
- M0.4, from the numbers below: **P4 does not run; the plan finishes at P3** and the deferral is recorded in `docs/todo/route-the-interrupt-mask-through-a-statically-dispatched-cpu.md`. The direct evidence is split by arch (x86_32 yield +4.76 %, x86_64 yield negative), and the allocator rows carry a build-to-build noise floor (±4…17 % on the large-block bands with no mechanism change) that swamps the ~17 ns/hop an indirect call can cost. `docs/architecture/486-baseline.md` and the `[IRQGUARD]` discipline price P4's unsafe seam and the deferred LTO decision above what this evidence pays for. The P1 change is measured against the same M0 baseline at M3; the todo carries the trigger to reopen P4 if an x86_32 row moves at or past 5 %.
- The M0 vtable measurement used a throwaway probe kernel (uncommitted): `Scheduler` held a concrete `MlfqStrategy` instead of `Box<dyn SchedulingAlgorithm + Send>` and `kernel_services::init`/`fifo_scheduler` were retargeted to match, deleting about nine vtable hops per `step` while leaving the five port hops in. A host-local probe test ran `bench yield` standalone. Nothing of it is committed; sizes, benches and the probe file all recorded here, then `git checkout` of the two files and `rm` of the probe test. The plan implied the baseline settles the question alone; a baseline cannot attribute cost, so a controlled A/B was added — recorded as a deviation of method, not of scope.

- P1 lands M1+M2 in one commit, against the plan's per-milestone split: the generic `Scheduler<A, W>` and the `Box<dyn>` form cannot coexist in one compiling crate — `KernelServices.scheduler` types the concrete alias, so `SchedulerPorts`, the factories, `SchedulerFactory` and the `KConfig` field all leave in the same head that types the alias, or some intermediate head fails the gate. The plan's escape "keep `KConfig.scheduler_factory` temporarily if the build needs it" does not resolve this: every commit must pass `cargo xtask check`, and the smallest compiling head is the whole swap. M3's measurements follow as their own commit.
- P1, plan deviation: `ActiveAlgorithm` is `MlfqStrategy` in **both** `cfg(test)` and production; the plan said `FifoStrategy` inside `cfg(test)`. `FifoStrategy::should_preempt` is unconditionally `true`, so the pinned `a_verdict_of_no_clears_the_intent_without_switching` cannot get a "no" verdict from a shared Fifo instance at all. `MlfqStrategy` expresses both verdicts deterministically: a fresh instance answers "yes" (`remaining_quantum = 0`, and `saturating_sub(1)` leaves `0 == 0`), and one `step()` later the loaded `QUANTA[0] = 2` answers "no". `wire_scheduler_for_tests()` replaces the shared cell with a fresh `MlfqStrategy` over `ProductionWiring`, so each consult test owns its quantum state and does not depend on run order.
- P1, checklist §1 "each production item has a caller that is not a test": `FifoStrategy` has no production caller after the factory route is deleted. It stays as the deferred product capability recorded in `docs/todo/runtime-scheduler-selection-layer.md`; its behaviour stays pinned by `fifo_step_*` pins (M0) and by `a_fifo_scheduler_over_the_production_wiring_wakes_blocked_tasks`. Deleting it would delete the capability the todo says the runtime-selection layer will re-adopt.

- P2 lands in two commits against the plan's M4/M5 split. M4 is `trait Platform` (four associated types + `PORT_POOL`), implemented once per arch on a unit struct, with `KConfig` deleted in the same commit rather than kept as a shim: `Kernel::new::<P>()` builds the `&'static dyn` fields from `P::Cpu/ElfArch/PortIo::default()` (all four HAL impls gained `#[derive(Default)]`), so the shim would only rename `KCONFIG` and the deletion keeps the tree compiling at the commit. The dyn fields survive until M5 exactly as M4 says. M5 makes `Kernel<P>`/`ExecutionState<C>`/`TaskFactory<E>`/the elf functions generic, moves `ActiveAlgorithm` onto `P::Algorithm`, and deletes the `&dyn` fields. The `platform.rs` file (new) replaces `kconfig.rs`; the subsystem map moves with it.

- P2 and P3 land as one commit against the plan's M4/M5 vs M7–M9 split: a generic `Kernel<P>` cannot compile while the non-generic `kernel()`/`KERNEL_PTR` exist, and the arch handlers that must name `P` need the locator. The scheduler cell cannot be a generic function-local static (Rust rejects a static whose type mentions `P`, `E0401`, and shares such statics across monomorphizations — both verified in `/tmp/opencode/genstatic*.rs`), and cannot be a `Kernel<P>` field or a `KernelServices` field (waker tests wake through the shared `ForWakingTasks` port with no kernel context): a second erased slot `SCHED_CTX` behind `scheduler::<P>()`. The `static-dispatch-locator-shape` decision is finalized with this shape; the fn-pointer form is rejected there.
- `request_resched` moves from the `kernel::kernel` free function to `Kernel<P>::request_resched()`: the two arch timer tails are its only callers, and retiring the global route is the `done when` of the two-globals todo deleted here.

- Review round 1 (`503b618`, kept): resolving the scheduler cell at construction keeps every locator invariant
  true — `SCHED_CTX` stays the one `scheduler::<P>()` rendezvous outside `Kernel<P>` and `KernelServices`, so the
  waker still wakes with no kernel context (the waker use case resolves the cell through `scheduler::<P>()` at
  registration); `Kernel::maybe_resched()` stays the only forced context-switch site; the two erased slots and
  their store-before-interrupts discipline are untouched. The review's measurement ablations (`96358e9`
  `#[inline(never)]` on the six domain `handle`s, `8017501` dyn-Cpu `ExecutionState`) are reverted at `bb1a467`
  because they measured neutral-to-worse; the revert restores the `503b618` code state exactly
  (`git diff 503b618 bb1a467 -- kernel/src` empty), so no invariant, decision or doc claim moves with it.
  Recovery of the entry cost is tracked in `docs/todo/recover-kernel-entry-regression.md`,
  not on the P4 mask-seam todo.

## Milestones

### M0 — pin the behaviour

**1. Call sites recorded (against `28cdf1d`, the plan commit).**

`rg 'dyn (Cpu|ElfArch|PortIo|SchedulingAlgorithm)' kernel/src arch` → 23 hits: `elf/mod.rs` five `&dyn ElfArch` parameters (82, 213, 249, 285, 336 — the five functions the plan counts); `scheduler.rs:102` `Box<dyn SchedulingAlgorithm + Send>`; `task.rs` `&dyn Cpu` in `prepare_entry` (218), `&'static dyn ElfArch` ×2 in `TaskFactory` (232, 238), `&'static dyn Cpu` in `idle` (271) and the `idle_entry` cast (335); `kernel.rs` `bus: &'static dyn PortIo` (38) and `cpu: &'static dyn Cpu` (46) plus three test-stub lines (376, 388, 392); `kconfig.rs` 7–9; `irq_guard.rs:94,96` `GUARD_CPU`; `state.rs:44,48` `ExecutionState.cpu`.

`rg "&'static dyn For" kernel/src arch` → the five `SchedulerPorts` fields and constructors (`scheduler.rs:52-56, 61-65, 88-89, 575, 585` — the plan cites line 62, drift, same fields), the six `lifecycle/mod.rs` ports (17–22), `ipc/mailbox_manager.rs` (19–20, 25–26, 31) and `ipc/ipc_manager.rs` (41, 264-269), `KernelServices.timer_handler` (`kernel_services.rs:85`). Beyond the plan's list, the same pattern also appears on cold paths in `kernel_services.rs` (`resched: &'static dyn ForRequestingResched` :24 and the waker/registrar/settler leaks in `init` :103-115), `task_stack.rs:30,34` and `lifecycle/adapters.rs:74,99-120`. All are ports of the same class the decision `keep-hexagonal-ports-dyn` keeps `dyn`; no hot-path site is missing from the plan's Today section, and no site contradicts it.

`rg 'kernel\(\)|services\(\)' arch` → exactly the four `kernel().maybe_resched()` sites the plan names (`arch/x86_64/src/cpu.rs:154`, `arch/x86_64/src/interrupts.rs:134`, `arch/x86_32/src/cpu.rs:100`, `arch/x86_32/src/interrupts.rs:262`); the other two hits are bootloader test names.

**2. Unit tests added against the unchanged code.** Edits: `kernel/src/scheduler/scheduler.rs` (five tests + one helper), `kernel/src/task.rs` (one test + `RecordingCpu`).

- `fifo_step_round_robins_ready_tasks_and_requeues_after_yield` — three `step()`s over two pushed tasks switch `[h1, h2, h1]` and leave both Ready: pins FIFO pick order and the yield→requeue round.
- `fifo_step_picks_a_woken_task_after_the_already_ready_one` — a requeued task keeps its place ahead of a task woken after it: pins the wake route into the queue.
- `mlfq_step_demotes_a_preempted_task_below_the_still_ready_one` — after `Yielded(h1, Preempted)`, `h2` is picked twice ahead of demoted `h1`: pins MLFQ pick order and demotion through `step`.
- `fifo_step_completes_expired_timer_futures_before_the_pick` / `mlfq_step_...` — the call log through one `step()` is exactly `["pop_expired", "complete", "switch"]`: pins timer expiry completion before the pick, for both strategies.
- `prepare_entry_sets_the_stack_pointer_from_the_cpu_and_readies_the_task` — a recording stub `Cpu` sees `initialize_stack(old_sp, entry, param, 0)` and the task comes back with the returned SP and `Ready`: pins `Task::prepare_entry`.

Gate for the tests: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → `PASS m0-check exit=0 head=28cdf1d175fc seconds=109 DIRTY-TREE` (DIRTY-TREE: the new tests were uncommitted; it is a pre-commit gate, not merge evidence). The six new tests show `ok` in `target/suite-logs/m0-check.log`. Proves: the behaviour the later phases must preserve is pinned and green on the unchanged kernel (only the wiring lines change later).

**Hook incident, first commit attempt.** The first `git commit` ran the `check` gate through the `skill-smoke` stage inside the pre-commit hook; that stage's fixture (`xtask/skill-smoke.sh`) inherits the hook's `GIT_DIR`/`GIT_INDEX_FILE`, so the fixture's `git init`/`git add`/`git commit`/`git checkout -b` acted on the real repository instead of its mktemp dir: two fixture commits (`base`, an empty `moved`) landed on the PR branch, branches `topic` and `feature-branch` were created on it, HEAD ended on `feature-branch`, and the local git identity became `smoke@example.invalid`. The plan-table stage then failed against the wrong repo and aborted the intended commit. Nothing was pushed; `origin/claude/funny-ritchie-uy1kze` stayed at `28cdf1d`, and the working tree was never rewritten. Recovery: backed up the three edited files, `git checkout -f` the PR branch, `git reset --hard 28cdf1d` (= the origin head), deleted the two fixture branches, set the local identity to `OpenCode <noreply@opencode.ai>`, restored the files (`git status` then showed exactly the three intended modifications). Root cause fixed in `xtask/skill-smoke.sh` in its own commit: the script now unsets the inherited `GIT_DIR`/`GIT_WORK_TREE`/`GIT_INDEX_FILE`/`GIT_PREFIX`/`GIT_QUARANTINE_PATH`/`GIT_OBJECT_DIRECTORY`/`GIT_ALTERNATE_OBJECT_DIRECTORIES`/`GIT_COMMON_DIR` before building its fixture. Verified by rerunning the script with `GIT_DIR=.git GIT_INDEX_FILE=.git/index` set: exit 0, HEAD unchanged, no branch pollution. Gate re-run with the fix and the tests: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check2 cargo xtask check` → `PASS m0-check2 exit=0 head=28cdf1d175fc seconds=31 DIRTY-TREE` (the earlier verdict does not stand across a gate change).

**3. Baselines recorded on both arches at `3fbb2e8` (clean tree).** Raw logs and record copies: `/tmp/opencode/pr216/` (`facts.log`, `size-x86_64.log`, `size-x86_32.log`, `bench-alloc-x86_64.log`, `bench-alloc-x86_32.log`, `sweep-x86_64.log`, `sweep-x86_32.log`, `m0_yield_probe.rs`, `m0-<tag>-*-*.log` probes, `m0-record-x86_64.txt`, `m0-record-x86_32.txt`, `probe-record-bench-x86_64-20261210-1055*.txt`).

Host: Linux 7.0.0-38-generic #38-Ubuntu SMP x86_64, 4 cores, Intel Core i5-8500 @ 3.00 GHz, KVM available; rustc 1.101.0-nightly (0abfedbc7 2026-10-02); QEMU 10.2.1 (Debian 1:10.2.1+ds-1ubuntu3.3).

Release kernel sections (`size -A`):

| Section | x86_64 | x86_32 |
|---|---:|---:|
| .text | 225 609 | 177 819 |
| .rodata | 9 989 | 8 149 |
| .data | 8 216 | 4 552 |
| .bss | 70 344 | 67 964 |
| .got (+plt) | 1 296 | 84 |
| .eh_frame(_hdr) | — | 68 |
| .comment | — | 148 |
| **Total** | **315 454** | **258 784** |

A clean rebuild of both arches after the probe reproduced 315 454 and 258 784 exactly (determinism control, `/tmp/opencode/pr216/rebuild-clean-{64,32}.log`).

`bench_allocator` (`--ignored`, `ROSX_KERNEL_ELF` absolute per `by-hand-env.sh`, `--test-threads=1`): x86_64 pass 50.74 s, x86_32 pass 51.23 s, exit 0 both, the no-`BAD-FREE` assertion included. Full sweeps recorded with `BENCH_RECORD=1` per arch (`benchmarks/bench-x86_64-20261210-104625.txt` x86_64 and `...-104755.txt` x86_32 — host-local like `plans/irq-mask-standardization-impl.md` does, not committed; copies in `/tmp/opencode/pr216/`). Headline rows:

| Row | x86_64 | x86_32 |
|---|---:|---:|
| alloc 16 B | 569 878 | 128 000 |
| alloc_cached 16 B–4 KiB | 5 825 422 | 2 824 827 |
| alloc_cached 1–4 MiB | 284 939 | 46 811 |
| alloc_churn mixed 256–1024 | 5 715 348 | 3 150 769 |
| yield voluntary | 409 600 | 301 176 |

**4. The vtable-cost claim (Unverified #1) settled by a controlled A/B at M0.** Protocol as `plans/irq-mask-standardization-impl.md` "Review remeasurement" does: quiet host before every boot (`quiet-host.sh`), `bench yield` standalone (app argument; best-of-reps inside the guest), three boots per tree per arch, one probe test file for both trees. Values are `ops_per_sec` from `bench.yield.best`; the guest timer reports in 10 ms quanta (≈76 ns/op on x86_32, ≈51 on x86_64).

| Arch | M0 tree (three runs, median) | probe tree (three runs, median) | Δ median |
|---|---|---|---|
| x86_64 | 409 600 · 409 600 · 409 600 → **409 600** | 384 000 · 385 505 · 385 505 → **385 505** | **−5.9 %** |
| x86_32 | 297 890 · 291 271 · 297 890 → **297 890** | 312 076 · 315 076 · 312 076 → **312 076** | **+4.76 %** |

The x86_32 sets do not overlap (M0 max 297 890 < probe min 312 076; the gap is two timer quanta); the x86_64 sets do not overlap either, in the negative direction. The same source change moving the same benchmark in opposite directions on the two arches shows codegen layout confounds any single-arch reading: on the x86_32 sweep rows the probe kernel also reproduced the yield gain (+4.6 %: 301 176 → 315 076) while its allocator small bands were byte-identical to M0 (5 825 422 and 2 824 827 on both trees) and its large-block bands moved −4.2 %/−17.1 % with no mechanism change — the allocator rows' own noise floor. The per-hop cost is therefore bounded by, not established from, the yield delta: ~151 ns ÷ ~9 hops ≈ 17 ns on x86_32, under the quantisation of any allocator row it could touch.

Probe-kernel sizes for the monomorphization-growth claim (Unverified #2, first data point): total 314 862 (x86_64, −592 B) and 257 920 (x86_32, −864 B) — removing the vtable and its `Box` shrank both kernels; the P2 `Platform` instantiation is a different shape and is measured at M5 against the table above.

**M0.4 decision.** P4 does not run: see the `Decisions taken` entry and `docs/todo/route-the-interrupt-mask-through-a-statically-dispatched-cpu.md`. The plan finishes at P3 unless the todo's trigger fires at M3/M6.

**M0 gate.** `cargo xtask check` green (`m0-check2`, above); the six new tests pass on the unchanged kernel (they are the only kernel change in `3fbb2e8`, and `3fbb2e8`'s check ran them); the baselines are in this file with their head SHA. All three Unverified claims: #1 settled above; #2 first data point above, settled per-phase by the size tables; #3 (stub_kernel tests survive `Kernel<P>`) stays with P2 as the plan says.

### P1 (M1–M2) — static scheduler

**What landed.** `Scheduler<A: SchedulingAlgorithm, W: SchedulerWiring>` replaces the `Box<dyn SchedulingAlgorithm>` + `SchedulerPorts` shape. `SchedulerWiring` (`scheduler/scheduler.rs`) is one trait with the five port types as associated types (each `+ ?Sized`, one accessor per port), per the plan's "not five type parameters". `ProductionWiring` (`kernel_ports.rs`) is the ZST bundle resolving them to the five existing ZST statics. `KernelServices.scheduler` holds `KernelCell<ActiveScheduler>`, `ActiveScheduler = Scheduler<MlfqStrategy, ProductionWiring>` (`scheduler/mod.rs`); the two-phase `noop()`-then-replace init is gone — `kernel_services::init` constructs the scheduler once with its final wiring, no reordering was needed because the ZST adapters only dereference `services()`/`kernel()` when a port method runs. Deleted: `SchedulerPorts` with `noop()`/`test_ports()`, `fifo_scheduler`/`mfq_scheduler`/`SchedulerFactory`, `KConfig.scheduler_factory` and both arch `main.rs` entries; `KernelServices.timer_handler` and `FutureRegistryTimerUseCase` (its only production user was the old port bundle) — `ForCompletingExpiredTimers` is now reached through the `KERNEL_TIMER_COMPLETION` static inside `ProductionWiring`, and `future/mod.rs`'s timer-port test drives that static directly. `Scheduler::run()` is an inherent impl on `ActiveScheduler`; `main_thread_run` calls it. `Scheduler::step` widened `pub(super)` → `pub(crate)`: the verdict test drives one round through the shared instance; `run()` remains its production caller.

**Tests.** The three deleted tests (`fifo_scheduler_factory_*`, `mfq_scheduler_factory_*`, `services_expose_timer_handler`) are replaced by three the plan's M2 asks for: `a_fifo_scheduler_over_the_production_wiring_wakes_blocked_tasks` and `an_mlfq_scheduler_over_the_production_wiring_wakes_blocked_tasks` (the wake path over the real wiring, one per strategy) and `the_scheduler_runs_against_exactly_the_wiring_it_receives` (an `MlfqStrategy` instance over a `GivenWiring` of recording ports, asserting the `step()` call sequence `now → pop_expired(4242) → idle Running → switch(idle)`). `scheduler/scheduler.rs`'s own test module keeps its own `Noop*` statics and a `FixedWiring` (its associated types are the `dyn` port traits — the test-only escape hatch the plan grants: "tests supply their own"); all 40-odd engine tests are unchanged apart from taking wiring instead of ports. The kernel.rs consult tests: the two "yes" tests now open with `wire_scheduler_for_tests()` so the first consult meets a fresh quantum-0 instance; `a_verdict_of_no_clears_the_intent_without_switching` reworks as decided above — after the stub install it marks `current` Ready, `push_task`s it, runs one `step()` (which loads `QUANTA[0] = 2`; with `StubCpu` the swap is a no-op and the returned task is the same task, `observe_task_stack` passes on a fresh stack), re-allows preemption (the switcher's return path forbids it), then consults: intent cleared, nothing stamped. `NoPreemptAlgorithm` and `install_never_preempting_scheduler` are deleted with the shared-cell constraint that made them necessary.

**Docs, same commit.** `docs/architecture/scheduling-and-interrupts.md` — the boot-pluggable paragraph rewritten for the compile-time choice; `AGENTS.md` — the pluggable-subsystem bullet now names `ActiveScheduler`; `docs/decisions/keep-hexagonal-ports-dyn.md` — the residual `dyn` set no longer lists the scheduler ports or `timer_handler`; `subsystem-map.tsv` gains `kernel/src/kconfig.rs → boot-media-and-harness.md 1` (the file the map left uncovered; the scheduler handle it used to carry is gone, what remains is the arch-handle bundle `Kernel::new` consumes).

**Design review (checklist §1, §2, §3, §7; §4 has no part — the commit adds no `unsafe`, the ratchet is unchanged and `check-style` confirms).** §1: the new dependency arrow points down — the scheduler owns `SchedulerWiring`, and `kernel_ports.rs` implements it (before, `kernel.rs` assembled `&'static dyn` ports for the scheduler to receive); `Scheduler<A, W>` names traits only; `SchedulerWiring` has one production implementation for the plan's own reason (the bundle replaces five vtables on the tick path; `ProductionWiring` is the production reason, test wirings the second). No default type parameters on `Scheduler`: the alias is the single pin, exactly what the plan asks. §2: no create/release path moved; `ForRetiringTasks` still routes to `handle_termination`, wakers still route through `SchedulerWakerUseCase`. §3: `step()` keeps its shape — same `SCHED_SECTION` IrqCell around the same work, one `should_preempt` per consult; complexity lines unchanged, cost claim is "static call instead of vtable call" and is measured at M3, not asserted here. §7: measurements follow in the next commit on both arches against the M0 table.

**Gate (commit head).** First run `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet p1-check cargo xtask check` → `FAIL p1-check exit=1 head=da4b008e988d seconds=1 DIRTY-TREE`: `check-style: comments: kernel/src/kernel.rs has 4, baseline allows 0` — two explanatory comment blocks added to the verdict test; the rule admits no comments outside unsafe-item docs (test code included), so they came out and their content lives in this file. Rerun: `suite.sh --no-quiet p1-check2 cargo xtask check` → `PASS p1-check2 exit=0 head=da4b008e988d seconds=20 DIRTY-TREE` (pre-commit gate over the working tree; DIRTY-TREE flags the uncommitted change itself, not a merge verdict). Kernel unit suite on the changed tree: `cargo test -p kernel -- --test-threads=1` → `710 passed; 0 failed`. Not run at this commit: the QEMU integration suites and the size/benchmark remeasurement — those are M3 and land next, before any merge claim.

### M3 — integration and measurement on both arches (at `3d51f35`)

**Gate.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet p1-test cargo xtask test` → `PASS p1-test exit=0 head=3d51f35675d5 seconds=183` — the QEMU integration suites on both arches plus the boot tests (`harness-pass`, `stage2-hdd-lba-x86_64`) on the committed P1 head. This is merge-grade evidence for the scheduler swap; the earlier `p1-check2` was the pre-commit gate only.

**Sizes, and the baseline first re-verified.** The `size -A` numbers at the head (raw logs `p1-size-*.log`):

| Section | x86_64 | Δ vs M0 | x86_32 | Δ vs M0 |
|---|---:|---:|---:|---:|
| .text | 268 825 | +43 216 | 207 099 | +29 280 |
| .rodata | 9 877 | −112 | 7 677 | −472 |
| .data | 7 720 | −496 | 4 276 | −276 |
| .bss | 70 328 | −16 | 67 956 | −8 |
| .got (+plt) | 1 288 | −8 | 72 | −12 |
| .eh_frame(_hdr) | — | — | 68 | 0 |
| .comment | — | — | 148 | 0 |
| **Total** | **358 038** | **+42 584 (+13.5 %)** | **287 296** | **+28 512 (+11.0 %)** |

The growth is large enough that the baseline itself was re-established before being cited: a fresh worktree of `3fbb2e8` with a cold, isolated target directory, built with the same `cargo xtask build` commands, reproduced 315 454 and 258 784 exactly (`/tmp/opencode/pr216/m0-rebuild.log`) — the P1 delta is real, not a build-flavor drift. Attribution at symbol granularity (`m0-syms.txt`/`p1-syms.txt`, sizes summed per demangled item): the mechanism itself is small — `Scheduler<MlfqStrategy, ProductionWiring>` emits +3 292 B new, `MlfqStrategy` out-of-line shrinks −1 382 B into it (its `should_preempt`/`on_task_start` now inline), the old `Scheduler` vtable shims vanish; that is ≈ +1.9 KB net. The rest is codegen re-decisions spread over unrelated generic instances the changed call graph re-priced: `alloc`'s BTreeMap machinery +6.6 KB (`NodeRef<Owned, TaskHandle, Vec<FutureHandle>>` alone +3 411 B, new `Box<LeafNode/InternalNode<…>>` glue +2.2 KB), `slab_heap::allocate/deallocate::<FreeListAllocator>` −3.2 KB re-emitted as `KernelSlabAllocator` methods +2.4 KB, the `services::init` closure +1 145 B (the scheduler construction inlines), the task-arena `GenerationalArena::add` +839 B, and a long ±0.5…1 KB tail. No single symbol explains the step; the shape is the "layout confounds single readings" pattern M0 documented, now in size. **The x86_32 cost, stated per checklist §7: +28 512 B of footprint (+11.0 %), entirely in `.text` (+29 280 B); no ISA cost — the 486 floor is untouched and `check-isa` is green.** Whether that footprint buys its keep is answered by the runtime rows below; P2's `Platform` instantiation is measured again at M5 and the LTO decision (`docs/decisions/static-dispatch-lto.md`) stays the counterweight if size becomes the binding constraint.

**bench_allocator** (`--ignored`, absolute `ROSX_KERNEL_ELF`, quiet-host gated): x86_64 pass 54.05 s, x86_32 pass 49.91 s, exit 0 both — the no-`BAD-FREE` assertion is inside the test (M0: 50.74 s / 51.23 s; host wall-clock through QEMU boot and record, so these carry host-side variance, not a guest claim).

**Full sweeps (`BENCH_RECORD=1`, per-stage `quiet-host.sh` gates, chain `chain-p1-bench.sh`).** Records carry `git_commit=3d51f35` (copies `/tmp/opencode/pr216/p1-record-x86_64.txt`, `p1-record-x86_32.txt`; the generated `benchmarks/bench-*` files were moved out of the tree after copying, same as M0). Against the M0 sweeps, headline rows:

| Row | M0 x86_64 → P1 | M0 x86_32 → P1 |
|---|---:|---:|
| yield voluntary | 409 600 → **459 901 (+12.3 %)** | 301 176 → **348 595 (+15.7 %)** |
| alloc 16 B | 569 878 → 609 637 (+7.0 %) | 128 000 → 128 000 (0 %) |
| alloc_cached 16 B–4 KiB | 5 825 422 → 5 825 422 (0 %) | 2 824 827 → 2 824 827 (0 %) |
| alloc_cached 1–4 MiB | 284 939 → 312 076 (+9.5 %) | 46 811 → 44 281 (−5.4 %) |
| alloc_churn mixed 256–1024 | 5 715 348 → 5 825 422 (+1.9 %) | 3 150 769 → 3 084 047 (−2.1 %) |

The x86_64 alloc bands sit at +4…11 %, the x86_32 large-block cached bands at −3…−5.4 % — both inside the ±4…17 % build-to-build band M0 measured with no mechanism change, and the small cached bands are byte-identical on both arches. The yield row is the one that moves out of the noise: **+12.3 % and +15.7 % on the two arches, same sign, with the x86_64 run leaving the 409 600 exact-quantum plateau entirely.** The M0 probe (algorithm concrete, nine port hops left in) had split signs and +4.76 %; the complete removal of all fourteen hops moves the same benchmark both arches agree on — the vtable cost M0 bounded is confirmed material, and M0's ~17 ns/hop stands as a floor, not an estimate.

**P4 trigger — fired.** `docs/todo/route-the-interrupt-mask-through-a-statically-dispatched-cpu.md`: "an x86_32 row moves at or past 5 % against the M0 baseline" — the yield row moved +15.7 %, so the condition is met at M3. Per the todo's own instruction P4 runs **as its own plan** (its unsafe record and the LTO decision are maintainer-approval items, and the Platform route it names as the mechanism to try first only exists after P2). This plan still finishes at P3; the firing is recorded in the todo and carried into the PR description as a flag for the maintainer.

### M4 — `trait Platform`, both arches, `KConfig` deleted

`kernel/src/platform/platform.rs` defines `trait Platform { type Cpu: Cpu + Default + 'static; type ElfArch: ElfArch + Default + 'static; type PortIo: PortIo + Default + 'static; type Algorithm: SchedulingAlgorithm + Default; const PORT_POOL: &'static [PortRange]; }`. The `'static` bounds were needed: `Kernel::new::<P>()` leaks `Box::new(P::Cpu::default())` into a `&'static dyn Cpu`, and an unbounded associated type does not meet the leak's lifetime requirement. `X86_64`, `X86_32`, `X86PortIo`, `X86_64ElfArch`, `X86_32ElfArch` each gained `#[derive(Default)]`; `MlfqStrategy`/`FifoStrategy` already had `Default`. `x86_64::main` implements `Platform for X8664Platform`, `x86_32::main` for `X8632Platform`, both with `Algorithm = MlfqStrategy` and `PORT_POOL = X86_PORT_POOL`; the `KCONFIG`/`CPU`/`ELF_ARCH`/`PORT_IO` statics and `kernel/src/kconfig.rs` are deleted. `Kernel` itself stays non-generic this commit — the four dyn fields are built from `P::*::default()` inside `Kernel::new::<P>` — so this commit changes the boot seam only. The unsafe ratchet fell 382→381 (the removed `unsafe impl Sync for KConfig`); baseline lowered with `--update-baseline`, no decision record needed (ratcheting down).

Design review (subsystem map updated: `kernel/src/platform/platform.rs` now points at `scheduling-and-interrupts.md` §1,7; the dead `kconfig.rs` map line is removed). §1 layers: `Platform` names only the four HAL traits plus `SchedulingAlgorithm`/`PortRange`, all same-crate kernel traits; it adds no upward or sideways dependency (`platform` → `scheduler::SchedulingAlgorithm` is intra-crate, and `scheduler` does not import `platform::platform`). §7 documents: the change is not a behavior change (the same concrete `MlfqStrategy` and the same `X86_PORT_POOL` are selected as before, just named through the trait), so no new benchmark is required this commit; M5's genericization carries the runtime claim and will be measured. `docs/architecture/disk-and-blockd.md` updated: `KConfig.port_pool` → `Platform::PORT_POOL`.

**Gate.** `suite.sh --no-quiet m4-check cargo xtask check` → `FAIL m4-check` on the ratchet (`unsafe: kernel dropped from 382 to 381`); fixed with `--update-baseline`, rerun `suite.sh --no-quiet m4-check2 cargo xtask check` → `PASS m4-check2 exit=0 head=d217eb67b099 seconds=15 DIRTY-TREE` (pre-commit). Both `cargo xtask build` arches and `cargo test -p kernel -- --test-threads=1` (`710 passed`) green on the changed tree. Not run this commit: the QEMU integration suites — M4 is a boot-seam-only change and the suites run at M6 with the generic `Kernel<P>`.

### M5 + P3 (combined) — generic `Kernel<P>`, the erased-context locator, arch wiring

**Plan deviation — why combined.** `Kernel<P>` cannot compile while the non-generic
`kernel()`/`KERNEL_PTR` exist (the summary's M5 finding): every `kernel()` call site inside
the generic kernel needs a `P` that the old locator cannot supply, and the arch handlers that
must call `kernel::<P>()` need the locator to exist. The smallest compiling head contains both
P2's genericization and P3's locator, so M5, M7 and M9 land as one change; M6 (measurement)
follows separately, as the plan asks.

**The locator (P3, finalized shape).** Two `KernelCell<*mut ()>` statics, not one struct of
function pointers:

- `KERNEL_CTX` (`kernel.rs`) — registered once by `Kernel::<P>::setup` (`self as *mut Self as
  *mut ()`); `kernel::<P>()` is the one erased cast back to `&'static mut Kernel<P>`.
- `SCHED_CTX` (`scheduler/mod.rs`) — the per-`P` scheduler cell (`ActiveScheduler<P> =
  Scheduler<P::Algorithm, ProductionWiring<P>>`), created on first use in `scheduler::<P>()`.
  It is deliberately *not* a field of `Kernel<P>` and *not* in `KernelServices`: `KernelServices`
  is `P`-free (286 `services()` sites unchanged) and a generic function-local static is rejected
  by Rust (`E0401`, verified in `/tmp/opencode/genstatic4.rs`, and shared across
  monomorphizations even when allowed, `genstatic.rs`). It is also not reachable through
  `kernel::<P>()`: unit tests wake tasks through the shared `ForWakingTasks` port with no stub
  kernel installed (`future/mod.rs notify_moves_waiters_to_ready`), so the cell must exist
  before any kernel context.
- Function pointers per arch were rejected: every kernel-internal consumer already knows `P`
  statically (hosts, ports, waker, retirer are generic), so a vtable would re-introduce exactly
  the indirection this plan removes. The decision file `static-dispatch-locator-shape` records
  the finalization.

**`unsafe` record (`new-unsafe.sh --block main`: 3 added / 3 removed token lines against the
merge base; the `kernel` count is 382 at this commit and 382 on `main` — **no net baseline raise**
across the PR, `git diff origin/main..HEAD -- xtask/style-baseline.txt` is empty. `91f8c41` had
lowered the ratchet to 381 when it deleted `unsafe impl Sync for KConfig`; this commit restores
it to 382 with the new scheduler-slot cast, which is a restore to the `main` value, not a raise,
so no raise record exists):**

- `kernel/src/kernel.rs:36` — `kernel::<P>()`: casts the erased `KERNEL_CTX` back to
  `&'static mut Kernel<P>`; replaces the identical old `kernel()` cast (removed), sound by
  one-`P`-per-binary + store-before-interrupts, `docs/rationale/erased-kernel-context.md`.
- `kernel/src/scheduler/mod.rs:35` — `scheduler::<P>()`: casts `SCHED_CTX` back to the
  `&'static KernelCell<ActiveScheduler<P>>` created on first use; this is the single token line
  the commit adds beyond the ones it removes.
- `kernel/src/task.rs:346` — `idle_entry::<P>`: recovers `&'static P::Cpu` from the pointer
  `TaskFactory::idle::<P>` stored in the task param; replaces the old dyn-Cpu cast (removed).

Removed `unsafe` lines (3): old `kernel()`, old `idle_entry` dyn cast, old `install_stub_kernel`
-era cast sites folded into the ctx store. The file ratchet was moved with
`cargo xtask check-style --update-baseline --allow-increase` at the commit (381→382 against the
parent), which review corrected to a no-op against `main`.

**What landed (P2 completion).** `Kernel<P: Platform>` holds `cpu: &'static P::Cpu`,
`TaskFactory<P::ElfArch>`, `PortAccess<P> { bus: &'static P::PortIo }`,
`ExecutionState<P::Cpu>` — no `&dyn Cpu/ElfArch/PortIo` anywhere in the kernel struct graph.
`ExecutionState<C: Cpu + 'static>`; `Task::prepare_entry(&impl Cpu)`; the five `elf/mod.rs`
functions take `&impl ElfArch`. `main_thread_run::<P>`, `task_wrapper::<P>`,
`elf_task_wrapper::<P>`, `idle_entry::<P>` are instantiated to fn pointers at build time
(the task param stays a raw `usize`; the idle `Box::into_raw` wrapper is gone).
`ProductionWiring<P>` (`kernel_ports.rs`) resolves the five associated types; only
`KernelContextSwitcher<P>`/`KernelTimeSource<P>` need `P` — timer expiry, task manager and
timer completion stay `P`-free ZSTs (they reach `services()`), and the now-unused
`KERNEL_CONTEXT_SWITCHER`/`KERNEL_TIME_SOURCE`/`KERNEL_TIMER_EXPIRY`/`KERNEL_TASK_MANAGER`
statics are deleted. `KernelServices` loses `scheduler`; the waker is
`SchedulerWakerUseCase<P>` registered by `Kernel::new::<P>` through the new
`FutureRegistry::set_wake_controller` (init's default is a `NoopWaker`; `cfg(test)` init
registers the `TestPlatform` waker so every `notify` test keeps waking).
`TaskLifecycle::production::<P>` builds `SchedulerRetirer<P>`; `handle_syscall<P>` and the six
hosts are generic with `PhantomData`; `kstatsd::main<P>`/`KernelKstatsHost<P>`; arch boot calls
`Kernel::<X8664Platform>::new()`/`::start()` and
`schedule_function(..., kstatsd::main::<X..Platform>, ...)`.

**`request_resched` (retires the two-globals todo).** The free `kernel::kernel::request_resched`
is deleted; `Kernel<P>::request_resched()` delegates to `services().resched`. The timer tails of
both arches now reach the kernel only through `kernel::<P>()` — the todo's "done when" list
holds (no `services()`/`kernel()` in the timer handlers; the flag owner is one; `maybe_resched`
is still the only forced context-switch site; the flag test passes), so
`docs/todo/arch-timer-handlers-reach-the-kernel-through-two-globals.md` is deleted here (M9).

**Tests.** `TestPlatform` (`kernel::tests`) over the existing `StubCpu`/`StubElfArch`/
`StubPortIo` (each now `Default`, shared as `pub(crate)` with the task.rs `FactoryPlatform` and
the scheduler/waker/kstatsd/syscall tests); `install_stub_kernel` registers
`Kernel<TestPlatform>` in `KERNEL_CTX`; `new_entrypoint_task` instantiates `task_wrapper::<TestPlatform>`.
The whole ~1,100-line test module keeps its shape — only `kernel()` → `kernel::<TestPlatform>()`
and the ctx store/teardown lines moved.

**Design review.** §1 layers: the new generic seams name traits only (`Platform` bounds);
no upward dependency (platform → scheduler::SchedulingAlgorithm is intra-crate, unchanged from
M4). The two erased casts are the whole new `unsafe` surface and are documented at their sites.
§2: no ownership change — the scheduler's identity is still owned by `scheduler/`; the locator
stores no state, it names it. §3: the cost claim of this phase is "zero-cost specialization +
no vtable on the arch boundary"; measured at M6, not asserted. §7: docs updated in this commit:
`scheduling-and-interrupts.md` (locator paragraph), `syscall-edge.md` (generic route),
`AGENTS.md` (kernel() invariant line), `static-dispatch-locator-shape` finalized.

**Gate (commit head).** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet
m5-check cargo xtask check` → `PASS m5-check exit=0 head=91f8c41f71c8 seconds=16 DIRTY-TREE`
(`target/suite-logs/m5-check.log`; run on the uncommitted genericization tree before the commit —
the stamped head is the then-HEAD `91f8c41`, the change was in the working tree, hence DIRTY-TREE —
and the tree committed as `b6123d9`); unit suite
`cargo test -p kernel -- --test-threads=1` → 710 passed. QEMU integration + sizes + benches: M6.

### M6 — sizes and benchmarks against M0

**Integration gate.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m6-test cargo xtask test`
→ `PASS m6-test exit=0 head=b6123d9ba676 seconds=179` (`target/suite-logs/m6-test.log`); `[IRQGUARD]` 0 hits in the log;
`rg 'services\(\)|kernel\(\)' arch` clean (M9 gate re-checked at this head); `maybe_resched` is still the only
forced context-switch site. `bench_allocator` passed both arches (51.77 s x86_64, 43.06 s x86_32, no BAD-FREE).

**Release sizes (section totals, `size -A`, all three plan heads).**

| arch | head | .text | Total | vs M0 | vs P1 |
|---|---|---|---|---|---|
| x86_64 | `3fbb2e8` (M0) | 225 609 | 315 454 | — | — |
| x86_64 | `3d51f35` (P1) | 268 825 | 358 038 | +42.6 KB | — |
| x86_64 | `b6123d9` (M6) | 257 081 | 346 942 | +31.5 KB (+10.0%) | −11.1 KB (−3.1%) |
| x86_32 | `3fbb2e8` (M0) | 177 819 | 258 784 | — | — |
| x86_32 | `3d51f35` (P1) | 207 099 | 287 296 | +28.5 KB | — |
| x86_32 | `b6123d9` (M6) | 198 171 | 279 124 | +20.3 KB (+7.9%) | −8.2 KB (−2.8%) |

The generic kernel is *smaller* than P1 on both arches: the dyn vtables and `&dyn` fields are gone and the
monomorphized set replaced them at a lower total. M0→M6 growth attributed by symbol aggregation to the
monomorphized entry set (`handle_syscall<Platform>` +2.8 KB x86_64, `Kernel::<P>::new`, `kstatsd::main<P>`,
`elf::load_into<E>`, `Scheduler<MlfqStrategy, ProductionWiring<P>>::run`, the six host `handle`s) plus codegen
re-pricing; exact per-symbol accounting across the genericization is impossible because name mangling renames
the joined symbols (the same limitation noted at M3).

**Benchmarks — first sweep superseded.** The `b6123d9` sweep chain at 13:56–14:03 UTC (records
`/tmp/opencode/pr216/m6-record-x86_*.txt`) moved *uniformly* +40…+102% on x86_64 and −8…−17% on x86_32 across
rows including ones that never enter the kernel. `apps/bench` times windows with `Syscall::now()` (ms ticks), and
the `alloc_cached` sizes ≤2048 rows are pure user-space (usrlib binner hit path, `usrlib` and `apps` are identical
M0→HEAD — `git diff --stat 3fbb2e8 HEAD -- apps usrlib system` empty). Those control rows doubling in the same
window proves the x86_64 window was host-boosted ~2×; cross-window comparison against the M0/P1 records is
therefore invalid and run1 is superseded.

**Benchmarks — same-window three-kernel A/B (the evidence).** Six sweeps in one quiet-host session
(14:14–14:24 UTC, `/tmp/opencode/pr216/chain-m6-ab.sh`, records `ab-{64,32}-{m0,p1,m6}.txt`, chain status
`ab-chain-status.txt`): each kernel ELF (M0 `3fbb2e8`, P1 `3d51f35`, M6 `b6123d9`, prebuilt; `apps`/`usrlib`/`system`
identical across the heads) booted through the current harness, order alternated per arch. Control rows:
`alloc_cached` ≤2048 and `alloc_churn` land within ±2% across all three kernels on x86_32 and on M0-vs-M6 on
x86_64 — the window is clean and the gate measurement is valid. Representative rows (all 22 rows of each suite
move the same way within ±2 pts):

| arch | row | M0 | P1 | M6 | M6 vs M0 | M6 vs P1 |
|---|---|---|---|---|---|---|
| x86_64 | alloc size=16 | 557 753 | 609 637 | 427 408 | −23.4% | −29.9% |
| x86_64 | alloc size=4096 | 534 987 | 582 542 | 418 314 | −21.8% | −28.2% |
| x86_64 | alloc size=524288 | 341 333 | 372 363 | 297 890 | −12.7% | −20.0% |
| x86_64 | alloc_cached size=16 | 5 825 422 | 5 461 333 | 5 825 422 | 0.0% | +6.7% |
| x86_64 | alloc_cached size=4097 | 512 000 | 512 000 | 365 714 | −28.6% | −28.6% |
| x86_64 | alloc_churn | 5 715 348 | 5 719 505 | 5 719 505 | +0.1% | 0.0% |
| x86_64 | yield | 418 314 | 446 836 | 312 076 | −25.4% | −30.2% |
| x86_32 | alloc size=16 | 124 878 | 131 282 | 108 936 | −12.8% | −17.0% |
| x86_32 | alloc size=4096 | 121 904 | 121 904 | 102 400 | −16.0% | −16.0% |
| x86_32 | alloc size=4194304 | 56 888 | 56 888 | 50 196 | −11.8% | −11.8% |
| x86_32 | alloc_cached size=16 | 2 849 391 | 2 813 186 | 2 824 827 | −0.9% | +0.4% |
| x86_32 | alloc_cached size=4097 | 98 461 | 96 603 | 86 779 | −11.9% | −10.2% |
| x86_32 | alloc_churn | 3 084 047 | 3 150 769 | 3 084 047 | 0.0% | −2.1% |
| x86_32 | yield | 297 890 | 334 367 | 257 003 | −13.7% | −23.1% |

`WARNING: threshold exceeded` — every `alloc` row, every `alloc_cached` row ≥4097 (the slab-miss path that pays
two syscalls per op) and `yield` exceed the 5% band on both arches at M6. The pattern is exact: **every row that
enters the kernel per operation is down 11–30% at M6; every pure user-space row is flat.** (On x86_64 the P1
boot's control rows ran ~−7% low, so the x86_64 M6-vs-P1 column overstates slightly; M6-vs-M0 is the clean read.)

**Attribution and disposition.** M0→P1 was flat-to-positive on these rows (−1…+12%), so the regression is
introduced by the combined M5+P3 commit `b6123d9`, not by P1/M4. It is reproducible across two independent
windows on x86_32 (run1 −8…−15%, A/B −11…−17% despite the window drift that inflated x86_64). Candidate
mechanisms, in order: the syscall route is now one big `handle_syscall::<P>` region with all six monomorphized
hosts inlined (under TCG the executed-code region re-prices the entry path, cf. M3); the `ExecutionState` layout
shift (thin `&'static C` for the field that was a fat dyn pair); per-step `SCHED_CTX` null-check + `KERNEL_CTX`
re-loads in the hot tail. Not fixed in this plan: perf follow-up belongs to P4 (its own plan, its own maintainer
items), whose trigger already fired at P1. Recorded in
`docs/todo/route-the-interrupt-mask-through-a-statically-dispatched-cpu.md` as P4 input and flagged in the PR
description. The plan's hypothesis "static dispatch makes the kernel faster" is NOT observed at `b6123d9`; the
measured effect of P2+P3 on kernel entry is negative and must be recovered in P4 before merge-worthy performance
claims are made (the merge is a maintainer call on this evidence).

**Superseded by Review round 1 (below): the three candidates were tested there, none is the cause, and the
recovery duty no longer sits on P4.**

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

First run: `FAIL verify exit=101 head=99a88baf8d40 seconds=151` — one failure,
`shell_background_cases_share_one_session`, a harness reset race (see the friction line
and the fix `72a796a`), not a kernel fault: the reset transcript shows the full `ps` table
ending at a prompt.
Merge evidence: `PASS verify-rerun exit=0 head=72a796a4c661 seconds=337`
(`target/suite-logs/verify-rerun.log` — the DIRTY-TREE flag covers only the two documents
of this commit, no code). 78 integration binaries across both arches, zero failures,
`shell_background` green on each arch, `[IRQGUARD]` 0 hits, `check-isa x86_32: kernel and
43 user ELFs are 486-clean`, boot-test stages green.

Suites named (and what was NOT run: nothing in the matrix was skipped): unit
(`cargo test -p kernel -- --test-threads=1` 710 passed; `cargo test -p usrlib` 47+3; rxfs in the gate),
`cargo xtask check` as the pre-commit hook on every commit of the series, QEMU integration on both arches
(`PASS m6-test exit=0 head=b6123d9ba676 seconds=179`, `[IRQGUARD]` 0 hits), `bench_allocator` both arches,
the six-sweep benchmark A/B (M6 entry), and `cargo xtask verify` above.

**Design-review questions (checklist "Review questions", answered against `main..99a88ba`).**

1. *Claims vs code.* `docs/architecture/scheduling-and-interrupts.md` (erased-context locator,
   `ActiveScheduler<P>`), `docs/architecture/syscall-edge.md` (`handle_syscall::<P>` route) and the
   `AGENTS.md` invariant line were rewritten in `b6123d9` and match the code: `rg 'kernel\(\)|KERNEL_PTR'
   kernel/src` is empty, the four arch consult sites call `kernel::<X86..Platform>()`, and the M6 entry keeps
   every performance claim honest (no "static dispatch is faster" claim survives — it is reported as not observed).
2. *Types named from lower layers.* The generic seams name only traits: `Platform` and its associated types
   bounded by `Cpu`/`ElfArch`/`PortIo`/`SchedulingAlgorithm`. The erased slots name no type at all
   (`*mut ()`); the arch crates name their concrete types upward only through `impl Platform` — the allowed
   direction (§1).
3. *Wrong-route callers.* Only `kernel::<P>()` and `scheduler::<P>()` can route wrongly: casting with a `Q`
   other than the stored `P` reads a foreign layout. What stops them: one binary monomorphizes exactly one
   `Platform` (each arch names its own impl; the unit-test binary names only `TestPlatform`) and the store
   happens before interrupts open — construction, not a runtime check; `docs/rationale/erased-kernel-context.md`.
4. *Create-one, release-one loop.* Task creation gained nothing per call (wrappers are fn pointers resolved at
   build time; the idle task now shares the one leaked `P::Cpu` instead of boxing a dyn — strictly cheaper);
   release reuses the existing group sweep. Nothing allocates per syscall (hosts are ZSTs). The measured cost
   of the loop that does exist — the kernel-entry round trip — is the M6 table, and it regressed; recorded with
   the P4 recovery duty rather than glossed.
5. *Additions to `system` / `protocol/*`.* None: `git diff main..HEAD -- system protocol/*` is empty. No ABI or
   wire change, so no maintainer approval is needed on that axis. The `kernel` `unsafe` ratchet is **unchanged
   against `main`** (382 at both, `git diff origin/main..HEAD -- xtask/style-baseline.txt` empty — the intra-PR
   dip to 381 at `91f8c41` was restored at `b6123d9`), so no raise record exists; the three casts keep their
   reasons in the M5+P3 entry.
6. *Old numbers.* The plan's "23 `&dyn` hits" is the pre-state and stays true as history; after this PR the
   kernel struct graph has zero `&dyn Cpu/ElfArch/PortIo/SchedulingAlgorithm`. Any perf sentence citing M0/P1
   numbers is stale for the head — the PR description carries the M6 tables as the current numbers.
7. *x86_32 cost.* Size: +20.3 KB total over M0 (+7.9%), −8.2 KB vs P1; 486 floor held — every gate ran
   `check-isa` (no FP, no `cpuid`, no >32-bit atomics; the change is generics only). Runtime: the kernel-entry
   rows are −11…−17% vs M0 (yield −13.7%), reproducible across two windows; this is the PR's main x86_32 cost
   and it is flagged for P4 in the todo and the PR description.

*Stop-and-ask trigger check:* the x86_32/bootloader trigger fired by path; confirmed against the real change —
no ISA surface change (check-isa green at every commit and in `verify`), so no stop was warranted.

## Review round 1 — attribution of the kernel-entry regression (PR #216 review)

The review (issue comment + inline `plans/static-dispatch-platform-impl.md:299`, 2026-12-10) required: (1) build
the P2 and P3 changes as separate heads and run the same-window A/B on both; (2) move the `SCHED_CTX` null-check
out of `step` and re-run the A/B; (3) if neither finds the cause, add a perf profile or a third experiment for the
other two candidates (the inlined `handle_syscall::<P>` region, the `ExecutionState` layout); record commands,
SHAs and percent differences here and in the PR body; and take the recovery duty out of the P4 todo. All of it was
done; none of the named candidates is the cause. Every A/B below is one quiet-host session per arch, kernels
alternated, the pure-user `alloc_cached` ≤2048 / `alloc_churn` rows as controls; records
`/tmp/opencode/pr216/e{2,3,4,5}-*.txt`, chains `chain-e{2,3,4,5}.sh`, per-run command
`BENCH_RECORD=1 ROSX_ARCH=<a> ROSX_KERNEL_ELF=<absolute saved ELF> cargo test -p tests-integration --test
bench_baseline -- --ignored --test-threads=1`.

**Experiment 2 first (head `503b618`, kept): scheduler cell resolved once, not per step.** `Kernel<P>` holds
`&'static KernelCell<ActiveScheduler<P>>` from `new()`, `run()` resolves the cell before the loop, the waker use
case holds the cell — the per-step `SCHED_CTX` load + null-check is gone from the hot paths. Window
16:29–16:39 UTC (`e2-*.txt`):

| arch | row | P1 | M6 | H1 | H1 vs M6 | H1 vs P1 |
|---|---|---|---|---|---|---|
| x86_64 | yield | 436 906 | 307 200 | 348 595 | +13.5 % | −20.2 % |
| x86_64 | alloc size=16 | 609 637 | 427 408 | 468 114 | +9.5 % | −23.2 % |
| x86_64 | alloc_cached size=16 (control) | 5 825 422 | 5 825 422 | 5 825 422 | 0.0 % | 0.0 % |
| x86_32 | yield | 364 088 | 249 321 | 269 473 | +8.1 % | −26.0 % |
| x86_32 | alloc size=16 | 131 282 | 113 777 | 104 489 | **−8.2 %** | −20.4 % |

Partial recovery on x86_64, *worse* x86_32 `alloc` rows — and the `alloc` rows do not traverse the scheduler cell
at all, so what moved is codegen placement, not semantics. The per-step context loads are not the cause. The
hoist stays on **design grounds only** (second review, Note): it removes one load and one null-check per `step`
and resolves the cell at construction; its benchmark deltas are not cited as the reason — the +13.5 % is read by
the same argument that rejects the x86_32 dip, and a delta of that size can be codegen placement.

**Experiment 1 (head `0054c9d` on `experiment/p3-only`, pushed): the P2/P3 split.** A P2-only head does not
compile — a generic `Kernel<P>` cannot exist without an erased locator (that is M5's compile blocker, recorded
above), so the review's split was operationalized as the complementary head: the P3-only locator on P1 internals
(`KERNEL_CTX` + `kernel::<P>()`, arch consult sites naming their arch type; `Kernel` stays the non-generic
dyn-field struct). Window 16:52–17:02 UTC (`e3-*.txt`):

| arch | row | P1 | P3-only | M6 | P3-only vs P1 | M6 vs P1 |
|---|---|---|---|---|---|---|
| x86_64 | yield | 457 227 | 504 123 | 301 176 | +10.3 % | −34.1 % |
| x86_64 | alloc size=16 | 609 637 | 595 781 | 436 906 | −2.3 % | −28.3 % |
| x86_64 | alloc_cached size=16 (control) | 5 851 428 | 5 715 348 | 5 851 428 | −2.3 % | 0.0 % |
| x86_32 | yield | 349 090 | 341 333 | 256 000 | −2.2 % | −26.7 % |
| x86_32 | alloc size=16 | 131 282 | 121 904 | 108 936 | −7.1 % | −17.0 % |

P3-only runs at P1 speed (rows inside the band); the regression is inside P2's genericization, not the locator.

**Third experiment a (head `96358e9`): the inlined `handle_syscall::<P>` region.** `#[inline(never)]` on the six
domain `handle`s outlines the domain work while the dispatch stays static. Window 17:04–17:15 UTC (`e4-*.txt`):
the x86_64 P1 boot ran in a host-boosted window (control rows at 11.7 M ops/s, doubled — same trap as M6 run1),
so the valid intra-window read is V-b vs H1: every row within ±2 % except `yield` −8.5 % on x86_64; x86_32 V-b
vs P1 (`alloc` −18.0/−18.9/−12.3 %) equals H1 vs P1 (−18.0/−17.3/−14.0 %). No recovery — the inlined region is
not the cause.

**Third experiment b (head `8017501`): the `ExecutionState` layout.** The `cpu` field back to `&'static dyn Cpu`
and the struct back to non-generic, rest of the generic kernel unchanged. Window 17:20–17:33 UTC (`e5-*.txt`,
controls ±3 %):

| arch | row | P1 | V-a | V-b | H1 | V-a vs P1 |
|---|---|---|---|---|---|---|
| x86_64 | yield | 468 114 | 301 176 | 326 808 | 357 469 | −35.7 % |
| x86_64 | alloc size=16 | 595 781 | 364 088 | 457 227 | 468 114 | −38.9 % |
| x86_64 | alloc_cached size=16 (control) | 5 957 818 | 5 698 782 | 5 825 422 | 5 935 335 | −4.3 % |
| x86_32 | yield | 356 173 | 213 333 | 254 862 | 249 321 | −40.1 % |
| x86_32 | alloc size=16 | 128 000 | 111 304 | 104 489 | 104 489 | −13.0 % |

V-a is materially worse on x86_64 (the dyn hop costs more than the layout it removes) — the `ExecutionState`
layout is not the cause either.

**Perf profile (the review's fallback).** QEMU 10.2.1 with `-d nochain,in_asm,exec` captured raw through a PATH
wrapper (`gzip -1`, no aggregator in the loop; wrapper + scripts in `/home/ghisi/rosx-scratch/`), workload
`bench yield` driven through the integration harness (temporary one-shot test, not committed); records
`/tmp/opencode/pr216/raw-{p1,m6}-x86_64.gz`, analysis `/home/ghisi/rosx-scratch/qplug/prof1.py`. Every executed
TB is reconstructed (guest start PC + guest byte length from the translation records; `nochain` means chained TB
entries are counted too), work attributed by `nm -S` ranges, the **operation count anchored on the executions of
the syscall-entry handler's first TB** (exactly one per syscall, so calibration differences cancel). Both
sessions ran the identical bench command; calibration adapted the reps (1 600 vs 4 096) and the anchor divides
that out:

| kernel | syscall entries | TB executions | TB bytes | execs/op | bytes/op |
|---|---|---|---|---|---|
| P1 `3d51f35` | 16 803 | 7 704 626 | 97 841 603 | 45.9 | 5 823 |
| M6 `b6123d9` | 28 353 | 10 636 219 | 153 797 541 | **37.5 (−18 %)** | **5 424 (−6.8 %)** |

M6 executes *less* guest work per syscall operation than P1 — fewer TB entries and fewer bytes — while the wall
benchmark measures −20…−30 %. (Background-task bytes (boot, shell, kstatsd) add the same absolute count to both
sessions and bias the ratio toward "M6 does more", so −6.8 % is the conservative reading.) Static text of the
candidate region confirms the V-b framing without endorsing it as the cost: `handle_syscall::<Platform>` is
2 825 B vs P1's 1 053 B, yet outlining it changed nothing.

**Conclusion.** The kernel-entry regression is not any of the three named candidates and not the P3 locator.
What is measured: guest work per syscall operation is not the cause — the generic kernel does the same or less
work per op than P1; and under KVM (native execution) the regression does not reproduce — the M6−vs−P1 gap
collapses to the ±12 % KVM noise floor (Review round 2 below). The cause is **unconfirmed**. The residual wall
delta is consistent with a host-side code-layout/translation cost under TCG on this host (QEMU 10.2.1) — the
KVM result supports that direction — but the specific mechanism remains a hypothesis, not a demonstration.
Coverage limit: the P2 ablations exercised only two of its generic parts; `ProductionWiring<P>`,
`KernelContextSwitcher<P>`, `TaskFactory<E>` and the generic hosts are untested. No claim is made about real
hardware (the x86_32 hardware checklist stays open; the claim guard applies). Disposition: the two unjustified
ablations are reverted (`bb1a467`), the cell hoist `503b618` is kept, recovery moves out of the P4 todo to
`docs/todo/recover-kernel-entry-regression.md` (levers: `codegen-units = 1`, reopening the LTO decision — a
maintainer call —, text-ordering experiments), and the PR body carries the experiment tables.

**Gates on the review-round heads.** Kernel unit suite 710 passed at every head (`503b618`, `96358e9`,
`8017501`, `bb1a467`); `cargo xtask check` green as the pre-commit hook on each; experiment head `0054c9d` built
and gated green on `experiment/p3-only`; full re-verification on the final head:
`PASS verify-final exit=0 head=bb1a46700910 seconds=340 DIRTY-TREE` (`target/suite-logs/verify-final.log` — the
DIRTY-TREE flag covers only the documents of this recording commit, no code; 202 green `test result` sections,
`[IRQGUARD]` 0 hits, 486 checks green, `boot-test: 26 checkpoints, 0 failures, 0 skipped`).
`xtask-verify` skill: verdicts from `target/suite-logs/` only.

**Merge evidence for the round-2 head** (`312d18c` is a kernel-code commit, so verify re-ran):
`PASS verify-round2 exit=0 head=312d18c3132c seconds=337 DIRTY-TREE` (`target/suite-logs/verify-round2.log` —
202 green `test result` sections, `[IRQGUARD]` 0 hits, `check-isa x86_32` 486-clean, `boot-test: 26 checkpoints,
0 failures, 0 skipped`; the DIRTY-TREE flag covers only the documents of this recording commit, no code). The
KVM runs' `bench_baseline` invocations exit 0 on KVM because the history gate flags regressions only — the KVM
rows far exceed the TCG-recorded baseline.

## Review round 2 — KVM isolation, overclaim fixes, and a KVM boot bug (PR #216 review)

The second review (review `pullrequestreview-6285955624` + inline comments, 18:36 UTC, and an issue comment at
18:46 covering head `301adcf`) required: (A) rerun the kernel-entry A/B under **KVM** — same five heads, x86_64
only, one quiet session, KVM confirmed before the first run, the QEMU command line or accel value recorded;
(B) fix the overclaim that the "TCG code-layout cost" is a tested fact — reword the recovery todo, this file's
Conclusion and the PR body, and name the P2 parts the ablations never covered; (C) commit the exec-log profiler
and wrapper (or write the exact commands) so the profile reruns; a Note: justify the `503b618` hoist by design
only, not by benchmark deltas; and two questions: was the `experiment/p3-only` push approved, and does the
ledger quote "Commit the lessons as well" stand.

**Required C — the profiler is in the repo (`f223af8`).** `xtask/tcgprof/` holds the QEMU PATH shim
(exec-log capture through a fifo into gzip; `ROSX_QEMU_ACCEL` pins the accelerator so a run cannot silently
fall back; per-launch argv records) and `execlog-report.py`, with the entry-anchored op-count method and the
full rerun recipe in `xtask/tcgprof/README.md`. The recovery todo points at it.

**Required B — overclaim fixes.** `docs/todo/recover-kernel-entry-from-tcg-code-layout-cost.md` was renamed to
`docs/todo/recover-kernel-entry-regression.md`; its title and body now state the cause as **unconfirmed** and
mark the TCG code-layout cost as a hypothesis. The Conclusion above and the PR body ("locates the cost" →
"rules out more guest work") carry the same wording, and the P4 todo's sentence that still asserted the
host-side cost as fact now says the cause stays unconfirmed. The coverage limit is named in all three places:
the P2 ablations exercised only the `handle_syscall::<P>` region and the `ExecutionState` layout;
`ProductionWiring<P>`, `KernelContextSwitcher<P>`, `TaskFactory<E>` and the generic hosts are untested.

**Note — the hoist justification.** Rewritten above: `503b618` is kept because it removes one load and one
null-check per `step` and resolves the cell at construction; its benchmark deltas are explicitly not cited.

**Finding — x86_64 did not run under KVM at all, and `312d18c` fixes it.** The required KVM boot woke every
timed wait ~300x late (every `[INIT]` step +2.8…4.7 s; boot 34 s vs 1.5 s TCG), and the harness's echo-ACK
retry loop retyped `bench` into `beennnccchhh` because echoes arrived after the 500 ms cap. Cause:
`calibrate_ticks_per_ms` timed the LAPIC against PIT channel 2 through the speaker gate at port 0x61 and never
raised that gate — TCG's PIT boots the gate high and updates live, KVM's in-kernel PIT boots it low and updates
in coarse steps, so the measured ticks-per-ms swung 18 M…35 M against TCG's 0.54 M. Raising the gate
(Linux's trick) fixed the stalls halfway but the window kept racing; the calibration now counts channel 0 down
through a read-back latch, exact on both accelerators (KVM 527 696 vs TCG 514 587 ticks/ms, ±2.5 %). x86_64
only; the x86_32 legacy path is untouched; calibration runs on the boot path with interrupts masked and
changes no interrupt-state transition. The single unsafe block replaces three (ratchet `arch/x86_64` 38→36);
reasoning in `docs/rationale/pit-lapic-calibration.md`. Residual, tracked as noticed work in
`docs/todo/chase-the-remaining-boot-stalls-under-kvm.md`: ~2–3 s stalls remain around the pcid/ne2kd probe and
the shell handover under KVM — boot completes (20 s), the bench sweeps are unaffected, and full KVM support is
not this PR's scope.

**Required A — the same A/B under KVM.** Five kernels in one quiet session (19:42–19:56 UTC, chain
`/tmp/opencode/pr216/chain-kvm2.sh`), reviewer-listed order M0 `3fbb2e8`, P1 `3d51f35`, P3-only head 0054c9d,
M6 `b6123d9`, PR final `312d18c`, each tree carrying the `312d18c` calibration cherry-pick (without it no
kernel runs under KVM — see the Finding above); per kernel
`BENCH_RECORD=1 ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=<abs> cargo test -p tests-integration --test bench_baseline
-- --ignored --test-threads=1`, records `/tmp/opencode/pr216/kvm-{m0,p1,p3,m6,final}.txt`. KVM confirmation
before the first run: `/dev/kvm` `crw-rw---- root:kvm` with the runner in group `kvm`; every chain launch line
in `kvm-argv.txt` carries `-accel kvm` (injected by the `xtask/tcgprof/` shim, which aborts rather than
falling back); a control boot under `-accel kvm` produced an empty exec log and the KVM-only CPUID warning;
every record header carries `virtualization=kvm kvm_available=yes`. Representative `ops_per_sec`:

| row | M0 | P1 | P3-only | M6 | final |
|---|---|---|---|---|---|
| yield | 3 034 074 | 3 276 800 | 3 419 269 | 2 925 714 | 2 912 711 |
| alloc size=16 | 3 657 823 | 3 657 142 | 3 822 933 | 3 900 952 | 3 900 952 |
| alloc_cached size=16 (control) | 50 000 000 | 50 000 000 | 50 000 000 | 50 000 000 | 50 000 000 |
| alloc_churn (control) | 50 000 000 | 50 000 000 | 50 000 000 | 50 000 000 | 44 444 444 |

vs P1: `yield` M0 −7.4 %, P3-only +4.3 %, M6 −10.7 %, final −11.1 %; `alloc size=16` M6/final +6.7 %; all
other `alloc` rows inside ±8 %. Resolution caveat: at KVM speed the bench's 1 ms `elapsed_ms` granularity
quantizes the small rows to ±12 % steps and the pure-user control rows spread 12.5 % across the five boots —
that is the noise floor, and M0 itself reads −7.4 % against P1 inside it.

Finding: **the kernel-entry regression does not reproduce under KVM.** The M6−vs−P1 gap collapses from
−20…−34 % (TCG, controls inside ±2 %) to at-or-below the KVM noise floor. This is evidence **consistent with**
the host-side hypothesis — if the cost were intrinsic to the generic guest code, native execution under KVM
would show the same ~25 % gap, and it does not — while still not demonstrating the specific TCG mechanism, and
the KVM floor cannot exclude a ≤10 % effect on KVM. Combined state of the attribution: more guest work per
syscall ruled out (round 1), intrinsic guest-side cost ruled out to the measurable extent (round 2), cause
unconfirmed, TCG-side mechanism a supported hypothesis. The TCG tables above were measured on the pre-fix
calibration (`bb1a467`); the five KVM kernels share the identical `312d18c` fix, so the KVM A/B is internally
consistent.

**Questions.** The `experiment/p3-only` push: the maintainer confirmed in session that it was approved; the
branch stays. The ledger quote "Commit the lessons as well": confirmed by the maintainer; `301adcf` stands.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | first git commit ran the skill-smoke fixture with the hook's GIT_DIR/GIT_INDEX_FILE inherited; the fixture committed onto the PR branch and created stray branches, aborting the commit | ENV-TRAP | 30 min recovery plus a gate-fix commit
M0 | three of six new scheduler tests failed their first run: helper seeded a wrong initial vector and the wake-into-queue order was assumed wrong | TASK | 1 round
P1 | the plan pinned FifoStrategy as the cfg(test) algorithm, but FifoStrategy::should_preempt is unconditionally true, so the shared instance cannot express the pinned no verdict | PLAN-DEFECT | 1 round
P1 | drafted kernel_services::init edits from a truncated first read; the body on disk differed and the edit matched nothing until a full read | MISSING-FACT | 1 round
P1 | check-style rejected two explanatory comments added to the verdict test (kernel.rs 4 > baseline 0); the no-comments rule covers test code too | MISSING-FACT | 1 round
M3 | release kernel measured +42.6 KB (x86_64) / +28.5 KB (x86_32) over the M0 table; baseline re-established in an isolated cold worktree and the delta attributed by symbol aggregation to codegen re-pricing, not mechanism | TASK | ~30 min
M5 | drafted the per-P scheduler cell as a generic function-local static; Rust rejects a static whose type names P (E0401) and shares such statics across monomorphizations; host probes then the redesign to the second erased slot | PLAN-DEFECT | 1 round
M5 | arch call sites first written as the path `kernel::kernel::<P>()` (module, not fn); reverted to the imported `kernel` fn with explicit generics | TASK | 0
M6 | first sweep chain ran in a host-boosted window: pure user-space control rows doubled vs the M0 record, x86_64 kernel rows read a fake +50 % and x86_32 a fake drop; invalidating the run and re-measuring as a same-window three-kernel boot A/B (six sweeps + a cold P1 kernel build) | ENV-TRAP | ~35 min
M6 | symbol-join attribution across the genericization is impossible (mangling renames the joined symbols); fell back to section totals + named monomorphs, the M3 precedent | PROCESS | 10 min
V | `cargo xtask verify` failed first run on `shell_background`: the shared-session reset anchored its prompt wait to the buffer end returned by the header wait, so a coalesced serial chunk put the prompt behind the offset; harness fix (`72a796a`) re-anchors to the table header in the cumulative delta, passed plain and twice under a three-spinner load; verify green on the rerun | ENV-TRAP | 1 re-verification
REV | the pre-commit hook failed on `rxfat host_images` in a `/tmp/opencode` worktree: tmpfs quota — the FAT32 test writes a dense 563 MB image into `target/tmp` on a nearly-full tmpfs; moved the experiment worktree to `/home` (`git worktree move` cannot cross devices: diff, remove, re-add) | ENV-TRAP | 15 min
REV | an E4 x86_64 P1 boot ran in a host-boosted window mid-chain (pure-user control rows at 11.7 M ops/s, doubled); the P1 column was discarded and the valid intra-window V-b:H1 read kept — quiet-host gating does not detect a boost, only the control rows do | ENV-TRAP | 5 min
REV | the first exec-log profiler ran the aggregator inside the QEMU log pipe: awk throughput set the stretch factor and two same-kernel sessions aggregated 15.5 M vs 9.1 M executions; re-designed to raw gzip capture with op-count normalization anchored on the syscall-entry handler's executions | TASK | 25 min
REV2 | the required KVM A/B could not boot: the LAPIC calibration piggybacked on PIT channel 2's speaker gate, which only TCG boots enabled; four accelerator/irqchip variants and an instrumented kernel before the ticks-per-ms reading pinned it, fixed by PIT channel-0 read-back | ENV-TRAP | ~40 min
REV2 | the first KVM chain moved a checked-in November bench record because the record picker used ls -t with no freshness bound; restored the tree files and re-picked with find -newermt | TASK | 5 min
REV2 | KVM never ran before on this host for this kernel and the harness has no accel knob: the accel pinning, argv recording and boot-stream timestamping had to be built ad hoc before the measurement itself | MISSING-FACT | ~30 min
REV2 | first merge-evidence attempt ran `cargo xtask verify` piped through tail: green on the console but no stamp files under target/suite-logs/, so it was uncitable and re-ran through the skill's suite.sh | PROCESS | 25 min
