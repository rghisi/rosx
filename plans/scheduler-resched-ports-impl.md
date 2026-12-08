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

`SchedulerFactory` is now `fn(SchedulerPorts) -> Box<Scheduler>`; `mfq_scheduler` and `fifo_scheduler` take the ports and pass them to `Scheduler::new`. `kernel_ports()` and the scheduler module's references to the kernel statics are gone — after this commit `scheduler/` names `crate::kernel` nowhere and `services()` only in `Scheduler::run` (out of scope). `Kernel::new` builds the `SchedulerPorts` from the four `kernel_ports` adapters plus `services().timer_handler` and calls the factory. `kconfig.rs` and both arch `main.rs` files are unchanged: the `mfq_scheduler` function item coerces to the new type (D5), proven by building both kernel surfaces.

`wire_scheduler_for_tests` builds its ports with `SchedulerPorts::test_ports` (new `#[cfg(test)]` associated constructor in `scheduler.rs`: test context switcher plus a `LiveTasks` fake that delegates to the real `TaskManager`, noop timer handler/time source/expiry). M0 proved no test needs the real timer handler; the tasks port must stay live because `wake_tasks` and `handle_termination` route task-state changes through it and tests assert those states.

New test: `the_factory_runs_the_scheduler_against_exactly_the_ports_it_receives` — `mfq_scheduler` built from five recording fakes; one `step()` records exactly: `time.now` once, `expiry.pop_expired(4242)`, no timer completion, `tasks.set_state(idle, Running)`, `ctx.switch_to_task(idle)`.

Gate: `cargo xtask check` exit 0, 2026-12-07T22:36:15Z to 22:36:32Z (`/tmp/opencode/pr213/m2-check-gate.log`); the gate builds the x86_32 kernel but not the x86_64 one, so the x86_64 release kernel was built separately: exit 0 (`/tmp/opencode/pr213/m2-x86_64-build.log`). Kernel unit tests: 680 passed, 0 failed (`/tmp/opencode/pr213/m2-kernel-tests.log`).

### M3 — the resched port

- `ForRequestingResched` added to `ports/driven.rs` (`pub(crate)`, `Send + Sync`).
- `ReschedFlag` added to `state.rs`: `KernelCell<bool>` (D1), `const fn new`, `peek`, `take`, `reset`, and the `ForRequestingResched` impl. Two unit tests: request/take semantics; peek does not clear, reset drops.
- `kernel_services::init` leaks one `ReschedFlag`; `SchedulerWakerUseCase` holds it as `&'static dyn ForRequestingResched` and `wake_tasks` requests through the port; `KernelServices` grows the leaf field `resched: &'static ReschedFlag` (D2 — accepted composition-root growth, removed by the locator item).
- `ExecutionState.need_resched: bool` becomes `resched: &'static ReschedFlag`. `maybe_resched` keeps the read order (D4): `peek()` first, preemption check second, `take()` only after both pass — a pending request survives a disabled window.
- `Kernel::mark_resched` and the `KERNEL_PTR.is_null()` guard are deleted. Per D9 the free function `kernel::request_resched()` forwards to the flag, and the two arch timer handlers (`arch/x86_64/src/interrupts.rs`, `arch/x86_32/src/interrupts.rs`) call it instead — one line each, no `KERNEL_PTR` reach.
- `Kernel::setup` resets the flag (D3), so a wake before the kernel exists cannot leak into the first `maybe_resched`.

Tests: `the_waker_requests_a_resched_through_the_port` (recording fake), `request_resched_sets_the_intent_flag` (replaces `mark_resched_sets_the_intent_flag`), `setup_clears_an_early_resched_request` (replaces `mark_resched_is_inert_before_the_kernel_exists`; it runs the real `Kernel::setup` on a stub kernel — the stub CPU and the test-build memory manager make that viable), the two `ReschedFlag` tests. Every M0 test passes; only the assertion shape changed (`execution_state.need_resched` → `execution_state.resched.peek()`), plus `install_stub_kernel` now drives the shared flag from its `need_resched` argument.

Gate: `cargo xtask check` exit 0, 2026-12-07T22:40:21Z to 22:40:38Z (`/tmp/opencode/pr213/m3-check-gate.log`; the gate builds the x86_32 kernel). x86_64 release kernel built separately: exit 0 (`/tmp/opencode/pr213/m3-x86_64-build.log`). Kernel unit tests: 683 passed, 0 failed (`/tmp/opencode/pr213/m3-kernel-tests.log`).

