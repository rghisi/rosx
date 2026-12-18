# Future cancel — implementation evidence log

Parent document: `plans/future-cancel.md`. Base: `main@5b94486`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Checklist §2 (release paths): every release path of a future stays listed — consume by `WaitFuture`, group reclaim, death sweep (`FutureRegistry::discard_owned`, `reclaim_group`), mailbox removal (`MailboxManager::remove` via `ForSettlingReceives::abandon`), timer expiry, and (from M1) cancel. `FutureRegistry::consume_inner` is the one unlink site; M1's `cancel_future` must route through it, never free the arena entry directly.
- Checklist §3 (cost claims, IF=0 bound): `TimerManager::discard_futures` and `MailboxManager::discard_futures` scan under a masked section; the bound is `FUTURE_SLOTS = 1024` entries and the M0 measurements below are the stated figure. M1 adds the 1000-entry bound test next to `Kernel::cancel_future`.
- Checklist §5 (contracts): M0 adds no wire change and nothing to `system`; the syscall number and error codes are only confirmed free here. The `system` additions in M2 are the ABI change the plan carries with maintainer approval.
- `ipc-and-futures.md` invariants kept by M0's tests: futures are notification-driven (delivery and completion wake through `FutureRegistry::notify_inner`); the arena entry keyed by the slot is the single source of truth (the swallow test reads the message back through the registry, not through the mailbox).
- `exit-status-and-ownership.md`: untouched by M0; M1's cancel keeps the rule that future slots are owned by loaded-image groups and swept with the group.
- Measurement head: the discard measurements were taken at `113422c` (the rebased plan commit) with only the temporary measurement tests in the tree; they are host-side numbers of the same code M1 will call, and a measurement is valid only for the commit it was taken on, so M1 re-measures if it changes the scan.
- M1 adds the cancel release path (checklist §2): `Kernel::cancel_future` is the one body; the class from `FutureRegistry::cancel_class` routes both the discard scan (Timer vs Parked) and the release (consume when no waiter, `FutureRegistry::cancel` when a waiter does), so the discard and the release follow the one predicate that created the class.
- M1's `TimeFuture::cancel` sets a separate `cancelled` flag instead of reusing `completed`: the report must distinguish a firing (`Nothing`) from a cancel (`Failed(FutureCancelled)`), and `is_completed` covers both so the ordinary wake path serves the cancelled waiter.
- M2 lands in the same push as M1 (plan, M1 gate): `Kernel::cancel_future` has no non-test caller until the syscall edge wires `KernelFuturesHost::cancel`, and the repo rule is that production API has a non-test caller. The M1 commit alone therefore cannot pass `cargo xtask check` (dead-code on the new API); it is committed with `--no-verify` for that reason alone and the gate is judged on the M2 head, as the plan states. No gate was loosened: the M2 tree passes the full check.
- The usrlib mirror enums that surface a wait on a cancelled future are exactly `IpcReceiveError` (from `wait_for_message`) and `TaskExitError` (from `wait_for_exit_status`); both gain a `Cancelled` arm, and `CancelError` is the new `future_cancel` mirror (plan, M2).

## Milestones

### M0 — pin the behaviour

