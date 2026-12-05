# Future registry split — waitset graph out of the registry, narrow notification ports

> **Status:** done on branch `plan-future-registry-split` (2026-12-05, PR #209); evidence log and review round of 2026-12-05 in `plans/future-registry-split-impl.md`. Written 2026-12-05 against `main@ba1f46c` (PRs #207 and #208 are merged).
> **Origin:** item 3 of the kernel coupling survey that followed PR #205 (`docs/architecture/design-review-checklist.md`). Items 1 and 2 are `plans/task-lifecycle-extraction.md` and `plans/syscall-host-seam.md`.
> **Evidence base:** a read of `kernel/src/future/mod.rs`, `kernel/src/future/waitset.rs`, `kernel/src/ports/driven.rs`, `kernel/src/kernel_services.rs`, `kernel/src/ipc/mailbox_manager.rs` and `kernel/src/ipc/ipc_manager.rs`. Function names are cited instead of line numbers because these files change often; re-verify every claim before editing. Nothing here was built or run by the author of this plan. Claims the author could not prove are marked **unverified** and routed to the milestone that must prove them.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/ipc-and-futures.md` first.

## Goal

Two coupling problems around the future registry are closed:

- **A. The waitset graph is separate from the registry.** The rules of waitsets (attach, detach, cascade, take, drop) live in one module that runs over a narrow slot-access trait. They are unit-tested with a fake slot store: no arena, no task manager, no `services()`.
- **B. The notification ports are narrow and generic.** `ForNotifyingFutures` (five methods, one of them IPC-specific, implemented three times as a no-op) is replaced by small ports that each consumer names for what it needs. The registry has no downcast to a concrete future type in its port adapters.

Behaviour on both architectures does not change. This is a refactor: no ABI change, no change in `system/`, `protocol/*` or `usrlib`, and no change in what user space observes.

## Correction to the survey

The survey called `future/mod.rs` "the largest file (1,425 lines)". About 960 of those lines are tests. The production code is about 500 lines. The size is not the problem. The problem is that registry tests cannot run without the global kernel (79 `services()` calls in 54 tests), and that three unrelated rules share one struct. The plan targets that, not line count.

## Today

### The registry holds three jobs

`FutureRegistry` (`kernel/src/future/mod.rs`) owns:

1. **Slot storage and indexes.** `arena`, `by_owner`, `by_group`, `register`, `consume`, `get`, `borrow_mut`, `discard_owned`, `reclaim_group`, `is_live`.
2. **Waiter parking and waking.** `waiters`, `register_waiter`, `discard_waiter`, `notify`, `notify_with_status`, `notify_inner`, the `ForWakingTasks` port.
3. **The waitset graph.** `attach`, `detach`, `take_pending`, `drop_waitset`, `is_waitset`, `cascade_to_waitsets`, the `parents` row on every `FutureEntry`, and the unlinking inside `consume_inner`. It reaches into the arena entries of both the parent and the child, and downcasts through `as_waitset` / `is_waitset` helper functions. `future/waitset.rs` holds only the `WaitsetFuture` data type and the `ParentLink` row.

The waitset rules (depth one, 16 children, an already-complete child records its event at attach, a stale event is skipped at take) can only be tested through a full registry.

### `ForNotifyingFutures` is wide and half-IPC

`ports/driven.rs`:

```rust
pub(crate) trait ForNotifyingFutures: Send + Sync {
    fn register(&self, future: Box<dyn Future + Send + Sync>, owner: FutureOwner) -> Option<FutureHandle>;
    fn notify(&self, handle: FutureHandle);
    fn complete_ipc_message(&self, handle: FutureHandle, message: Message);
    fn abandon(&self, handle: FutureHandle);
    fn is_live(&self, handle: FutureHandle) -> bool;
}
```

- `IpcManager` calls only `register` (two sites, both for error futures).
- `MailboxManager` calls all of them: `register` (parked receive), `abandon` (mailbox removal), `is_live` (prune), and `complete_ipc_message` immediately followed by `notify` in `notify_waiters`.
- The production adapter, `FutureRegistryNotifierUseCase` in `kernel_services.rs`, implements `complete_ipc_message` by borrowing the registry, **downcasting to `IpcMessageFuture`** and calling `complete`. The generic notification port knows the concrete IPC type.
- `complete_ipc_message` and `notify` are two separate `borrow_mut` calls on the registry. The completion-future path is documented to stamp and wake in one borrow; the IPC path is not.
- Test doubles `NoopIpcNotifier` (`ipc_manager.rs`) and `NoopNotifier` (`mailbox_manager.rs`) each write five no-op methods. The mailbox tests use the real registry through `services()` (`real_notifier`).

### The timer adapter is non-atomic

`FutureRegistryTimerUseCase::complete_timer_future` (`kernel_services.rs`) calls `borrow_mut(handle)` and `future.complete()` in one registry borrow and `notify(handle)` in a second. Only the second takes `FUTURE_SECTION`.

### Test-only production surface

`FutureRegistry::new()`, `impl Default for FutureRegistry`, `NoopWakeController` and `DEFAULT_WAKE_CONTROLLER` have no non-test caller: production builds the registry with `new_with_wake_controller`. This breaks the rule "each production item has a non-test caller". **Unverified:** confirm with `rg 'FutureRegistry::(new|default)\(' kernel arch` at M0.

## Design

### A. The waitset graph

New module `kernel/src/future/waitset_graph.rs` (or extend `future/waitset.rs`; keep the split by role: data type in `waitset.rs`, rules in the new file). Declare it in `future/mod.rs`.

The rules run over one trait, kept small, that the registry implements over its arena:

```rust
pub(crate) trait FutureSlots {
    fn is_live(&self, handle: FutureHandle) -> bool;
    fn is_completed(&self, handle: FutureHandle) -> Option<bool>;
    fn waitset_mut(&mut self, handle: FutureHandle) -> Option<&mut WaitsetFuture>;
    fn parents_mut(&mut self, handle: FutureHandle) -> Option<&mut ParentRow>;
}
```

Shape notes. The names are indicative; the responsibilities are not.

- `waitset_mut` returns `None` both for a dead handle and for a live non-waitset future. The graph needs to tell the two apart in `attach` (`ParentNotFound` for both, `ChildInvalid` vs `NestingForbidden` for the child). Add a `kind(handle) -> Option<SlotKind>` method (`Waitset`, `Leaf`) instead of overloading `None`, or return a small enum from one lookup. Keep the trait at five methods or fewer.
- `ParentRow` is the existing `Option<Vec<ParentLink>>` with the three helper methods that `FutureEntry` has now (`add_parent`, `take_parents`, `set_parents`). Keep the row on `FutureEntry`: `plans/adaptive-arenas.md` folded the parents table into the entry on purpose, and this plan does not undo that.

The graph functions are free functions or associated functions on a unit struct:

```rust
pub(crate) fn attach(slots: &mut impl FutureSlots, set: FutureHandle, child: FutureHandle, tag: u32)
    -> Result<AttachOutcome, AttachError>;
pub(crate) fn detach(slots: &mut impl FutureSlots, set: FutureHandle, child: FutureHandle) -> Result<(), AttachError>;
pub(crate) fn take_pending(slots: &mut impl FutureSlots, set: FutureHandle) -> WaitsetTake;
pub(crate) fn cascade(slots: &mut impl FutureSlots, completed: FutureHandle) -> Vec<FutureHandle>;
pub(crate) fn unlink_child(slots: &mut impl FutureSlots, child: FutureHandle, parents: ParentRow);
pub(crate) fn detach_all(slots: &mut impl FutureSlots, set: FutureHandle);
```

The graph **returns effects instead of performing them**: `attach` returns whether the set became signalled (the caller notifies it), and `cascade` returns the parents to wake. The registry does the waking through its own `notify_inner`, so the graph never touches waiters or the wake port. This keeps the graph a pure function of the slot store, which is what makes the fake-store tests simple.

`FutureRegistry` keeps its current public methods (`attach`, `detach`, `take_pending`, `drop_waitset`, `is_waitset`) as thin delegates that take `FUTURE_SECTION` where they do now and call the graph. Callers (`syscall/hosts.rs`, `kernel.rs`) do not change.

`consume_inner` calls `unlink_child` instead of reaching into parent entries. `notify_inner` calls `cascade` and notifies the parents it returns. `drop_waitset` keeps its order: detach every child, notify the set, then consume it.

**Section discipline.** Today `attach`, `drop_waitset`, `reclaim_group`, `discard_*`, `consume` and `notify*` take `FUTURE_SECTION`; `detach`, `take_pending`, `is_waitset` and `is_live` do not. Keep exactly that, method by method. Do not "fix" it in this PR. If it looks wrong, write a `docs/todo/` file.

### B. Narrow ports

Replace `ForNotifyingFutures` with:

```rust
pub(crate) trait ForRegisteringFutures: Send + Sync {
    fn register(&self, future: Box<dyn Future + Send + Sync>, owner: FutureOwner) -> Option<FutureHandle>;
}

pub(crate) trait ForSettlingReceives: Send + Sync {
    fn deliver(&self, handle: FutureHandle, message: Message);
    fn abandon(&self, handle: FutureHandle);
    fn is_live(&self, handle: FutureHandle) -> bool;
}
```

- `deliver` replaces the pair `complete_ipc_message` + `notify`. The adapter calls one new registry method that gives the message to the future **and** wakes its waiters under one `FUTURE_SECTION` acquire and one arena borrow. Mailbox behaviour does not change: it popped a message and delivered it in this order today.
- `IpcManager` holds only `&'static dyn ForRegisteringFutures`. `MailboxManager` takes both ports, bundled like `SchedulerPorts`: `MailboxPorts { registrar, receives }`. `IpcManager::new_with_notifier` becomes `new` taking the same bundle; rename only if no caller breaks. **Unverified:** the number of `new_with_notifier` call sites in tests (`rg new_with_notifier kernel`).
- **No downcast in the adapter.** Add a default method to the `Future` trait:

  ```rust
  fn accept_message(&mut self, _message: Message) -> bool { false }
  ```

  `IpcMessageFuture` overrides it to call `complete` and return `true`. The registry method behind `deliver` calls `accept_message` and then `notify_inner`. A non-IPC future ignores the message and returns `false`; the adapter ignores the result, as `complete_ipc_message` ignored a failed downcast. This is symmetric with `Future::report` (PR #208), which already carries `Message` through the trait.
- **Timer port.** Add `FutureRegistry::complete(handle)`: borrow once, call `future.complete()`, then `notify_inner`, all under one `FUTURE_SECTION` acquire. `FutureRegistryTimerUseCase` calls it. `ForCompletingExpiredTimers` keeps its name and signature: the scheduler's `ports.timer_handler` and its two test handlers do not change.
- `FutureRegistryNotifierUseCase` is renamed or split into two adapters, one per new port, in `kernel_services.rs`. `KernelServices` does not grow.

### C. Remove the test-only surface

Delete `FutureRegistry::new()`, `impl Default`, `NoopWakeController` and `DEFAULT_WAKE_CONTROLLER` from production. Registry unit tests build the registry with `new_with_wake_controller` and a recording waker defined in the `#[cfg(test)]` module. The recorder holds the woken handles, so registry tests assert wakes without a task manager, a scheduler or `services()`.

### Registry tests after the split

- Waitset rules: tested in `waitset_graph.rs` against a `FakeSlots` store (a `Vec` of enum slots). No `KernelCell`, no arena.
- Registry mechanics (ownership indexes, group reclaim, waiter parking, status stamping): tested with `new_with_wake_controller(&RECORDER)`. Target: the tests that currently call `setup()` and `services()` and only need wake observation move to the recorder. Tests that really need a task state change (a wake that must flip `Blocked` to `Ready`) stay as adapter-level tests with the global services.
- Mailbox tests: replace `real_notifier()` with a recording fake of the two new ports. Keep one adapter-level test with the real registry.

## Decisions taken

- **D1 — Waitset rules are a pure layer over `FutureSlots`.** They return effects (who to notify) and do not call the wake port. The alternative, giving the graph the wake port, couples it to scheduling again.
- **D2 — Parent rows stay on `FutureEntry`.** Moving them to a side map undoes `plans/adaptive-arenas.md` D6 and adds a second structure to keep in step.
- **D3 — `FutureRegistry` keeps its public method names.** The refactor is internal to `future/`; `syscall/hosts.rs` and `kernel.rs` change nothing. This keeps the diff reviewable and keeps this PR independent of the syscall PR.
- **D4 — `deliver` merges "complete" and "notify".** Both callers did the pair back to back; the merged call closes the two-borrow gap and gives the fake one thing to record. It is a behaviour-neutral change because IF=0 already excluded interleaving.
- **D5 — `Future::accept_message` over a `dyn Any` hook.** One default method on the existing trait removes the downcast, and the trait already knows `Message`. A generic `Box<dyn Any>` delivery would be less type-safe.
- **D6 — Two ports, not one `ForNotifyingFutures` with default methods.** `IpcManager` needs one operation. A second trait is cheaper than five-method fakes.
- **D7 — No `FUTURE_SECTION` changes.** Same locking, method for method.

## Verification principles

- Each commit passes `cargo xtask check`, run per commit with the output captured to a file and the exit code recorded (`cargo xtask check > out.log 2>&1; echo $?`). Never read a verdict from a truncated tail.
- The final head also passes `cargo xtask verify` on a quiet host. Follow `AGENTS.md` Toolchain notes: run it alone, confirm no `qemu-system-x86` process and a low load average first, capture the log to a file, read the verdict from the stage list.
- The registry is on every path: IPC, sleep, waitsets, `Exit`, `Kill`. The integration suites (shell, IPC, `ctrl_c`, ATA, `ne2k`, the waitset-using daemons) on both architectures are the behavioural proof. The `[IRQGUARD]` line must stay silent.
- **Comment baseline.** `xtask/style-baseline.txt` freezes the existing comments per file (`future/mod.rs` 11, `ipc/mailbox_manager.rs` 9, `kernel_services.rs` 6). A comment moved into a **new** file counts as new and fails the gate. Delete comments instead of moving them (the baseline only ratchets down) and keep the one-line `unsafe` doc comments where the rules require them. Run `cargo xtask check-style --update-baseline` when it reports a decrease, with no `--allow-increase`.

## Milestones

One commit each, bare imperative subjects, no prefix. After each commit run the retro step-end mode (`.opencode/skills/retro/SKILL.md`) and append friction events to `plans/future-registry-split-impl.md`.

### M0 — Pin the behaviour and settle the unverified claims

1. Run `rg 'FutureRegistry::(new|default)\(' kernel arch`; record whether `new()` and `Default` have a production caller.
2. Run `rg new_with_notifier kernel`; record the call sites.
3. List the existing registry tests that pin: the cascade (a completed child wakes the set once), the already-complete child recorded at attach, the stale-event skip in `take_pending`, `drop_waitset` order, `consume` unlinking a child from its parents, `reclaim_group` waking cross-group waiters, and the mailbox prune and abandon paths. Add the missing ones, using the current API. These must pass unchanged after the last commit; that is the neutrality proof.
4. Add one test for the exact order of the IPC delivery today (message visible on the future, waiter woken) so M2's `deliver` is checked against it.

Gate: `cargo xtask check`.

### M1 — Extract the waitset graph (change A)

1. Add `FutureSlots`, `SlotKind` and the graph functions in `future/waitset_graph.rs`, plus the `FutureSlots` implementation over the registry arena in `future/mod.rs`.
2. Rewire `attach`, `detach`, `take_pending`, `drop_waitset`, `is_waitset`, `consume_inner` and `notify_inner` to the graph. Delete `as_waitset`, `is_waitset` (free function) and `cascade_to_waitsets` from the registry.
3. Move the pure-waitset tests to the graph module against `FakeSlots`; list them in the impl log. A moved test is deleted from `mod.rs` in the same commit.
4. The graph module has no `unsafe` and does not mention `KernelCell`, `services()` or `ForWakingTasks`.

Because the graph has a production caller in the same commit, there is no dead code between commits.

Gate: `cargo xtask check`; the M0 tests pass unchanged.

### M2 — Narrow the ports (change B)

1. Add `Future::accept_message`, the registry methods `deliver` and `complete`, and the two new ports in `ports/driven.rs`.
2. Rewrite the adapters in `kernel_services.rs`; `FutureRegistryTimerUseCase` calls `complete`; the notifier adapter no longer names `IpcMessageFuture`.
3. Rewire `IpcManager` and `MailboxManager` to the new ports (`MailboxPorts`). Delete `ForNotifyingFutures`, `NoopIpcNotifier` and `NoopNotifier`.
4. Replace the mailbox tests' `real_notifier()` with a recording fake of `ForRegisteringFutures` + `ForSettlingReceives`. Keep one real-registry test.
5. Add unit tests: `deliver` stamps the message and wakes in one call; `deliver` to a dead handle and to a non-IPC future are silent no-ops; `complete` marks and wakes.

Gate: `cargo xtask check`; the M0 tests, including the IPC order test, pass unchanged.

### M3 — Remove the test-only surface (change C)

1. Delete `new()`, `Default`, `NoopWakeController` and `DEFAULT_WAKE_CONTROLLER` (only if M0 confirmed no production caller).
2. Give the registry tests a `RecordingWaker` and move every test that only needed a wake observation off `services()`. Record in the impl log how many `services()` calls remain in `future/mod.rs` tests, and why each one remains. The survey baseline is 79 calls in 54 tests.
3. Update the `unsafe` and comment baselines if `check-style` reports a decrease.

Gate: `cargo xtask check`.

### M4 — Documentation

1. `docs/architecture/ipc-and-futures.md`: replace "woken by the child-to-waitset cascade in `FutureRegistry::notify`" with the new owner (the waitset graph module, invoked from the registry's notify). Describe the two ports and `Future::accept_message` in one short paragraph.
2. Grep `docs/` and `AGENTS.md` for `ForNotifyingFutures`, `complete_ipc_message` and `cascade_to_waitsets`; update each hit. Old files under `plans/` are history; leave them.
3. Answer the seven review questions of the design checklist in the PR description.

Gate: `cargo xtask check`.

### V — Merge evidence

1. Confirm a quiet host.
2. `cargo xtask verify > <scratch>/verify.log 2>&1; echo $?`. Read the stage list in the log; a truncated log means the suite never ran.
3. Quote the per-arch results of the suites that use waitsets and IPC, with exact commands. If no suite names a waitset directly, grep `apps/` and `tests-integration/tests` for `waitset` and list which suites reach it.
4. If `[IRQGUARD]` appears in any boot log, stop: the refactor changed an interrupt property.

## Risks

- **Borrow nesting.** The graph borrows two entries in turn (parent, then child). `FutureSlots` methods return `&mut` into the arena, so the graph must not hold one result across a call that borrows another. Today's code copies out before the second borrow (`child_completed`, then the parent borrow, then the child again). Keep that shape; do not "simplify" it into two live references.
- **Wake order.** `notify_inner` wakes the handle's waiters first and then cascades to its waitsets. Keep that order in the new `notify_inner` and in `deliver`.
- **Stale-handle behaviour.** `take_pending` loops past events whose child is dead. `cascade` drops links whose parent is dead. Both are pinned by tests in M0.
- **Test-only surface.** The graph's `FakeSlots` and the recorders live in `#[cfg(test)]`. No production item may exist only for them.
- **The unrelated `Kernel::mark_resched` static.** `SchedulerWakerUseCase` still calls it. Do not touch it here (survey item 7).
- **x86_32.** Trait objects and `Box<dyn Future>` are already used here; the change adds no atomics, no floating point and no `cpuid`. `deliver`/`complete` are cold relative to the context switch. State the release kernel size before and after on both arches in the PR.

## Out of scope

Each is a separate PR from the survey or a follow-up:

- Splitting waiter parking out of the registry. `waiters` stays on `FutureRegistry`; it is small and tied to `notify_inner`.
- Retiring the `services()` locator, the group-memory port, the owned port-grant table and the resched port (survey items 1C, 4, 5, 6, 7).
- Reviewing which registry methods take `FUTURE_SECTION`. Write a `docs/todo/` file if the audit finds a hole.
- Surfacing a failed IPC delivery (a message popped and then lost when the handle is dead). The prune before the pop makes it unreachable today; a todo file may track hardening.

If the work finds a related issue, write a `docs/todo/` file; do not widen this PR (checklist, section 8).

## Definition of done

- The waitset rules live in `future/waitset_graph.rs`, run over `FutureSlots`, and are tested with a fake store that uses no arena and no global.
- `ForNotifyingFutures`, `complete_ipc_message` and the downcast in `kernel_services.rs` are gone; `IpcManager` names one single-method port.
- `FutureRegistry` has no production item whose only caller is a test.
- Every M0 test passes unchanged on the last commit.
- `cargo xtask check` is green on every commit; `cargo xtask verify` is green on the final head, with the evidence in the PR.
- The `unsafe` and comment counts in `xtask/style-baseline.txt` do not rise; the release kernel size on both arches is recorded.
- `docs/architecture/ipc-and-futures.md` names the new owners.
- `plans/future-registry-split-impl.md` holds the evidence and friction logs, and the PR description follows `.github/pull_request_template.md`.

> Review round of 2026-12-05 (PR #209 review), settled differently than written above: the two registry-side M0 tests pass with identical assertions and expected values but their recording wiring changed — the constructor line and per-test `recorder.take()` reads replaced the global static, as the review itself required (R2). And `Future::accept_message` returns unit, not the `bool` D5 sketched: no caller read the value (R7).