### M4 — the no-preempt helper

`Kernel::without_preemption` added (D6, closure-shaped): saves `preemption_enabled`, clears it, runs the closure with `&mut Kernel`, restores, returns the value. `schedule_with_task_handle` and `kill_task` now use it; their early returns are the closure's return value, so the restore cannot be skipped.

Tests: `without_preemption_runs_the_closure_disabled_and_restores_an_enabled_flag` (closure sees `false`, return value passes through, flag restored to `true`), `without_preemption_restores_a_disabled_flag`, `nested_without_preemption_restores_each_level`. The M0 kill/schedule restore tests now exercise the helper through the public methods.

Remaining `preemption_enabled = ` sites in `kernel/src/kernel.rs` (production code):

- `start`: one `= false` before the first switch — the main thread starts with preemption off until the first task switch turns it on (D7, the plan does not force the helper here).
- `terminate_with_status`: `= false` then diverges into the scheduler; the next task start sets the flag (D7).
- `without_preemption` itself: the save and the restore.

Gate: `cargo xtask check` exit 0, 2026-12-07T22:41:50Z to 22:42:07Z (`/tmp/opencode/pr213/m4-check-gate.log`). Kernel unit tests: 686 passed, 0 failed (`/tmp/opencode/pr213/m4-kernel-tests.log`).

### M5 — documentation

`docs/architecture/scheduling-and-interrupts.md`: the invariant keeps its wording except the dead field name — "wakers only raise the resched request through the `ForRequestingResched` port" (the `need_resched` bool no longer exists; the checklist requires the claim to match the code). The design section gains two paragraphs: the `ReschedFlag` (created in `init`, held by `KernelServices` and the waker, reset by `setup`, peek-then-take order) with the `kernel::request_resched()` facade the arch timer handlers use, and the factory's `SchedulerPorts` argument with the `kernel_ports.rs` adapters and `without_preemption`.

Grep of `docs/` and `AGENTS.md` for `mark_resched`, `need_resched`, `KERNEL_TIME_SOURCE`, `kernel_ports`: the only hits were the two lines of this doc, both updated. The one remaining `need_resched` in the tree is the `install_stub_kernel` test-helper parameter name. The seven review questions go into the PR description with the PR update.

Gate: `cargo xtask check` exit 0, 2026-12-07T22:43:00Z to 22:43:14Z (`/tmp/opencode/pr213/m5-check-gate.log`).

### V — merge evidence (pre-rebase, head `37fb003`)

> Superseded for attribution by "Rebase onto main (#212)" below: §V's size rows compare against the pre-#212 baseline and mix the two PRs; the verify/latency/stress rows remain valid evidence for head `37fb003` only.

- Host quiet at launch: `pgrep -x qemu-system-x86` empty, load 0.59 on 4 cores (2026-12-07T22:43Z).
- `cargo xtask verify` on head `37fb003f027d55427f37a65449980780e62f8960` (recorded in `/tmp/opencode/pr213/verify-head.txt`): exit 0, 2026-12-07T22:43:56Z → 22:50:03Z (367 s), log `/tmp/opencode/pr213/verify-head.log` (5871 lines, `exit=0` at line 5871), stamps `/tmp/opencode/verify.start` / `.end`. Final line: "verify: gate, build, integration on every arch, and boot-test all green". The commits after `37fb003` are plans-only (friction log, this section); they change no code, no gate input and no kernel byte.
- Stages, in order: check-style; check-arch; check-isa (x86_32 kernel and 43 user ELFs 486-clean); build x86_64 + unified boot disk; integration x86_64; build x86_32 + unified boot disk; integration x86_32; boot-test (26 checkpoints, 0 failures, 0 skipped).
- Kernel unit tests inside verify: 686 passed, 0 failed on both arches (log lines 1053, 3845).
- `[IRQGUARD]`: zero hits in the whole verify log, and zero in all eight base/head integration and stress logs below.
- `rg 'switch_to_scheduler' kernel`: the same five functions before and after, each attribution checked against the enclosing `fn` on both sides (`/tmp/opencode/pr213/switch-sites.txt`): `wait_future`, `wait_waitset`, `task_yield`, `maybe_resched`, `terminate_with_status`, plus the `ExecutionState::switch_to_scheduler` definition itself. `maybe_resched` remains the only forced context-switch site.
- Base `9bd82b0` measured in this same directory with the same protocol (`cargo xtask test`, both arches: x86_64 exit 0, 22:50:51Z→22:53:56Z, 185 s; x86_32 exit 0, 22:54:13Z→22:57:15Z, 182 s; kernel units 673 on both, boot-test 26/0/0 on both; logs `/tmp/opencode/pr213/base-x86_64.log`, `/tmp/opencode/pr213/base-x86_32.log`). The base release kernels came out at exactly the recorded baseline sizes (1385600 / 287760 file bytes), confirming the baseline was measured the same way. The harness builds a fresh boot master from `ROSX_KERNEL_ELF` per session (`fat_disk::create_boot_master`), so these runs booted the base kernels, not stale disk images.
- Named suites, head verify (per-binary wall times; verify runs the suite without `--report-time`), with the base run in parentheses:
  - `ipc_wake_latency::parked_services_run_before_the_waking_burst_completes`: x86_64 2.96 s (2.83 s), x86_32 2.84 s (2.81 s) — pass.
  - `ctrl_c::ctrl_c_cases_share_one_session`: x86_64 5.67 s (5.61 s), x86_32 5.56 s (5.58 s) — pass.
  - `shell_background::shell_background_cases_share_one_session`: x86_64 5.38 s (5.39 s), x86_32 5.46 s (5.83 s) — pass.