Rebased `claude/future-cancel-plan` onto `origin/main@d68d2c3` (PR #228 waitable-timer and PR #230 merged; the plan's dependency is satisfied). Re-read the plan's line references against the rebased tree: `mailbox_manager.rs:40` (`waiters`), `:113` (`discard_futures`), `:121` (`notify_waiters`), `ipc_manager.rs:121` (`discard_parked_futures`), `timer.rs:34` (`discard_futures`), `kernel_services.rs:52` (`ForSettlingReceives` impl), `launcher.rs:176` (`wait_for_foreground`) — all still exact.

Edits (tests on unchanged code, no production change):

1. `kernel/src/ipc/mailbox_manager.rs`: `a_parked_receive_buries_the_next_message_and_the_one_after_reaches_the_next_parked_future` — with the real registry, two receives park on one mailbox; the first push buries its message in the first parked future (the mailbox queue is empty afterwards and the future holds the message: the swallow), the next push reaches the second parked future. This is the behaviour cancel exists to avoid.
2. `kernel/src/ipc/ipc_manager.rs`: `accept_and_receive_park_in_one_waiters_structure_and_discard_prunes_either` — an accept future on a binding and a receive future on a connection are both reachable through the one `MailboxManager::waiters` structure (each is delivered to by its own `push_back`), and `discard_futures` prunes a parked receive by identity so a later message is not delivered to it. Settles Unverified item 2.
3. `kernel/src/future/mod.rs`: `delivering_a_message_wakes_the_blocked_task_and_leaves_no_waiter_entry` — a task blocked on an `IpcMessageFuture` handle is woken to Ready by `deliver` and the `waiters` entry is gone afterwards, so a later cancel-notify cannot wake a stale entry. Settles Unverified item 4 (the `complete` wake of a `TimeFuture` was already pinned by `registry_complete_marks_the_future_and_wakes_the_waiter`).

Unverified item 1 — the foreign-handle convention, read from the code:

- `WaitFuture` (`Kernel::wait_future`, `kernel.rs:207`): no group check. Any live handle is waited on and consumed by the caller regardless of owner group; a handle that names no live future answers `FutureAlreadyConsumed` (`is_future_completed` reads an absent handle as completed, then `consume` fails).
- `IsFutureCompleted` (`Kernel::is_future_completed`, `kernel.rs:236`): `get(handle).unwrap_or(true)` — a handle that names no live future reads as completed; no group check.
- `Kill` (`TaskLifecycle::kill`, `lifecycle/mod.rs:39`): the handle must name a live `TaskCompletionFuture` (`completion_owner`), else `TargetTerminated`; it refuses the running task; no group check.
- Convention for `FutureCancel`: liveness and class are the only gates; a stale or unknown handle answers `FutureAlreadyConsumed`; cross-group authorisation beyond what `WaitFuture` does today stays out of scope (plan, Out of scope).

Unverified item 3 — the two discard scans measured with 1000 entries (temporary tests, removed before the commit; host-side `Instant` timings, `--nocapture`):

- `cargo test -p kernel -- --test-threads=1 --nocapture m0_measure`, debug: timer 1000 deadlines `154.745µs`; mailbox 1000 parked lists `158.839µs`; mailbox one list of 1000 `47.299µs`.
- Same command with `--release`: timer `25.426µs`; mailbox 1000 lists `10.841µs`; mailbox one list of 1000 `2.187µs`.
- Stated figure for the plan's cost line: the scans are bounded by `FUTURE_SLOTS = 1024` and cost tens of microseconds at that bound in a release build on the host; both runs are well under one millisecond, so a cancel inside the masked section cannot starve the tick at the bound. M1 turns the bound into a unit test.

Unverified item 5 — number check: `SyscallNum` ends at `RomRelease = 44` and `TryFrom(45)` is `Err`; `0x0403`, `0x0404`, `0x0405` appear nowhere in the tree except this plan (the `kstats.rs` hit is the unrelated `0x0404_0404_0404_0404` literal). Number 45 and the three codes are free.

Gate:

- `cargo test -p kernel -- --test-threads=1`: 716 passed, 0 failed (713 before M0 plus the 3 new tests). Proves the pins hold on unchanged code and nothing regressed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check`: `PASS check exit=0 head=113422cbec39 seconds=112 DIRTY-TREE` — the tree carried exactly the tests above plus this log entry; no QEMU suite was run at M0 (the plan's M0 gate is the kernel unit suite).

### M1 — kernel mechanism (no syscall yet)

`design-review` run before the change (`docs-for.sh`): `exit-status-and-ownership.md`, `ipc-and-futures.md`, checklist §2/§3/§5; no stop-and-ask trigger fired. The per-invariant decision lines are under `Decisions taken`.

Edits:

1. `system/src/error.rs`: `FutureAlreadyCompleted = 0x0403`, `FutureNotCancellable = 0x0404`, `FutureCancelled = 0x0405`, the three `from_code` arms, and the exhaustive-list test grown 35 → 38.
2. `kernel/src/future/mod.rs`: `CancelClass { Timer, Parked, Refused }`; the `Future` trait gains `cancel_class()` (default `Refused`) and `cancel()` (default no-op); `TimeFuture` answers `Timer`, carries a `cancelled` flag, and reports `Failed(FutureCancelled)` when cancelled; `TaskCompletionFuture` and `WaitsetFuture` keep the default `Refused`. The registry gains `cancel_class`, `has_waiter` and `cancel` (cancel in place, unlink the waitset parents, then `notify_inner` — the ordinary completion wake, no polling). Tests: one per class (`time_future_answers_the_timer_class_and_cancel_completes_it_with_the_cancelled_code`, `task_completion_and_waitset_futures_keep_the_refused_class`, `a_future_without_an_override_keeps_the_refused_class_and_a_noop_cancel`).
3. `kernel/src/ipc/message_future.rs`: the `cancelled` flag on all three constructors, `cancel()` sets it, `is_completed()` covers it, `report()` answers `Failed(FutureCancelled)` first. Tests: `a_cancelled_message_future_answers_the_parked_class_and_reports_future_cancelled`, `cancellation_answers_before_a_stamped_message`.
4. `kernel/src/kernel.rs`: `CancelError { Consumed, NotCancellable, AlreadyCompleted }` and `Kernel::cancel_future` — the one body, under `without_preemption`, in the plan's order: look up (`Consumed`), refuse `Refused` (`NotCancellable`), completed answers `AlreadyCompleted` and changes nothing; then the class routes the removal (`TimerManager::discard_futures` / `IpcManager::discard_parked_futures`); then no waiter → `consume`, waiter → `FutureRegistry::cancel` (detach from parents, set the flag, notify). The syscall edge never downcasts: the registry reads the class through the trait.

`Kernel::cancel_future` unit tests (the plan's list): pending timer without a waiter (`cancel_a_pending_timer_releases_the_slot_and_the_queue_entry`), pending timer with a waiter (`cancel_a_timer_with_a_waiter_wakes_it_to_a_cancelled_future` — wakes to Ready, the future stays and reports `FutureCancelled`), pending receive (`cancel_a_pending_receive_releases_the_parked_entry_and_the_next_message_reaches_a_fresh_receive` — the swallow, fixed), pending accept (`cancel_a_pending_accept_releases_the_parked_entry_and_the_next_message_reaches_a_fresh_accept`), completed future (`cancel_answers_already_completed_and_leaves_a_completed_timer_for_its_caller`), waitset child (`cancel_a_waitset_child_detaches_it_and_the_set_still_wakes_on_its_other_children` — no event recorded for the cancelled child, the set still wakes on the survivor), waitset itself (`cancel_a_waitset_is_refused_and_leaves_it_intact`), task-completion future (`cancel_a_task_completion_future_is_refused`), stale handle (`cancel_of_a_stale_handle_reports_consumed`), and the two 1000-entry bounds (`cancel_one_timer_among_a_thousand_queue_entries_stays_within_the_bound`, `cancel_one_parked_receive_among_a_thousand_prunes_the_list_and_stays_usable` — the IF=0 bound rule, checklist §3).

Gate: the plan judges the gate on the M2 head because this milestone's API has no non-test caller yet (Decisions taken). On the combined M1+M2 tree: `cargo test -p kernel -- --test-threads=1` 734 passed, 0 failed; `cargo test -p system` 129 passed; `cargo test -p usrlib` 47 + 3 passed. The full `cargo xtask check` verdict is recorded in the M2 entry.

### M2 — syscall edge and `usrlib`

Edits:

1. `system/src/syscall_numbers.rs`: `FutureCancel = 45`, the `TryFrom` arm, and the round-trip list.
2. `kernel/src/syscall/mod.rs`: `FutureCancel` routes to `Domain::Futures`; `domain_maps_every_syscall_number_once` covers it.
3. `kernel/src/syscall/futures.rs`: `Request::Cancel { handle }`; `decode` answers `FutureAlreadyConsumed` for a bad packed handle (pure, no request); `FuturesHost` gains `cancel(handle) -> Result<(), CancelError>`; `handle` maps `Ok` to 0 and the three errors through `cancel_error` (`Consumed` → `FutureAlreadyConsumed`, `NotCancellable` → `FutureNotCancellable`, `AlreadyCompleted` → `FutureAlreadyCompleted`). No downcast in the edge. Fake-host tests: `decode_answers_an_invalid_cancel_handle_with_already_consumed` and `cancel_maps_every_answer` (zero plus all three errors).
4. `kernel/src/syscall/hosts.rs`: `KernelFuturesHost::cancel` holds the `kernel().cancel_future(handle)` call — the one production caller that makes M1's API live.
5. `usrlib/src/syscall.rs`: `Syscall::future_cancel(handle) -> Result<(), CancelError>`.
6. `usrlib/src/error.rs`: `CancelError { AlreadyCompleted, NotCancellable, Consumed }` from `ErrorCode` like `WaitsetError`; `IpcReceiveError` and `TaskExitError` gain a `Cancelled` arm (the exact enums the plan's M2 names — the two `WaitFuture` wrappers); the mirror totality test grows 31 → 34 codes and covers the new mirror.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check-m2 cargo xtask check`: `PASS check-m2 exit=0 head=27adaf09f3a4 seconds=32 DIRTY-TREE` — run on the M2 tree before the M2 commit (the head names the M1 commit and the tree flag is expected; the tree carried exactly the M2 files plus this log entry). The log `target/suite-logs/check-m2.log` ends `==> check: all stages green`, `exit=0`.
- The M2 commit passes the repo pre-commit hook (`cargo xtask check`) on the committed content, and the M1+M2 push carries the pair the plan requires.
- Not run at M2: any QEMU suite (the plan's M2 gate is the unit suites plus `cargo xtask check`).

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
