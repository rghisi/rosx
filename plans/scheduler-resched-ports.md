# Scheduler and resched ports — kernel-owned adapters, an injected resched request, a scoped no-preempt helper

> **Status:** proposed. Written 2026-12-06 against `main@bd0a67a` (PRs #207 to #210 are merged).
> **Origin:** item 7 of the kernel coupling survey that followed PR #205 (`docs/architecture/design-review-checklist.md`). Items 1 to 6 are `plans/task-lifecycle-extraction.md`, `plans/syscall-host-seam.md`, `plans/future-registry-split.md`, `plans/group-memory-port.md`, `plans/kstatsd-host-seam.md` and `plans/port-authority.md`.
> **Evidence base:** a read of `kernel/src/kernel.rs`, `kernel/src/kernel_services.rs`, `kernel/src/state.rs`, `kernel/src/scheduler/{mod,scheduler}.rs`, `kernel/src/kconfig.rs`, `arch/*/src/main.rs`, `arch/x86_64/src/cpu.rs` and `docs/architecture/scheduling-and-interrupts.md`. Function names are cited instead of line numbers; re-verify every claim before editing. Nothing here was built or run by the author of this plan. Claims the author could not prove are marked **unverified** and routed to the milestone that must prove them.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/scheduling-and-interrupts.md` first. The invariants in the second file are the ones this plan must not weaken.

## Goal

Four small couplings around the scheduler and the resched request are closed:

- **A. The resched request is an injected port, not a global lookup.** Waking a task asks for a reschedule through `ForRequestingResched`. No code path reaches the `Kernel` singleton just to set a flag.
- **B. The scheduler factory takes ports, not statics.** `scheduler/` no longer names `crate::kernel` or its `KERNEL_*` statics. The kernel-side adapters live in one composition module.
- **C. Preemption is switched off by a helper, not by hand.** Two copies of "save flag, clear it, run, restore" become one tested helper.
- **D. The kernel adapters leave `kernel.rs`.** `kernel.rs` stops being the home of four port implementations.

Behaviour on both architectures does not change. `Kernel::maybe_resched()` stays the only forced context-switch site, kernel code still runs with IF=0, and `[IRQGUARD]` stays silent. This is a refactor. There is no ABI change, no change in `system/` or `protocol/*`, and no change in the arch crates: `KConfig` keeps its `scheduler_factory` field and the arch crates keep passing `mfq_scheduler`.

## Today

### The wake path reaches for the kernel singleton

`SchedulerWakerUseCase` (`kernel/src/kernel_services.rs`) implements `ForWakingTasks`:

```rust
fn wake_tasks(&self, handles: Vec<TaskHandle>) {
    self.scheduler.borrow_mut().wake_tasks(handles);
    crate::kernel::Kernel::mark_resched();
}
```

`Kernel::mark_resched` (`kernel/src/kernel.rs`) is an associated function with no receiver. It reads the static `KERNEL_PTR`, and only if non-null sets `kernel().execution_state.need_resched = true`. So a port implementation, built in `kernel_services::init` before any `Kernel` exists, depends on a global set later by `Kernel::setup`. The "inert before the kernel exists" behaviour is a test (`mark_resched_is_inert_before_the_kernel_exists`), not a type-level fact. `need_resched` is a plain `bool` in `ExecutionState`.

### The scheduler factory names the kernel statics

`kernel/src/scheduler/mod.rs` has `kernel_ports(context_switcher, timer_handler)`, which builds `SchedulerPorts` from the arguments plus `&crate::kernel::KERNEL_TIME_SOURCE`, `&crate::kernel::KERNEL_TIMER_EXPIRY` and `&crate::kernel::KERNEL_TASK_MANAGER`. `mfq_scheduler` and `fifo_scheduler` call it. `SchedulerFactory` is `fn(&'static dyn ForSwitchingTaskContext, &'static dyn ForCompletingExpiredTimers) -> Box<Scheduler>`, so the factory pattern ("pluggable by `KConfig`") is half done: the two ports the caller passes are injected, the three it does not are hard-wired to a sibling module.

### `kernel.rs` hosts four port adapters

`KernelContextSwitcher` (`ForSwitchingTaskContext`), `KernelTimeSource`, `KernelTimerExpiry` and `KernelTaskManager` are defined, with their `pub(crate) static` instances, at the top of `kernel.rs`. Each forwards to `kernel()` or `services()`. They are composition glue, not part of `Kernel`.

### Preemption is toggled by hand

The pair "read `execution_state.preemption_enabled`, set it false, do work, restore it" appears in `schedule_with_task_handle` and `kill_task` (`kernel.rs`). `terminate_with_status` sets it false and diverges (no restore). `start` sets it false once. A restore missed on an early path is a silent bug: preemption stays off. PR #207 already had to keep the restore on every path of `kill_task` by hand.

### What is already done

The survey also listed `Kernel`'s `#[cfg(not(test))]` port fields and `KConfig`'s port fields. PR #208 removed the `cfg` attributes; `plans/port-authority.md` removes the fields. Neither is in this plan.

## Design

### A. `ForRequestingResched` and `ReschedFlag`

Add to `kernel/src/ports/driven.rs`:

```rust
pub(crate) trait ForRequestingResched: Send + Sync {
    fn request_resched(&self);
}
```

Add a tiny owned type, in `kernel/src/state.rs` next to `ExecutionState` (or a new `resched.rs`):

```rust
pub(crate) struct ReschedFlag { pending: KernelCell<bool> }

impl ReschedFlag {
    pub(crate) const fn new() -> ReschedFlag;
    pub(crate) fn take(&self) -> bool;
}

impl ForRequestingResched for ReschedFlag {
    fn request_resched(&self) { *self.pending.borrow_mut() = true; }
}
```

- `KernelCell<bool>`, not an atomic: the flag is touched only with IF=0 on one core, like the other kernel-owned cells, and it avoids adding any atomic to the 486 baseline.
- `kernel_services::init` leaks one `ReschedFlag` and gives it to `SchedulerWakerUseCase` (as `&'static dyn ForRequestingResched`) and to `KernelServices` as a field `resched: &'static ReschedFlag`. This adds one leaf object to the composition root's output; it is what `Kernel::new` needs to read, and it goes away with the survey's locator item. Record that in the PR.
- `ExecutionState.need_resched: bool` becomes `resched: &'static ReschedFlag`. `maybe_resched` reads and clears it with `take()` at the same point where it reads and clears the bool today (first check, before the preemption check, as now: the order is `if !need_resched return; if !preemption_enabled return; need_resched = false`). **Careful:** today a call with preemption disabled leaves `need_resched` set so the intent survives until preemption is on. `take()` clears on read, so the code must not call `take()` before the preemption check. Add a `peek()` (or check preemption first) and clear only after both checks pass. M0 pins this order with a test.
- `Kernel::mark_resched` and the `KERNEL_PTR.is_null()` guard are deleted. **Behaviour change to preserve:** today a wake before the `Kernel` singleton exists is dropped (the flag is never set). With the flag created in `init`, an early wake would set it. `Kernel::setup` (the point where `KERNEL_PTR` is set today) resets the flag, so the first `maybe_resched` sees the same state as before. M0 pins "early wake does not survive setup".
- **Unverified:** that no assembly or arch code reads `ExecutionState` fields by offset. The x86_64 `swap_context` only places the `state` pointer in an `asm!` comment (a compiler barrier); the author did not read `arch/x86_32`. M0 reads `arch/x86_32/src/cpu.rs` and `docs/rationale/x86_32-context-switch.md`. If any offset assumption exists, keep `ExecutionState`'s field order and size and stop to ask.

### B. The factory takes ports

Change the factory type in `kernel/src/scheduler/mod.rs`:

```rust
pub type SchedulerFactory = fn(SchedulerPorts) -> Box<Scheduler>;

pub fn mfq_scheduler(ports: SchedulerPorts) -> Box<Scheduler> {
    Box::new(Scheduler::new(mlfq_strategy::MlfqStrategy::new(), ports))
}
```

- `kernel_ports()` and its use of `crate::kernel::KERNEL_*` are deleted. `SchedulerPorts::new` (already `pub`) takes all five ports.
- `Kernel::new` builds the `SchedulerPorts` from the kernel-owned adapters (section D) and calls `(kconfig.scheduler_factory)(ports)`.
- **The arch crates do not change.** `KConfig { scheduler_factory: scheduler::mfq_scheduler }` still names a function item; only its signature changed. Confirm with `cargo xtask check` on both architectures (the gate's build surfaces).
- `wire_scheduler_for_tests` (`scheduler/mod.rs`) builds its ports with the test context switcher and `SchedulerPorts::noop()`-style fakes; it no longer needs `services().timer_handler` if its tests do not need timer completion. **Unverified:** whether any test relies on the real timer handler through `fifo_scheduler(&CTX, services().timer_handler)`; M0 checks.
- After this change `scheduler/` names `crate::kernel` and `services()` only in `Scheduler::run` (the main-thread loop, `services().scheduler.borrow_mut().step()`), which is composition-root code and stays (out of scope).

### C. `Kernel::without_preemption`

Add one helper on `Kernel`:

```rust
fn without_preemption<R>(&mut self, run: impl FnOnce(&mut Kernel) -> R) -> R {
    let previous = self.execution_state.preemption_enabled;
    self.execution_state.preemption_enabled = false;
    let result = run(self);
    self.execution_state.preemption_enabled = previous;
    result
}
```

- `schedule_with_task_handle` and `kill_task` use it. The closure body is today's body; early returns inside become the closure's return value, so the restore cannot be skipped.
- `terminate_with_status` keeps its explicit `preemption_enabled = false` with no restore (it diverges into the scheduler; the next task start sets the flag). `start` keeps its single assignment. Neither fits the helper, and the plan does not force them.
- Unit tests: the flag is restored to `true` when it was `true`, to `false` when it was `false`, and the closure runs with the flag `false`; a nested call restores each level; the closure's return value passes through.

### D. Kernel adapters in one module

Move `KernelContextSwitcher`, `KernelTimeSource`, `KernelTimerExpiry` and `KernelTaskManager`, with their statics, to a new `kernel/src/kernel_ports.rs` (declare it in `lib.rs`). Bodies do not change. `Kernel::new` references them there. `kernel.rs` keeps `kernel()`, `KERNEL_PTR`, `Kernel` and its methods.

The adapters still call `kernel()` and `services()`. That is accepted: they are the composition layer. The gain is that the `Kernel` type's file no longer defines port implementations, and `scheduler/` no longer reaches into them.

## Decisions taken

- **D1 — `KernelCell<bool>`, not an atomic.** IF=0, one core, no atomics on the 486 baseline.
- **D2 — The flag is created in `init` and held in `KernelServices`.** The waker is built there before any `Kernel` exists, so the flag cannot be a `Kernel` field. Accepted growth of the composition root; removed by the locator item.
- **D3 — `setup` resets the flag.** Preserves "a wake before the kernel exists is dropped".
- **D4 — `maybe_resched` keeps its read order.** The flag is cleared only after both the pending check and the preemption check pass, as today.
- **D5 — The factory type changes, the arch crates do not.** The function item coerces to the new `fn(SchedulerPorts)`.
- **D6 — The helper is closure-shaped, not an RAII guard.** An RAII guard would borrow `&mut self.execution_state` across the body, which needs `&mut self` too.
- **D7 — `terminate_with_status` and `start` stay as they are.**
- **D8 — Adapters move, bodies do not.** No behaviour change in a move commit.

## Verification principles

- Each commit passes `cargo xtask check`, run per commit with the output captured to a file and the exit code recorded (`cmd > out.log 2>&1; echo $?`). Never read a verdict from a truncated tail. Because `SchedulerFactory` is a public type consumed by both arch crates, the gate's build of both surfaces is part of the proof.
- The final head also passes `cargo xtask verify` on a quiet host, with the head SHA recorded next to the verdict (`AGENTS.md`, Toolchain notes). Hand-launched suites write their own start and end stamps.
- The resched path is on every wake. The suites that prove it: `ipc_wake_latency` (compare its numbers before and after; an unexplained shift is a failure), `stress_mixed_preemption`, `bench_baseline`, `shell_background`, `ctrl_c`, and the whole of `cargo xtask verify` on both architectures.
- `[IRQGUARD]` must stay silent. It is the sentinel for the IF=0 discipline.
- `maybe_resched` remains the only forced context-switch site: `rg 'switch_to_scheduler' kernel` before and after must list the same call sites in the same functions.
- The `unsafe` count must not rise; comments are frozen per file and only ratchet down, so do not carry a comment into a new file. `kernel_services.rs` has comments in its baseline; leave them.
- 486: no atomics, no floating point, no `cpuid`. Report the release kernel size before and after on both arches.

## Milestones

One commit each, bare imperative subjects, no prefix. After each commit run the retro step-end mode (`.opencode/skills/retro/SKILL.md`) and append friction events to `plans/scheduler-resched-ports-impl.md`.

### M0 — Pin the behaviour and settle the unverified claims

1. Read `arch/x86_32/src/cpu.rs`'s `swap_context` and `docs/rationale/x86_32-context-switch.md`; record whether any code reads `ExecutionState` by offset.
2. `rg 'need_resched|mark_resched' kernel arch` and list every reader and writer.
3. Check which tests use `wire_scheduler_for_tests` and `fifo_scheduler(&CTX, services().timer_handler)` and whether any needs the real timer handler.
4. Pin with tests (add what is missing): `maybe_resched` returns early with the flag untouched when preemption is off; the flag survives until preemption is on, then triggers one preemption check and clears; `should_preempt() == false` clears the flag without switching; a wake before the kernel exists does not set a flag the first `maybe_resched` sees (adapt the existing `mark_resched_is_inert_before_the_kernel_exists`); `kill_task` and `schedule_with_task_handle` restore `preemption_enabled` to its previous value, both when it was `true` and when it was `false`.

Gate: `cargo xtask check`. These tests pass unchanged (apart from call shape) on the last commit.

### M1 — The adapters move (change D)

Move the four adapters and their statics to `kernel_ports.rs`; update `Kernel::new` and the scheduler module's temporary references. No logic change.

Gate: `cargo xtask check`.

### M2 — The factory takes ports (change B)

Change `SchedulerFactory`, `mfq_scheduler`, `fifo_scheduler`; delete `kernel_ports()`; build `SchedulerPorts` in `Kernel::new`; update `wire_scheduler_for_tests`. Add a test that a factory built with a recording `SchedulerPorts` runs the algorithm against exactly those ports (the existing scheduler tests use the same pattern; reuse it).

Gate: `cargo xtask check` (both arch surfaces must build).

### M3 — The resched port (change A)

Add `ForRequestingResched`, `ReschedFlag`, the `KernelServices.resched` field and the waker change; replace `ExecutionState.need_resched`; delete `Kernel::mark_resched`; reset the flag in `setup`. Tests: `ReschedFlag` request/take; the waker requests a resched through a recording fake of the port; `setup` clears an early request; every M0 test passes.

Gate: `cargo xtask check`.

### M4 — The no-preempt helper (change C)

Add `without_preemption` and its tests; use it in `schedule_with_task_handle` and `kill_task`. Run `rg 'preemption_enabled = ' kernel/src/kernel.rs` and record the remaining sites with the reason each stays.

Gate: `cargo xtask check`.

### M5 — Documentation

1. `docs/architecture/scheduling-and-interrupts.md`: describe the resched request as the `ForRequestingResched` port with the `ReschedFlag`, the scheduler factory's `SchedulerPorts` argument, and the helper; keep every invariant word for word (in particular "`maybe_resched` is the only forced context-switch site").
2. Grep `docs/` and `AGENTS.md` for `mark_resched`, `need_resched`, `KERNEL_TIME_SOURCE`, `kernel_ports`; update each hit. Files under `plans/` are history.
3. Answer the seven review questions of the design checklist in the PR description.

Gate: `cargo xtask check`.

### V — Merge evidence

1. Confirm a quiet host. Record the head SHA.
2. `date -Is > verify.start; cargo xtask verify > verify.log 2>&1; echo "exit=$?" >> verify.log; date -Is > verify.end`. Read the stage list; a truncated log means the suite never ran.
3. Quote per-arch results for the suites named above and `ipc_wake_latency` before and after.
4. `[IRQGUARD]` must stay silent; `rg switch_to_scheduler kernel` unchanged.
5. Record the release kernel size before and after on both arches.

## Risks

- **Losing a pending resched.** Clearing the flag before the preemption check drops an intent that must survive until preemption is back on. Decision D4 and the M0 test exist for this.
- **A spurious early resched.** Not resetting the flag in `setup` changes first-boot behaviour. Decision D3 and the M0 test.
- **A forced switch site.** The change must not add a `switch_to_scheduler` call or move one. The `rg` check in V is the guard.
- **Merge conflicts with sibling PRs.** `plans/port-authority.md` changes `Kernel::new` (port fields and the lifecycle constructor) and the kernel test stub; this plan changes `Kernel::new` (scheduler ports, the flag) and the same stub's `ExecutionState` literal. Land them in either order; the second rebases. Re-run the gate after the rebase.
- **A public type change.** `SchedulerFactory` is `pub`. Only `kconfig.rs` and the two arch `main.rs` files use it; M0 confirms with `rg SchedulerFactory`.
- **Test-only surface.** Fakes and `wire_scheduler_for_tests` are `#[cfg(test)]`. `ReschedFlag::take` has a production caller (`maybe_resched`).
- **x86_32.** No atomics, no floating point, no `cpuid`.

## Out of scope

- `Scheduler::run` and the main-thread loop's use of `services()`.
- Removing the `Kernel` singleton or `KERNEL_PTR` (`kernel()` has many callers; the locator item).
- Changing the scheduling algorithms, the timer manager or `should_preempt`.
- The port-grant table (`plans/port-authority.md`) and the kstatsd seam (`plans/kstatsd-host-seam.md`), separate PRs.
- A `NoPreempt` change to `terminate_with_status` or `start`.

If the work finds a related issue, write a `docs/todo/` file; do not widen this PR (checklist, section 8).

## Definition of done

- `Kernel::mark_resched` and the `need_resched` bool are gone; waking a task requests a resched through `ForRequestingResched`.
- `scheduler/` does not name `crate::kernel`; `SchedulerFactory` takes `SchedulerPorts`; the arch crates are unchanged.
- The four kernel adapters live in `kernel_ports.rs`.
- `schedule_with_task_handle` and `kill_task` use `without_preemption`, which has its own tests.
- Every M0 test passes on the last commit; `maybe_resched` remains the only forced switch site.
- `cargo xtask check` is green on every commit; `cargo xtask verify` is green on the final head, with the head SHA and evidence in the PR.
- The `unsafe` and comment counts do not rise; release kernel size on both arches is recorded.
- `docs/architecture/scheduling-and-interrupts.md` names the new pieces.
- `plans/scheduler-resched-ports-impl.md` holds the evidence and friction logs, and the PR description follows `.github/pull_request_template.md`.