- `ipc_wake_latency` before/after (per-binary wall, same directory): x86_64 +0.13 s (+4.6 %), x86_32 +0.03 s (+1.1 %) — inside TCG boot-to-boot noise for a number that includes a full QEMU boot; no unexplained shift. The 2026-11-22 baseline table (15.57/12.34 s) predates the integration speed-up (suite wall 907 s → 155 s) and is not comparable; the base-run numbers are the comparison.
- `stress_mixed_preemption::busy_mem_worker_is_preempted_for_ctx_worker` (ignored by default as a stress workload; run explicitly with `-- --ignored`, `ROSX_KERNEL_ELF` per arch): base x86_64 pass 1.90 s (22:57:32Z→22:57:34Z), base x86_32 pass 1.86 s (22:57:34Z→22:57:36Z); head x86_64 pass 1.88 s (22:58:44Z→22:58:46Z), head x86_32 pass 1.83 s (22:58:46Z→22:58:48Z). Logs `/tmp/opencode/pr213/{base,head}-stress-{x86_64,x86_32}.log` with start/end stamps and exit codes.
- `bench_baseline::bench_history_gate`: not runnable on this host as a gate — it needs a recorded baseline in `.bench-history/` (none tracked in the repo, none on this host), the no-record panic fires only after the full bench sweep, and there is no per-arch record protocol for the shared history directory. Its resched-relevant signal (preemption between bench workers) is carried by the explicit `stress_mixed_preemption` runs above.
- Release kernel sizes at head (rebuilt via `cargo xtask build` + `cargo xtask build x86_32`, both exit 0, logs `/tmp/opencode/pr213/head-build-*.log`; `stat` + `size` in `/tmp/opencode/pr213/head-sizes.txt`):
  - x86_64 `target/rosx/release/rosx`: file 1386032 (baseline 1385600, +432); text 232598 (232334, +264); data 9744 (9712, +32); bss 70424 (70416, +8).
  - x86_32 `target/rosx-i486/release/rosx-x86_32`: file 287848 (baseline 287760, +88); text 185568 (185408, +160); data 4792 (4776, +16); bss 68044 (68040, +4).
  - The rises are the port bundle, the flag and the helper; the `unsafe` ratchet and the comment freeze held at every gate (check-style green on every commit, including the hook runs).

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.

M0 | the plan claimed the arch crates do not change, but both arch timer handlers called `Kernel::mark_resched()`, which M3 deletes; resolved by D9's `kernel::request_resched()` facade (one line + import per arch) | MISSING-FACT | 1 round (found in M0, landed in M3)
M2 | first wiring of `SchedulerPorts::test_ports` had the wrong call shape; compiler-caught, fixed inside the M2 commit, no fixup commit | TASK | 0
M3 | `request_resched` first drafted inside `impl Kernel`, then moved to a free function so the arch callers need no `Kernel` instance (goal A: no `KERNEL_PTR` reach); the plan never said where the facade lives | PLAN-DEFECT | 0
review | first `readelf -S -W` parse picked the wrong columns and produced a nonsense section sum; caught against the file size before any number went into evidence, re-parsed with the corrected `sed`/`awk` extraction | ENV-TRAP | 0
review2 | the first verify on `f927801` died on the catalogued silent-boot flake (`partitioned_hdd_flow`, x86_32, empty captures); the ledger's rerun-once remedy passed the suite in 8.91 s against the same kernel and the verify rerun went green | ENV-TRAP | one suite rerun + one verify rerun

