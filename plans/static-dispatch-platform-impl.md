# Static Dispatch Platform — implementation evidence log

Parent document: `plans/static-dispatch-platform.md`. Base: `main@1b76b1d`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The M0.2 scheduler tests live in `scheduler.rs`'s own `tests` module and use its existing `ports_ctx_and_tasks` / `ports_with_tasks` helpers rather than `SchedulerPorts::test_ports`: `FakeTaskManager` lives there and `test_ports` is `pub(super)` for `scheduler/mod.rs`, which already covers the factory route. The helpers build the same five-port bundle. The timer-order tests use `SchedulerPorts::new` because `test_ports` wires the no-op timer ports and the pin needs the recording ones.
- The M0.2 pin "the `elf/mod.rs` relocation path calls `apply_relocation` through a stub `ElfArch`" already exists on unchanged code: `elf::tests::load_into64_applies_relocations_against_the_destination` and `load_into32_applies_relocations_against_the_destination` assert the exact `(base, offset, info, addend)` the stub records, and `no_relocations_called_without_dynamic_segment` pins the negative. They take the arch as a plain `&mock`, so they survive the P2 `impl ElfArch` change unchanged. No new test added.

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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
