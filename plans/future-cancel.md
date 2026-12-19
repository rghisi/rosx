# Future cancel — `FutureCancel` releases a pending future the caller no longer wants

> **Status:** planned (2026-12-17). Written against `main@5b94486`. Nothing in this plan is built yet.
> **Origin:** user space cannot drop a pending future. A receive or accept that nobody will complete swallows the next message on its mailbox, a started timer cannot be abandoned, and two documented workarounds exist because of it: the "retain accept futures across waitset iterations" rule (`docs/architecture/network-and-ip.md`) and the `UNWATCH` ack that exists only to release a pending receive (`docs/architecture/input.md`). A TCP client daemon makes both worse (many connections, many deadlines).
> **Evidence base:** `kernel/src/future/mod.rs` (`Future` trait, `FutureRegistry`), `kernel/src/future/waitset_graph.rs`, `kernel/src/ipc/message_future.rs`, `kernel/src/ipc/mailbox_manager.rs` (`discard_futures`, `remove`), `kernel/src/ipc/ipc_manager.rs:121,143,160`, `kernel/src/scheduler/timer.rs` (`discard_futures`), `kernel/src/kernel.rs` (`wait_future`, `kill_task`), `kernel/src/kernel_services.rs:52` (`abandon`), `kernel/src/syscall/{mod,futures,hosts}.rs`, `system/src/{syscall_numbers,error}.rs`, `usrlib/src/{syscall,error}.rs`, `apps/shell/src/launcher.rs:176`, `apps/inputd/src/mux.rs`, `apps/waitset/src/main.rs`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first. Run the `design-review` skill before you change the syscall edge or the `Future` trait.
> **Depends on:** `plans/waitable-timer.md` (PR #228). Execute this plan after that one merges: the timer class below needs `TimerStart` to exist, and M0 re-bases on `main`. Syscall number 45 is free on `main@5b94486`; re-check it at M0.

## Goal

A. `FutureCancel(handle)` is a new syscall. It releases a pending time, receive or accept future: the handle dies, the kernel forgets the future everywhere it was parked, and a message that arrives later is not swallowed.
B. Cancelling a completed future answers `FutureAlreadyCompleted` and leaves the future for the caller to consume. Cancelling a waitset child detaches it. A thread blocked on the future is woken with `FutureCancelled`.
C. The shell's foreground watcher is the first consumer: it cancels its pending control receive instead of draining it through the `UNWATCH` ack.

Not changed: the `protocol/input` wire (the `UNWATCH` ack stays on the wire), the timer queue, the waitset graph, new `unsafe`, the 486 floor. `system` gains one syscall number and three error codes; that is an ABI change approved by the maintainer for this plan.

## Today

- A user future is consumed only by `WaitFuture`, or swept when its task or group dies (`FutureRegistry::discard_owned`, `reclaim_group`). There is no per-future release while the task lives.
- Receive and accept futures share one structure. `IpcManager::accept_message_async` and `receive_message_async` both call `MailboxManager::pop_front_async`, which registers an `IpcMessageFuture` and parks its handle in `MailboxManager::waiters` (`mailbox_manager.rs:40`). `MailboxManager::discard_futures` already prunes handles from every parked list (`:113`); today only the death sweep calls it (through `IpcManager::discard_parked_futures`, `ipc_manager.rs:121`).
- `notify_waiters` delivers a message to the first parked future that `is_live` (`mailbox_manager.rs:121`). A handle that stays parked and unread receives the message and keeps it: this is the "swallow".
- `TimerManager::discard_futures` (`timer.rs:34`) removes handles from the queue; today the death sweep is its only caller (`lifecycle/adapters.rs:67`).
- `consume_inner` already unlinks a child from its waitset parents (`future/mod.rs`, `waitset_graph::unlink_child`), so consuming a child detaches it.
- `IpcMessageFuture::is_completed` is `message.is_some() || error.is_some()`; `report()` maps to `Message` or `Failed`. `TimeFuture` is `{completed, owner}` and reports `Nothing`.
- The shell's `wait_for_foreground` (`launcher.rs:176`) keeps one pending `ipc_receive_message` on its `inputd` watcher connection. When the child exits it sends `UNWATCH`, then blocks in `wait_for_message(control)` until `inputd` answers `UNWATCHED`, because that message is the only thing that completes the receive. `inputd` also answers `UNWATCHED` to a reader it then forgets.
- `ErrorCode` future group: `FutureCapacityExhausted = 0x0401`, `FutureAlreadyConsumed = 0x0402`. Syscall numbers in use run to `RomRelease = 44`.

**Unverified:** (each settled at M0)
1. Whether `WaitFuture`, `IsFutureCompleted` or `Kill` check that the handle's future belongs to the caller's group, and what each answers for a foreign handle. `FutureCancel` follows the same convention; read `futures.rs` handlers and `lifecycle.kill`.
2. That an accept future on a binding is parked in the same `MailboxManager::waiters` list as a connection receive (it reads so: both go through `pop_front_async`; settle with a unit test on each).
3. The cost of the two discard scans: `TimerManager::discard_futures` retains over every queue entry and `MailboxManager::discard_futures` over every parked list. Expectation: bounded by `FUTURE_SLOTS = 1024`. M0 measures both with 1000 entries.
4. That cancelling a future a second thread is blocked on (`register_waiter`) wakes it through `notify_inner` without a stale `waiters` entry left behind.

## Design

### Syscall

`FutureCancel` (number 45, `Domain::Futures`): `a1 = packed future handle`. Returns `0` on success, otherwise an error register value:

| Answer | When |
|---|---|
| `0` | The future was pending and is released. The handle is dead unless a waiter still holds it (see below). |
| `FutureAlreadyCompleted` (`0x0403`) | The future completed (message delivered, timer fired, error stamped). Nothing changes; the caller still consumes it with `WaitFuture`. |
| `FutureNotCancellable` (`0x0404`) | A waitset, a task-completion future, or any other class not listed. `Kill` is the tool for a task; `WaitsetDrop` for a waitset. |
| `FutureAlreadyConsumed` (`0x0402`, existing) | The handle names no live future (stale generation, bad index). |

`FutureCancelled` (`0x0405`) is not a `FutureCancel` answer. It is what `WaitFuture` returns on a future that was cancelled while the caller was blocked on it.

### Kernel

- `Future` gains `fn cancel_class(&self) -> CancelClass` with the default `CancelClass::Refused`, and `fn cancel(&mut self) {}`. `TimeFuture` answers `Timer`; `IpcMessageFuture` answers `Parked`. `TaskCompletionFuture` and `WaitsetFuture` keep the default. The registry decides from the class; the syscall edge never downcasts (`syscall-edge.md`).
- `IpcMessageFuture` and `TimeFuture` gain a `cancelled` flag. `cancel()` sets it. `is_completed()` is true when `cancelled`; `report()` answers `Failed(FutureCancelled)` first. A cancelled future therefore wakes waiters through the ordinary completion path.
- `Kernel::cancel_future(handle) -> Result<(), CancelError>` is the one body, like `Kernel::timer_start`. It runs `without_preemption` and, in this order:
  1. look the handle up (`FutureAlreadyConsumed`); refuse a waitset or `Refused` class (`FutureNotCancellable`); a completed future answers `FutureAlreadyCompleted`;
  2. remove the handle from where it is parked: `Timer` calls `TimerManager::discard_futures(&[handle])`; `Parked` calls `IpcManager::discard_parked_futures(&[handle])`;
  3. if no task is blocked on the handle, `consume` it (the slot and its waitset parent link go; this is the common case);
  4. otherwise detach it from its waitset parents, `cancel()` it and `notify` it: each blocked waiter wakes, its own `consume` returns the future, and `WaitFuture` reports `FutureCancelled`.
- Routing, per the syscall-edge invariants: `decode` is pure (a bad packed handle answers `FutureAlreadyConsumed` in decode), `handle` only maps the result, `KernelFuturesHost` holds the `kernel()` call, and `FuturesHost` gains one method, `cancel(handle)`.
- Cost, stated per operation (checklist section 3): O(waiters of the handle) + O(timer queue entries) or O(parked entries over all mailboxes). Both scans are bounded by `FUTURE_SLOTS = 1024`; M0 states the measured figure and M1 adds a unit test with 1000 entries (the IF=0 bound rule).
- Single core, IF=0: nothing interleaves between steps 1 and 4, so a message cannot arrive between the parked-list removal and the consume.

### `usrlib`

`Syscall::future_cancel(handle: UserFutureHandle) -> Result<(), CancelError>` with `CancelError { AlreadyCompleted, NotCancellable, Consumed }` in `usrlib/src/error.rs`, built from `ErrorCode` like `WaitsetError`. `WaitFuture` wrappers learn to surface `FutureCancelled` (the existing `IpcReceiveError`/`TaskExitError` conversions get a `Cancelled` arm; M2 lists the exact enums).

### Consumer

`apps/shell/src/launcher.rs` `wait_for_foreground`: after `waitset_drop`, when `receive_still_pending`, call `Syscall::future_cancel(control)` and then `ipc_disconnect`. Keep the `UNWATCH` send so `inputd` clears its watcher; drop the blocking `wait_for_message(control)` drain and the `unwatch_sent` condition on it. The `UNWATCHED` reply to a disconnected connection fails in `inputd` and `forget` runs, which is the existing eviction path. The wire is unchanged; dropping the ack is the follow-up todo.

### Invariants this plan keeps

- The kernel is the single authority on validity: user space carries opaque handles and never checks future state itself.
- A future's report is read through `Future::report`; no downcast in the syscall edge.
- Every release path of a future is listed and checked (checklist section 2): consume by `WaitFuture`, group reclaim, death sweep, mailbox removal, and now cancel. M1's tests drive each class through cancel and then through the death sweep to prove no double free and no stale parked or timer entry.
- Futures stay notification-driven; cancel completes a blocked waiter through `notify_inner`, never by polling.

## Milestones

### M0 — pin the behaviour

Re-base on `main` after `plans/waitable-timer.md` merged; re-read this plan's line references. Tests that pass on unchanged code:

1. Kernel unit test: a parked receive that stays parked takes the next delivered message (the swallow), then a second message is delivered to the next parked future. This is the behaviour cancel exists to avoid.
2. Kernel unit tests for items 2 and 4 of **Unverified**: an accept future and a receive future sit in the same parked structure; a task blocked on a handle is woken by `complete`.
3. Read how `WaitFuture`, `IsFutureCompleted` and `lifecycle.kill` treat a handle from another group; record the convention (item 1).
4. Measure `TimerManager::discard_futures` and `MailboxManager::discard_futures` with 1000 entries (item 3); record in the evidence log.
5. Confirm syscall number 45 and error codes `0x0403`..`0x0405` are unused.

Gate: `cargo test -p kernel -- --test-threads=1` passes with the new tests; the evidence log holds the convention, the two measurements and the number check.

### M1 — kernel mechanism (no syscall yet)

Run the `design-review` skill first.

1. `system/src/error.rs`: `FutureAlreadyCompleted`, `FutureNotCancellable`, `FutureCancelled`, with the `from_code` arms and the exhaustive-list test.
2. `kernel/src/future/mod.rs`: `CancelClass`, the two trait methods, `TimeFuture` and `TaskCompletionFuture`/`WaitsetFuture` classes with unit tests per class.
3. `kernel/src/ipc/message_future.rs`: the `cancelled` flag, `cancel`, `is_completed`, `report`, tests.
4. `kernel/src/kernel.rs`: `Kernel::cancel_future` per the design, with unit tests: pending timer (no waiter, then with a waiter), pending receive, pending accept, completed future, waitset child (waitset still wakes on its other children, the cancelled child is gone), waitset itself, task-completion future, stale handle, and the 1000-entry bound.

Gate: `cargo xtask check` green; `cargo test -p kernel -- --test-threads=1` passes; `Kernel::cancel_future` has no non-test caller until M2 wires the syscall edge, and the repo rule is that production API has a non-test caller, so M1 and M2 land in one push (two commits, one push) and the gate is judged on the M2 head.

### M2 — syscall edge and `usrlib`

1. `system/src/syscall_numbers.rs`: `FutureCancel = 45`, `TryFrom`, round-trip list.
2. `kernel/src/syscall/futures.rs`: `Request::Cancel`, decode, `FuturesHost::cancel`, handle, fake-host tests for each answer; `mod.rs` routes the number to `Domain::Futures`; `hosts.rs` forwards.
3. `usrlib/src/syscall.rs` and `error.rs`: `future_cancel`, `CancelError`, the `Cancelled` arms on the wait conversions.

Gate: `cargo xtask check` green; `cargo test -p kernel -- --test-threads=1` and `cargo test -p usrlib` pass.

### M3 — user-space proof of the swallow fix

1. `apps/waitset` (the self-test app) gains cancel cases, each printing `ok`/`fail`: cancel a pending receive, send a message, receive again on the same connection and get the message (the swallow, fixed); cancel a pending accept the same way; cancel a timer and see no wake; cancel a completed future and get `AlreadyCompleted`, then consume it; cancel a waitset child and see the set wait on its other child; cancel a waitset and get `NotCancellable`; cancel a handle twice and get `Consumed` the second time.
2. The existing waitset integration test asserts the new lines on both arches.

Gate: the waitset integration test passes on x86_64 and with `ROSX_ARCH=x86_32` (follow the `qemu-integration-debugging` skill); `cargo xtask check` green.

### M4 — the shell consumer

1. Edit `wait_for_foreground` as designed. Keep `report_wait` and the kill path.
2. Existing integration cases that cover foreground launch and Ctrl+C (`shell_background` and the ctrl-c cases) pass on both arches. Add one assertion if none covers "a second foreground command works right after the first exits": the watcher connection is reused or reopened and the next command's Ctrl+C still lands.

Gate: those integration cases pass on both arches; `cargo xtask check` green; `grep -n "wait_for_message(control)" apps/shell/src/launcher.rs` finds only the interrupt read inside the loop.

### M5 — documentation

1. `docs/architecture/ipc-and-futures.md`: invariant for cancel (what it releases, the three classes, `AlreadyCompleted` leaves the future, waiter wake with `FutureCancelled`).
2. `docs/architecture/syscall-edge.md`: the number, the host method.
3. `docs/architecture/input.md`: the shell no longer needs the ack to drain its receive; the ack stays for wire stability. Update the `UNWATCH` invariant to say so.
4. `docs/architecture/network-and-ip.md`: the "retain accept futures" rule is now a convention, not a necessity; link the todo.

Gate: `cargo xtask check` green.

### V — merge evidence

`cargo xtask verify` through the `xtask-verify` skill on the final head. Record verdict, head SHA, exit code and elapsed time in the evidence log. Run the `retro` step report.

## Out of scope

- Dropping the `UNWATCH` ack from `protocol/input` (a wire change): `docs/todo/inputd-unwatch-ack-can-go.md`.
- Letting `ne2kd` and `ipd` stop retaining accept futures across waitset iterations: `docs/todo/serve-loops-can-cancel-instead-of-retaining-accepts.md`.
- Cancelling task-completion futures or waitsets: refused by design (`Kill`, `WaitsetDrop` exist).
- Cross-group authorisation beyond what `WaitFuture` does today.
- TCP and `tcpd`, the largest later consumer.