## Rebase onto main (#212) — 2026-12-07

`#212` (`5c52bfa`, the port-grant table) landed on `main` while this branch was open — the merge risk the plan recorded ("land them in either order; the second rebases. Re-run the gate after the rebase"). This branch rebased onto `origin/main`; §V above is the pre-rebase evidence (head `37fb003`, old SHAs) and stays as the record of that head. This section is the post-rebase evidence (head `7e4aaad` plus this commit).

- Overlap: `kernel/src/kernel.rs` and `kernel/src/lib.rs` (#212 rewrote `Kernel`'s port fields into `PortAccess { authority, bus }`, added `PortAuthority::new(kconfig.port_pool)` and `TaskLifecycle::production(port_authority)`; this branch changed the same `Kernel::new` literal's `need_resched` field and the test stubs). `lib.rs` auto-merged; `kernel.rs` conflicted once, at M3: the `PortAccess` struct and the `request_resched()` facade landed at the same spot — both kept. The `Kernel::new` literal and `install_stub_kernel` auto-merged with both structures intact (read and checked: `ports: PortAccess {...}` + `resched: services().resched` coexist).
- New history on `origin/main` (`5c52bfa`): `1cc9819` plan, `978cc59` M0, `fb8ef12` M1, `be55f47` M2, `e25bccf` M3, `cfedccc` M4, `f66520d` M5, `004b16a` friction, `7e4aaad` pre-rebase evidence, plus this rebase evidence commit.
- Gate re-run on the rebased head: `cargo xtask check` exit 0 (`/tmp/opencode/pr213/rebase-check.log`). Kernel unit tests: 699 passed, 0 failed (686 + #212's additions; `/tmp/opencode/pr213/rebase-kernel-tests.log`).
- `cargo xtask verify` on head `7e4aaad1a36c194801c626cc8648a276d87dd582` (`/tmp/opencode/pr213/verify-rebase-head.txt`): exit 0, 2026-12-07T23:09:40Z → 23:15:13Z (333 s), log `/tmp/opencode/pr213/verify-rebase.log` (5875 lines, `exit=0` at line 5875), stamps `/tmp/opencode/verify.start` / `.end`. All stages green; boot-test 26/0/0; kernel units 699 on both arches (log lines 1049, 3853); zero `[IRQGUARD]` hits.
- Named suites at the rebased head (per-binary wall), vs the base `9bd82b0` runs of §V: `ipc_wake_latency` x86_64 2.85 s (base 2.83 s, +0.7 %), x86_32 2.82 s (base 2.81 s, +0.4 %); `ctrl_c` 5.54 s (5.61 s) / 5.52 s (5.58 s); `shell_background` 5.41 s (5.39 s) / 5.87 s (5.83 s). All pass; no unexplained shift.
- `stress_mixed_preemption -- --ignored` at the rebased head: x86_64 pass 1.89 s (23:15:44Z→23:15:46Z), x86_32 pass 1.84 s (23:15:46Z→23:15:48Z), exit 0 both, zero `[IRQGUARD]` (`/tmp/opencode/pr213/rebase-stress-*.log` with stamps).
- Release kernel sizes, attributed against `origin/main` itself so the delta is this plan's alone and #212's share is already in the "before". Both sides built in this directory (`cargo xtask build` + `build x86_32`, exit 0; the four kernels kept in `/tmp/opencode/pr213/kernels/`, per-section dumps below). Per-section bytes, `size -A` / `readelf -S -W`, head `b9ee74a` minus `origin/main` (`5c52bfa`):

  | section | x86_64 | x86_32 | occupies file |
  |---|---|---|---|
  | `.text` | −352 | −96 | yes |
  | `.rodata` | +8 | +4 | yes |
  | `.data` | +32 | +16 | yes |
  | `.got` / `.got.plt` / `.eh_frame*` / `.comment` | 0 | 0 | yes |
  | `.symtab` | +24 | +48 | yes |
  | `.strtab` | +108 | +344 | yes |
  | `.bss` | +8 | +4 | no (NOBITS) |
  | residual: ELF headers + inter-section padding | +4 | +92 | yes |
  | **file** | **−176** (1385616 → 1385440) | **+408** (287668 → 288076) | |

  The two residual columns are file delta minus the sum of the in-file section deltas; both files carry the same 13 sections, so the section-header table is size-identical and the residual is alignment padding that moved when `.text` shrank.
- The x86_32 file growth is measured, not asserted: the symbol/string tables dominate — `.strtab` +344 and `.symtab` +48 (+392 of the +408). The named-symbol delta (`readelf -sW`, anon LLVM names excluded): the four adapter statics re-mangle from `kernel::KERNEL_*` to `kernel_ports::KERNEL_*` (longer paths), the plan's new items (`ReschedFlag` methods, `request_resched`, `without_preemption`, `SchedulerPorts`) add symbols, and `Kernel::mark_resched` is deleted — net +3 symbols on x86_32 (709 → 712), +1 on x86_64 (746 → 747). The code sections shrink: `.text` −96 (x86_32), −352 (x86_64).
- The pre-rebase x86_64 text grew +264 over the old base while the rebased text is −344 over `origin/main`; both are real measurements against different bases, and the difference is the interaction, not a contradiction: #212 restructured the port-access code the plan's block-device adapter and `Kernel::new` touch (free `authorize_acquire` + raw pool → `PortAuthority` methods + `PortAccess`), so the plan's codegen delta is measured against pre-#212 code on one side and post-#212 code on the other. The per-section table above attributes the merged bytes; the two single-number deltas are not additive.
- The §V size rows (vs the pre-#212 baseline 1385600/287760) mix #212 with this plan and are superseded by the table above for attribution.

## Review responses — 2026-12-08 (review of head `48e6391`, five items)

1. **Finding 1 (must fix): the size explanation has no proof.** Fixed in `ab4828a`: both sides rebuilt in this directory (`/tmp/opencode/pr213/kernels/{main,head}-{x86_64,x86_32}`), `size -A` / `readelf -S -W` per-section table written into the rebase section above; the x86_32 file growth is attributed (`.strtab` +344, `.symtab` +48 — the named-symbol delta measured with `readelf -sW`: adapter statics re-mangled under `kernel_ports::`, new port/flag/helper symbols, `mark_resched` deleted, net +3 symbols), the residual +92 identified as header/alignment padding (same 13 sections on both sides), and "adds less than it removes" replaced by the measured `.text` deltas (−96 / −352). The pre-rebase +264 vs post-rebase −344 text paradox is explained as two measurements against different bases, not a contradiction. The PR description's Verification section carries the same attribution.
2. **Finding 2 (nit): `take` returns a value that no production code reads.** Fixed in `4fdb124`: `take(&self)` returns nothing; the `ReschedFlag` test reads state through `peek()` before and after `take()`. Kernel unit tests: 699 passed, 0 failed (`/tmp/opencode/pr213/r1-f2-kernel-tests.log`); gate exit 0 (`/tmp/opencode/pr213/r1-f2-check.log`). The plan's `take(&self) -> bool` signature is the origin of the unread value; the plan is history, the code follows the repo rule.
3. **Finding 3 (should fix): the timer handler can panic before `KernelServices` exists.** Checked on both arches; no code change needed. Both `arch/x86_64/src/main.rs` and `arch/x86_32/src/main.rs` run `Kernel::new(&KCONFIG)` (which calls `kernel_services::init()`) before `kernel.setup()`; `Kernel::setup` runs `cpu.setup()`, and both `Cpu::setup` impls are the only place that registers (`x86_64`: `interrupts::init()` → `register_handler(Timer, timer_handler)`) or loads (`x86_32`: `interrupts::init()` → IDT with the timer vector) the timer path, each immediately followed by `enable_timer()`. The handler cannot fire before `Kernel::new` returns. The guarantee is now stated in `docs/architecture/scheduling-and-interrupts.md` (`b9ee74a`) and in the PR description's Semantics section; no code comment added (style gate).
4. **Finding 4 (should fix): the PR description does not list the invariant text change.** Fixed in the PR description: a "Where reality differed" bullet now states that the invariant names the `ForRequestingResched` port in place of the deleted `need_resched` field, and the commit table's M5 row reads "invariant meaning kept; one name changed".
5. **Item 5 (PR description): the duplicated `bench_baseline` paragraph.** Fixed: the copy in "Verification" is deleted; the copy in "Where reality differed from the plan" stays.

Round-1 evidence ran on head `ab4828a` (verify exit 0, 336 s, 699 units both arches, boot-test 26/0/0, zero `[IRQGUARD]`; `/tmp/opencode/pr213/verify-final.log` with stamps). It is superseded for verdict purposes by the round-2 evidence below, because `f927801` edits the kernel.

## Review round 2 — 2026-12-08 (two follow-up comments on head `f0cf6dc`)

6. **Follow-up to finding 2 (should fix): `take` and `reset` became the same method.** Fixed in `f927801`: `take()` deleted, `reset()` renamed to `clear()`; `maybe_resched`, `Kernel::setup` and `install_stub_kernel` call `clear()`; both `state.rs` tests renamed as the comment directs (the duplicate second clear call deleted; no test lost — 699 before and after); the architecture doc's "peeks, checks preemption, and only then takes" now reads "clears", and "reset by `Kernel::setup`" reads "cleared by". `rg 'resched\.(take|reset)|fn take|fn reset' kernel` hits only unrelated types' methods — no `ReschedFlag` hit, `current_task.take()` untouched. Kernel units 699 passed, 0 failed (`/tmp/opencode/pr213/r2-clear-kernel-tests.log`); gate exit 0 (`/tmp/opencode/pr213/r2-clear-check.log`).
7. **Finding 6 (should fix): the stress run belonged to an older head, and the text said the opposite.** Fixed: the claim that the review delta does not touch the stress path is deleted from this file and from the PR description, and `stress_mixed_preemption -- --ignored` was re-run at head `f927801` on both arches with `ROSX_KERNEL_ELF` pointing at the `f927801`-built kernels (`/tmp/opencode/pr213/kernels/f927801-*`): x86_64 pass 1.86 s (07:23:41Z→07:23:43Z), x86_32 pass 1.85 s (07:23:49Z→07:23:50Z), exit 0 both; logs and stamps `/tmp/opencode/pr213/r2-stress-{x86_64,x86_32}.{log,start,end}`.

Final evidence, all at head `f927801708d3f86909237de19ff3976c8afd4a98`:

- First `cargo xtask verify` attempt (07:10:38Z→07:15:59Z, `/tmp/opencode/pr213/verify-r2.log`): exit 101 — `partitioned_hdd_flow::slices_are_first_class_devices_on_a_partitioned_disk` on x86_32 timed out after 60 s waiting for `rose>` with an empty captured output tail and an empty qemu stderr tail: the catalogued silent-VM family (`docs/todo/vfs-hdd-flow-silent-vm-on-shared-runner.md`). The recorded remedy (`docs/rules-ledger.md` 2026-12-04; `docs/architecture/boot-media-and-harness.md`: "rerun the failed suite once against the same prebuilt kernel before re-running a whole verify — only a second slow run is real") applied: the suite passed in 8.91 s against the same kernel (07:17:25Z→07:17:34Z, `/tmp/opencode/pr213/r2-suite-rerun.{log,start,end}`), so the failure was the documented slow-first-boot flake, not this plan.
- `cargo xtask verify` rerun on the same head: exit 0, 2026-12-08T07:17:44Z → 07:23:18Z (334 s), log `/tmp/opencode/pr213/verify-r2b.log` (5875 lines, `exit=0` at line 5875), stamps `/tmp/opencode/pr213/verify-r2b.{start,end}`, head file `verify-r2b-head.txt`. All stages green; boot-test 26/0/0; kernel units 699 on both arches (lines 1049, 3853); zero `[IRQGUARD]` hits.
- Named suites at `f927801` (per-binary wall), vs the base `9bd82b0` runs: `ipc_wake_latency` x86_64 2.94 s (base 2.83 s), x86_32 2.81 s (base 2.81 s); `ctrl_c` 5.58 s / 5.54 s; `shell_background` 5.33 s / 5.95 s. All pass; the x86_64 latency wall is inside TCG boot-to-boot noise for a number that includes a full boot.
- `stress_mixed_preemption -- --ignored` at `f927801`: both arches pass (item 7 above, stamped).
