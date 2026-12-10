# Static Dispatch Platform — implementation evidence log

Parent document: `plans/static-dispatch-platform.md`. Base: `main@1b76b1d`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The M0.2 scheduler tests live in `scheduler.rs`'s own `tests` module and use its existing `ports_ctx_and_tasks` / `ports_with_tasks` helpers rather than `SchedulerPorts::test_ports`: `FakeTaskManager` lives there and `test_ports` is `pub(super)` for `scheduler/mod.rs`, which already covers the factory route. The helpers build the same five-port bundle. The timer-order tests use `SchedulerPorts::new` because `test_ports` wires the no-op timer ports and the pin needs the recording ones.
- The M0.2 pin "the `elf/mod.rs` relocation path calls `apply_relocation` through a stub `ElfArch`" already exists on unchanged code: `elf::tests::load_into64_applies_relocations_against_the_destination` and `load_into32_applies_relocations_against_the_destination` assert the exact `(base, offset, info, addend)` the stub records, and `no_relocations_called_without_dynamic_segment` pins the negative. They take the arch as a plain `&mock`, so they survive the P2 `impl ElfArch` change unchanged. No new test added.
- M0.4, from the numbers below: **P4 does not run; the plan finishes at P3** and the deferral is recorded in `docs/todo/route-the-interrupt-mask-through-a-statically-dispatched-cpu.md`. The direct evidence is split by arch (x86_32 yield +4.76 %, x86_64 yield negative), and the allocator rows carry a build-to-build noise floor (±4…17 % on the large-block bands with no mechanism change) that swamps the ~17 ns/hop an indirect call can cost. `docs/architecture/486-baseline.md` and the `[IRQGUARD]` discipline price P4's unsafe seam and the deferred LTO decision above what this evidence pays for. The P1 change is measured against the same M0 baseline at M3; the todo carries the trigger to reopen P4 if an x86_32 row moves at or past 5 %.
- The M0 vtable measurement used a throwaway probe kernel (uncommitted): `Scheduler` held a concrete `MlfqStrategy` instead of `Box<dyn SchedulingAlgorithm + Send>` and `kernel_services::init`/`fifo_scheduler` were retargeted to match, deleting about nine vtable hops per `step` while leaving the five port hops in. A host-local probe test ran `bench yield` standalone. Nothing of it is committed; sizes, benches and the probe file all recorded here, then `git checkout` of the two files and `rm` of the probe test. The plan implied the baseline settles the question alone; a baseline cannot attribute cost, so a controlled A/B was added — recorded as a deviation of method, not of scope.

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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | first git commit ran the skill-smoke fixture with the hook's GIT_DIR/GIT_INDEX_FILE inherited; the fixture committed onto the PR branch and created stray branches, aborting the commit | ENV-TRAP | 30 min recovery plus a gate-fix commit
M0 | three of six new scheduler tests failed their first run: helper seeded a wrong initial vector and the wake-into-queue order was assumed wrong | TASK | 1 round
