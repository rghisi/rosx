# Task lifecycle extraction — one teardown body behind narrow ports

> **Status:** implemented on PR #207 (milestones M0–M3 and merge evidence in `plans/task-lifecycle-extraction-impl.md`); review round of 2026-12-04 applied. Written 2026-12-03 against `main@ded79bd`.
> **Origin:** refactoring survey of the core kernel against `docs/architecture/design-review-checklist.md` (PR #205); this is item 1A, the first of several separate PRs.
> **Evidence base:** a read of `kernel/src/kernel.rs`, `kernel_services.rs`, `state.rs`, `ports/driven.rs`, `task_manager.rs`, `scheduler/scheduler.rs` and `docs/architecture/exit-status-and-ownership.md`. Every line number below was read at `ded79bd`; re-verify before editing. Nothing here was built or run by the author of this plan.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md` and `docs/architecture/design-review-checklist.md` first.

## Goal

Task death has one implementation, owned by a `TaskLifecycle` component. It names every collaborator by a narrow trait and is unit-tested with recording fakes, without `services()`, `kernel()`, `KERNEL_PTR` or the global memory manager. `Kernel` keeps only what needs the execution state: the context switch, the preemption scope and the caller-is-running check.

Behaviour on both architectures does not change. This is a pure refactor.

## Today

`Kernel::terminate_with_status` (`kernel/src/kernel.rs:331`) and `Kernel::kill_task` (`kernel.rs:377`) each spell out the same teardown by hand:

| Step | `terminate_with_status` | `kill_task` |
|---|---|---|
| 1 stamp and notify the completion future | `notify_with_status(completion, status)` (`:340`), completion read from `TaskManager` | `notify_with_status(completion, interrupted_status())`, completion passed in |
| 2 mark the task `Terminated` | `:344` | `:396` |
| 3 `reap_task_resources(task, completion)` | `:346` | `:398` |
| 4 `platform::portio::revoke(task)` | `:347` | `:399` |
| 5 if the group has no live member: `reclaim_group` then `release_group_allocations` (`unsafe`) | `:349-352` | `:402-405` |
| 6 `scheduler.handle_termination(task)` | not here: the scheduler does it on `SwitchOutcome::Terminated` (`scheduler.rs:181`) | `:407` |

Steps 1-5 are duplicated. A resource added to one path and not the other is the leak the checklist warns about ("when you add a path that creates a resource, list each path that releases it"). `reap_task_resources` (`:360`) is already shared, but it, `portio::revoke` and the group gate are reached through globals.

Consequences for testing: every death-path test in `kernel.rs` (about 20, from `:560` to `:1120`) builds the whole kernel through `kernel_services::init()` and a leaked `Kernel`, then reads global state to assert. The ordering invariant in `docs/architecture/exit-status-and-ownership.md` ("stamp and notify before touching any child resource") has no test that fails when the order is wrong in isolation.

## Design

### Module

New module `kernel/src/lifecycle/` (declare it in `kernel/src/lib.rs`):

- `lifecycle/mod.rs` — `TaskLifecycle`, `LifecyclePorts`, `KillError`, and the unit tests with recording fakes.
- `lifecycle/adapters.rs` — the production implementations of the ports over the existing `KernelCell` managers, and `TaskLifecycle::production()`.

Port traits go in `kernel/src/ports/driven.rs`, next to the existing ones, with the same `Send + Sync` supertraits. Each trait is small and a fake needs no `unimplemented!()`.

### Ports

Names follow the existing `For...` convention. The signatures are the intended shape; adjust names, not responsibilities.

> **Renamed in review (impl-log D6):** the resource-discard port and its parts carry the verb `discard`, not `reap` — in this code base "reap" means "consume a completion future's exit report", the opposite of what this port does. References to the old `Kernel::reap_task_resources` method below are history: that is where the body came from.

```rust
pub(crate) trait ForReadingTaskRecords: Send + Sync {
    fn state(&self, task: TaskHandle) -> TaskState;
    fn group(&self, task: TaskHandle) -> Option<GroupId>;
    fn completion_future(&self, task: TaskHandle) -> Option<FutureHandle>;
    fn group_has_live_members(&self, group: GroupId) -> bool;
    fn mark_terminated(&self, task: TaskHandle);
}

pub(crate) trait ForSettlingCompletions: Send + Sync {
    fn owner_of(&self, completion: FutureHandle) -> Option<TaskHandle>;
    fn settle(&self, completion: FutureHandle, status: i32);
}

pub(crate) trait ForDiscardingTaskResources: Send + Sync {
    fn discard(&self, task: TaskHandle, spare_completion: Option<FutureHandle>);
}

pub(crate) trait ForRevokingPortGrants: Send + Sync {
    fn revoke(&self, task: TaskHandle);
}

pub(crate) trait ForReleasingGroupResources: Send + Sync {
    fn release(&self, group: GroupId);
}

pub(crate) trait ForRetiringTasks: Send + Sync {
    fn retire(&self, task: TaskHandle);
}
```

Notes on each:

- `ForReadingTaskRecords` is lifecycle-specific. Do not widen the scheduler's `ForManagingTasks` (it has three methods and a different consumer).
- `ForDiscardingTaskResources::discard` is the body of today's `reap_task_resources` (`kernel.rs:360-375`) moved verbatim into the adapter: `discard_waiter`, `close_connections_of`, `discard_owned`, then, if the orphan list is non-empty, `discard_parked_futures` and the timer `discard_futures`. Its internal order is part of the contract (`docs/architecture/exit-status-and-ownership.md`, "Death resource sweep"). Do not reorder it and do not split it in this PR.
- `ForReleasingGroupResources::release` runs `FutureRegistry::reclaim_group(group)` and then `MemoryManager::release_group_allocations(group.value())`, in that order, as today. The `unsafe` call lives only in this adapter.
- `ForRetiringTasks::retire` is `Scheduler::handle_termination`.
- `ForSettlingCompletions` replaces the registry calls `completion_owner` and `notify_with_status`. `settle` must keep stamping and waking in the same registry borrow (invariant in `exit-status-and-ownership.md`); the adapter calls the existing `notify_with_status` once.

### `TaskLifecycle`

```rust
pub(crate) struct LifecyclePorts {
    pub(crate) records: &'static dyn ForReadingTaskRecords,
    pub(crate) completions: &'static dyn ForSettlingCompletions,
    pub(crate) discarder: &'static dyn ForDiscardingTaskResources,
    pub(crate) ports: &'static dyn ForRevokingPortGrants,
    pub(crate) groups: &'static dyn ForReleasingGroupResources,
    pub(crate) scheduler: &'static dyn ForRetiringTasks,
}

pub(crate) struct TaskLifecycle { ports: LifecyclePorts }

impl TaskLifecycle {
    pub(crate) fn new(ports: LifecyclePorts) -> Self;
    pub(crate) fn production() -> Self;
    pub(crate) fn terminate(&self, task: TaskHandle, status: i32);
    pub(crate) fn kill(&self, completion: FutureHandle, running: Option<TaskHandle>) -> Result<(), KillError>;
}
```

`terminate` and `kill` call one private `teardown(task, status, completion)`:

1. `completions.settle(completion, status)` when a completion exists.
2. `records.mark_terminated(task)`.
3. `discarder.discard(task, completion)`.
4. `ports.revoke(task)`.
5. `records.group(task)`; if `Some(group)` and `!records.group_has_live_members(group)`, `groups.release(group)`.

`terminate(task, status)` reads the completion with `records.completion_future(task)` and calls `teardown`. It does not call `scheduler.retire`: the scheduler retires on `SwitchOutcome::Terminated`, and retiring twice would be a behaviour change.

`kill(completion, running)` reproduces `kill_task`'s checks in the same order, then `teardown` with `status = system::exit::interrupted_status()`, then `scheduler.retire(task)`:

1. `completions.owner_of(completion)` is `None` → `KillError::TargetTerminated`.
2. `Some(owner) == running` → `KillError::TargetRunning`.
3. `records.state(owner)` is `Terminated` → `TargetTerminated`; `Running` → `TargetRunning`.

`KillError` moves to `lifecycle/mod.rs`. Keep `crate::kernel::KillError` resolving (re-export) only if a caller needs it; `kernel/src/syscall.rs:375` is the only production caller, so prefer updating the `use` and deleting the re-export.

### What stays in `Kernel`

`Kernel` gains a field `lifecycle: TaskLifecycle`, built in `Kernel::new` with `TaskLifecycle::production()`. Do not add it to `KernelServices`: that struct is the locator the survey wants to shrink.

- `terminate_with_status(&mut self, status) -> !` keeps `preemption_enabled = false`, the `current_task.take()` / restore around the teardown (the task is "current" while its future wakes run), and `switch_to_scheduler()` with `unreachable!()`. Between the take and the restore it calls `self.lifecycle.terminate(task_handle, status)`.
- `terminate_and_yield` is unchanged.
- `kill_task(&mut self, completion)` keeps the `preemption_enabled` save, clear and restore, and calls `self.lifecycle.kill(completion, self.execution_state.current_task)`. Restore the flag on every return path, including the early `Err` returns; today the checks run before the flag is cleared, so keep the checks inside `kill` and the flag scope around the whole call, which is equivalent because the checks do not read the flag.
- `reap_task_resources` leaves `Kernel`. Its one other caller is a test at `kernel.rs:1020`; move that test to the adapter tests (M3).

### What this PR does not touch

- `load_elf_program` (`kernel.rs:240`), `task.rs:297` and `memory/program_memory.rs:68` call `release_group_allocations` on the load-failure path. That is the `ForGroupMemory` work (survey item 4). Leave them.
- `Kernel::mark_resched` and the static `KERNEL_PTR` (survey item 7).
- `schedule_with_task_handle`, sleep, wait and the resched code.
- Anything in `system/` or `protocol/*`. There is no ABI or wire change.
- `platform::portio::GRANTS` stays a module static; the adapter calls the existing `portio::revoke`. Making it an owned component is survey item 6.

## Decisions taken

- **D1 — Lifecycle owns termination only.** Admission (`schedule_with_task_handle`) is not part of it. Task creation and teardown share no code today, and moving both would hide a behaviour-neutral refactor behind a large diff.
- **D2 — Six small ports, not one `Teardown` trait.** A single wide trait would make each fake implement steps a test does not care about, which the checklist forbids. If the six-field `LifecyclePorts` proves painful in the tests, record the pain in the friction log and propose a merge as a follow-up; do not merge inside this PR.
- **D3 — `Kernel` owns the `TaskLifecycle` value, `KernelServices` does not.** No growth of the locator.
- **D4 — Trait objects, not generics.** The teardown is a cold path (once per task death), so a vtable costs nothing, and `SchedulerPorts` already uses the same shape. This keeps `Kernel` non-generic and the x86_32 binary unchanged in kind.
- **D5 — Scheduler retirement stays asymmetric.** `kill` retires the task itself, `terminate` leaves it to the scheduler. The asymmetry is today's behaviour; do not "fix" it here. If it looks wrong, write a `docs/todo/` file.

## Verification principles

Each milestone commit must pass `cargo xtask check` (the gate), run per commit with its output captured to a file and the exit code recorded (`cargo xtask check > out.log 2>&1; echo $?`). Never read a verdict from a truncated tail. The final head also needs `cargo xtask verify` on a quiet host (see `AGENTS.md`, Toolchain notes: run it alone, confirm no `qemu-system-x86` process and a low load average first, capture the log to a file, read the verdict from the stage list).

## Milestones

One commit each, bare imperative subjects, no prefix. After each commit run the retro step-end mode (`.opencode/skills/retro/SKILL.md`) and append friction events to `plans/task-lifecycle-extraction-impl.md`.

### M0 — Pin the behaviour with characterisation tests

Before moving code, add tests in `kernel.rs`'s existing test module that fail if the shared sequence changes. The existing death-path tests already cover parts of it; list which ones before adding new ones, and add only what is missing:

1. Ordering at the registry: after `terminate_with_status` and after `kill_task`, a waiter parked on the victim's completion future is woken with the status, and the victim's own futures are consumed, with the completion future spared.
2. The last-live-member gate: with two tasks in one group, killing the first leaves the group's memory and futures; killing the second releases them. (The tests near `kernel.rs:831-903`, `load_group_leader`, may already do this. Reuse them.)
3. Port grants: the victim's grants are revoked on both paths (check whether a test exists; `platform::portio` tests alone do not prove the call).

Gate: `cargo xtask check` green. These tests must pass unchanged on the code before and after M2, which is what proves the refactor behaviour-neutral.

Record in the impl log the list of existing tests that already pin each of the five steps.

### M1 — Add the ports and the `TaskLifecycle` with fakes (committed with M2)

1. Add the six traits to `ports/driven.rs`.
2. Add `lifecycle/mod.rs` with `TaskLifecycle`, `LifecyclePorts`, `KillError` and `teardown`, `terminate`, `kill`.
3. Add unit tests with one recording fake (a `RefCell`/`KernelCell<Vec<Event>>` of an `Event` enum, in the `#[cfg(test)]` module) that implements all six ports and logs each call:
   - `terminate` logs exactly `[Settle, MarkTerminated, Reap, Revoke, ReleaseGroup]` for a last-member task, and omits `ReleaseGroup` when `group_has_live_members` is true.
   - `terminate` with no completion future skips `Settle` and still runs the rest.
   - `terminate` of a task with no group skips the release.
   - `kill` returns `TargetTerminated` for an unknown completion, `TargetRunning` for the running task, `TargetTerminated` for a `Terminated` owner, `TargetRunning` for a `Running` owner, and in each case logs nothing.
   - `kill` of a `Ready` task logs the same five events and then `Retire`, and `Settle` carries `interrupted_status()`.
   - `terminate` logs no `Retire`.
4. `TaskLifecycle` has no production caller until M2, and a production item with no non-test caller is banned (warnings are errors, no `#[allow]`). So M1 and M2 land as **one commit**, "Extract the task lifecycle behind narrow ports". Work them in the order below, but commit once, with the gate green. Record this in the impl log.

Gate: `cargo xtask check`.

### M2 — Production adapters and the switch-over (committed with M1)

1. `lifecycle/adapters.rs`: one small struct per port over the existing `&'static KernelCell<...>` managers and the free function `platform::portio::revoke`. Obtain the cells through `services()` once, when `production()` is built, and leak the adapters the same way `kernel_services::init` leaks its use cases (`Box::leak`), so `LifecyclePorts` holds `&'static` references.
2. The group-release adapter holds the one `unsafe { release_group_allocations(...) }` call. Give that item the `///` doc comment the style gate requires: at most 6 lines, linking `docs/rationale/group-stamped-program-memory.md` (check that the rationale still describes the group release; if it does not, add a short `docs/rationale/` file for it instead).
3. Add `lifecycle: TaskLifecycle` to `Kernel`. Update the one `Kernel { ... }` literal in `Kernel::new` and the literal in the `kernel.rs` test module (`:473`).
4. Rewrite `terminate_with_status` and `kill_task` as described above. Delete `Kernel::reap_task_resources` and the two copies of steps 1-5. Update `syscall.rs:375` for the `KillError` path.
5. Move `kernel.rs:1020`'s test of the discard body next to the `TaskResourceDiscarder` adapter, still using the global services (it is an adapter test).
6. Update the `unsafe` baseline: two `unsafe` blocks in `kernel.rs` go away and one appears in the adapter, a net decrease. Run `cargo xtask check-style` and, if it reports the baseline can ratchet down, run `cargo xtask check-style --update-baseline` and commit `xtask/style-baseline.txt` in this same commit. Do not pass `--allow-increase`. New files count only after `git add`.
7. Check the 32-bit hazards and the dependency-arrow rules (`xtask/arch-rules.txt`): the new module is inside `kernel`, which depends only on `system`, so no arrow changes.

Gate: `cargo xtask check` green, and the M0 tests pass unchanged.

### M3 — Documentation and the checklist pass

1. Update `docs/architecture/exit-status-and-ownership.md`. Every statement that names `Kernel::terminate_with_status`, `Kernel::kill_task` or `Kernel::reap_task_resources` as the owner of the teardown must name `TaskLifecycle` instead, in the invariants and in the "Task kill" and "Death resource sweep" paragraphs. The ordering invariants stay word for word.
2. In `docs/architecture/scheduling-and-interrupts.md`, check whether it names the same functions; update it if so.
3. Run a final grep for the old names: `rg 'reap_task_resources|Kernel::kill_task' docs plans AGENTS.md`. Old plan files (`plans/*.md`) are history; do not edit them.
4. Answer the seven review questions of `docs/architecture/design-review-checklist.md` in the PR description.

Gate: `cargo xtask check`.

### V — Merge evidence

1. Confirm a quiet host as described in `AGENTS.md`.
2. `cargo xtask verify > <scratch>/verify.log 2>&1; echo $?`. Read the stage list in the log; a truncated log means the suite never ran.
3. The death paths are exercised by the `ctrl_c`, `exit_status`, `kill_resource_sweep` (name may differ; grep `tests-integration/tests`) and `future_ownership` suites on both arches. Confirm those suites appear in the log and passed. Quote exact commands and results in the PR.
4. If a boot-log line `[IRQGUARD]` appears, stop: the refactor changed an interrupt-discipline property.

## Risks

- **IF=0 and borrow nesting.** Today the teardown makes sequential `borrow_mut` calls on separate `KernelCell`s. Each adapter must borrow its cell for the duration of its own call only, never across another port call, or a nested borrow panics. The adapters must not hold a `Ref` returned by a previous port call.
- **The `current_task` take/restore in `terminate_with_status`.** Futures woken by `settle` may look at the current task. Keep the take before `lifecycle.terminate` and the restore after, exactly as the code does now.
- **`kill` flag scope.** `preemption_enabled` must be restored on every path out of `kill_task`, including `Err`. The restored value is the value saved at entry.
- **Test-only surface.** Do not leave a port, constructor or helper whose only caller is a test. See M1.
- **Hidden global in the fake tests.** The `lifecycle` unit tests must not call `services()`, `kernel()`, `kernel_services::init()` or touch `MEMORY_MANAGER`. If one does, the extraction failed its purpose.
- **x86_32 / 486.** No new instructions, no 64-bit atomics, no floating point, and no `cpuid`. Trait objects add a vtable call per teardown step; that is not on a hot path.

## Out of scope and follow-ups

Tracked in the survey this plan came from, each a separate PR:

- `ForGroupMemory` port for task, stack and loader memory (item 4), which also absorbs the three load-failure `release_group_allocations` calls.
- `SyscallHost` and the future result method (item 2).
- Waitset split and notifying-port narrowing (item 3).
- Owned `GrantTable` behind the revoke port, resched port, scoped no-preempt guard, scheduler port injection (items 6 and 7).
- Retiring the `services()` locator (items 1C and 5).

If the work finds a related issue, write a `docs/todo/` file; do not widen this PR (checklist, section 8).

## Definition of done

- `Kernel::terminate_with_status` and `Kernel::kill_task` contain no teardown sequence of their own; the sequence exists once, in `TaskLifecycle::teardown`.
- `lifecycle` unit tests run with no `services()`, `kernel()` or global memory manager.
- All M0 tests pass before and after M2 with no edit.
- `cargo xtask check` green on every commit; `cargo xtask verify` green on the final head, evidence quoted in the PR.
- The `unsafe` count in `kernel` does not rise.
- `docs/architecture/exit-status-and-ownership.md` names the new owner.
- `plans/task-lifecycle-extraction-impl.md` holds the evidence log and the friction log, and the PR description follows `.github/pull_request_template.md`.
