# Scheduler and resched ports — implementation evidence log

Parent document: `plans/scheduler-resched-ports.md`. Base: `main@bd0a67a`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

Host: Linux 7.0.0-38-generic, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02), cargo 1.101.0-nightly. Branch head at takeover: `9bd82b0` (the plan commit on `bd0a67a`).

Baseline evidence taken at `9bd82b0` before any edit:

- `cargo xtask check`: exit 0, 2026-12-07T22:26:54Z to 2026-12-07T22:28:48Z (`/tmp/opencode/m0-baseline-check.log`).
- Release kernel sizes (`cargo build -p <pkg> --release -Zbuild-std=... -Zjson-target-spec`, `size(1)` output):
  - x86_64 `target/rosx/release/rosx`: file 1385600 bytes; text 232334, data 9712, bss 70416.
  - x86_32 `target/rosx-i486/release/rosx-x86_32`: file 287760 bytes; text 185408, data 4776, bss 68040.
- `rg 'switch_to_scheduler' kernel` (the forced-switch site list that must not change): definition `state.rs:44`; call sites `kernel.rs` `wait_future`, `wait_waitset`, `task_yield`, `maybe_resched`, `terminate_with_status`.
- `rg 'SchedulerFactory' kernel arch`: `kernel/src/kconfig.rs` (field), `arch/x86_64/src/main.rs` and `arch/x86_32/src/main.rs` (both pass `scheduler::mfq_scheduler`). No other consumer of the public type.

## Decisions taken

(none yet; record each deviation from the plan's decisions D1-D8 here with its reason)

- **D9 (takeover deviation, found in M0) — the arch timer handlers must change.** The plan says the arch crates do not change, but `arch/x86_64/src/interrupts.rs` (`timer_handler`) and `arch/x86_32/src/interrupts.rs` (timer ISR) both call `Kernel::mark_resched()`, which M3 deletes. The "no arch change" claim only ever covered the factory signature. Resolution: a public kernel-side facade `kernel::request_resched()` that forwards to `services().resched.request_resched()`; the two arch timer handlers call it instead of `Kernel::mark_resched()`. The facade does not read `KERNEL_PTR`, so goal A ("no code path reaches the Kernel singleton just to set a flag") holds; the arch crates change by one call each.

## Milestones

### M0 — pin the behaviour

Unverified claim 1 — `ExecutionState` read by offset in assembly or arch code: **false on both arches.** Both `Cpu::swap_context` impls pass the `state` pointer only into an `asm!` comment (`asm!("/* {0} */", in(reg) state)`, a compiler barrier); the real store operand is the task's own `stack_pointer` slot (`get_task_stack_pointer_ref`) or null. `arch/x86_64/src/context_switching.S` writes `rsp` to `[rdi]` (the store pointer) and never touches the state pointer; `arch/x86_32/src/cpu.rs`'s `global_asm!` does the same (`mov [eax], esp`), and `docs/rationale/x86_32-context-switch.md` documents the frame without any `ExecutionState` field. No offset assumption exists; `ExecutionState`'s fields may change freely.

Unverified claim 2 — a test needs the real timer handler through the wired scheduler: **none.** `wire_scheduler_for_tests` callers are `future/mod.rs`, `ipc/ipc_manager.rs`, `ipc/mailbox_manager.rs` and `kernel.rs` (`install_kill_stage`); none of them calls `.step()` on the wired scheduler (the only `.step()` callers are `Scheduler::run` and `scheduler.rs`'s own fake-port tests), and timer completion only happens inside `step`. The wired timer handler is inert for every test.

Unverified claim 3 — `ReschedFlag` ordering against `maybe_resched`: pinned by tests below plus the existing order tests; the port lands in M3.

`need_resched` / `mark_resched` readers and writers (rg at `9bd82b0`):

- Writers: `SchedulerWakerUseCase::wake_tasks` (`kernel_services.rs`, via `Kernel::mark_resched`), `arch/x86_64/src/interrupts.rs` timer subscriber, `arch/x86_32/src/interrupts.rs` timer ISR (both via `Kernel::mark_resched` — see D9).
- Readers: `Kernel::maybe_resched` (the only production reader), kernel unit tests.

Tests added (all pass at M0 and must pass unchanged, apart from call shape, on the last commit):

- `a_verdict_of_no_clears_the_intent_without_switching` — pending intent, preemption on, `should_preempt() == false`: the intent clears, no `Preempted` stamp, no switch. Uses a `NoPreemptAlgorithm` fake with `SchedulerPorts::noop()`.
- `kill_task_restores_preemption_when_it_was_enabled` / `kill_task_keeps_preemption_disabled_when_it_was_disabled`.
- `schedule_restores_preemption_when_it_was_enabled` / `schedule_keeps_preemption_disabled_when_it_was_disabled` / `schedule_restores_preemption_when_the_registry_refuses` (the `Err` path).

Already present and kept: `consult_without_intent_is_inert`, `consult_with_intent_and_enabled_preemption_clears_intent_and_stamps_preemption`, `intent_survives_disabled_window_until_next_consult`, `mark_resched_sets_the_intent_flag`, `mark_resched_is_inert_before_the_kernel_exists`, `future_notify_wake_marks_resched_intent`.

Scaffolding change: `wire_scheduler_for_tests` lost its `Once` and now rewires unconditionally, so a test that replaces the shared scheduler can restore the fifo scheduler instead of poisoning later tests in the `--test-threads=1` run.

Gate: `cargo xtask check` — see below. Kernel unit tests: `cargo test -p kernel -- --test-threads=1` → 679 passed, 0 failed (`/tmp/opencode/pr213/m0-kernel-tests.log`).

### M1 — the adapters move

`KernelContextSwitcher`, `KernelTimeSource`, `KernelTimerExpiry` and `KernelTaskManager` with their statics moved verbatim from `kernel.rs` to `kernel_ports.rs` (declared `pub(crate)`, bodies unchanged — D8). `Kernel::new` and `scheduler/mod.rs`'s temporary `kernel_ports()` reference the new home. `kernel.rs` keeps `kernel()`, `KERNEL_PTR`, `Kernel` and its methods. The five now-unused `ports::driven` imports and the `TaskState` import left `kernel.rs`.

Gate: `cargo xtask check` exit 0, 2026-12-07T22:32:58Z to 22:33:17Z (`/tmp/opencode/pr213/m1-check-gate.log`); new file staged before the run so check-style surveys it — unsafe and comment counts unchanged.

### M2 — the factory takes ports

### M3 — the resched port

### M4 — the no-preempt helper

(remaining `preemption_enabled = ` sites with reasons)

### M5 — documentation

### V — merge evidence

(`cargo xtask verify` command, head SHA, exit code, log path, start/end stamps, stage list, per-arch results; `ipc_wake_latency` before and after; `rg switch_to_scheduler kernel` before and after; release kernel size before and after, both arches)

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.
