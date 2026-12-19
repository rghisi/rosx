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

### M3 — user-space proof of the swallow fix

`design-review` run before the commit (`docs-for.sh`): the working-tree diff (M0–M3) lists `ipc-and-futures.md`, `syscall-edge.md`, `exit-status-and-ownership.md`, `boot-media-and-harness.md`, `scheduling-and-interrupts.md`; checklist §1/§2/§3/§5/§7. The `system/`/`protocol/` trigger fires only for the M1/M2 commits already reviewed and approved by the plan; M3 itself changes no ABI or wire. `apps/waitset/src/main.rs` had no map entry: added `apps/waitset/* → ipc-and-futures.md, §2/§5` in this commit (the skill's keep-the-map-true rule).

Edits:

1. `apps/waitset/src/main.rs`: seven cancel cases, each printing one `waitset cancel: … ok/fail` line, all folded into the final `waitset complete` verdict.
   - `cancelled_receive_is_not_swallowed` — the swallow, fixed: a spawned worker connects to a dedicated service and hands its connection back in the envelope `conn` of a first message (`ReceivedMessage::connection()` reconstructs the handle, so no raw pointer crosses tasks); the main task parks a receive on that foreign connection's client mailbox, cancels it, sends a message (routed to the client mailbox because the sender is not the client), parks a fresh receive and gets the message. In the unfixed world the cancelled handle stays parked, swallows the message and the fresh receive blocks until the run budget expires.
   - `cancelled_accept_is_not_swallowed` — same shape on a binding: cancel the parked accept, send, a fresh accept returns the message.
   - `cancelled_timer_stays_silent` — cancel a pending timer, sleep past its deadline, then a fresh timer fires: the queue entry is released and no stale firing disturbs the queue.
   - `completed_future_cancel_is_refused` — spin `is_future_completed` on a fired timer, cancel answers `AlreadyCompleted`, then `wait_future` consumes it.
   - `cancelled_waitset_child_detaches` — cancel the slow child, the set wakes on the surviving fast child with its own tag.
   - `waitset_cancel_is_refused` — cancel answers `NotCancellable` and the set still works (a timer child attached after the refusal wakes the set).
   - `second_cancel_reports_consumed` — cancel twice; the second answers `Consumed`.
2. `tests-integration/tests/waitset_timer_order.rs`: `CANCEL_LINES` asserts the seven new lines in order after the timer-order line; the existing `!contains("fail")` and `LAST_LINE` assertions are unchanged.

Decisions taken:

- The cross-task connection handoff rides the message envelope (`conn`) instead of an `AtomicPtr` + `unsafe` deref: `UserConnectionHandle::from_token` is `pub(crate)`, so a shared raw pointer was the only alternative, and it would have raised the `apps/waitset` unsafe baseline for a test app. The worker keeps the connection alive (its task owns `client_task`) until a stop flag; the main task disconnects before joining.
- "Cancel a timer and see no wake" is proved as far as single-task user space can see it: a cancelled future without a waiter has no wake to observe, and a stale firing on a consumed handle is a kernel-side no-op that `cancel_a_pending_timer_releases_the_slot_and_the_queue_entry` pins. The user-space case proves what is observable: the cancel is accepted, the deadline passes with no effect, and the timer queue stays healthy.
- `ipc-and-futures.md` still claims "a timer cannot be cancelled" — made false by M1/M2, left for M5 as the plan assigns (the doc update milestone); M3 changes no kernel behaviour.
- The cancel cases bind their own services (`WAITSETW…`, `WAITSETA…`) through the existing retry helper (generalised to a prefix parameter) so they cannot collide with the round traffic or a stale binding.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check-m3 cargo xtask check`: `PASS check-m3 exit=0 head=282648d037af seconds=16 DIRTY-TREE` — the tree carried exactly the M3 files plus this log entry; the log ends `==> check: all stages green`.
- `waitset-m3-x86_64`: `PASS exit=0 head=282648d037af seconds=4` — `cargo test -p tests-integration --test waitset_timer_order` with the freshly built x86_64 boot disk; the seven cancel lines asserted, so the new app ran.
- `waitset-m3-x86_32`: `PASS exit=0 head=282648d037af seconds=2` — the same target with `ROSX_ARCH=x86_32` against `target/rosx-i486/release/rosx-x86_32`.
- `shellshots-m3-x86_64`: `PASS exit=0 head=282648d037af seconds=5` — `--test shell_single_shots` also runs the waitset app (round/negative prefixes and the final line only); run as insurance that the new lines do not disturb it.
- Not run at M3: the full `cargo xtask test` / `verify` suites (reserved for V).

### M4 — the shell consumer

`design-review` run before the commit (`docs-for.sh`): adds `shell.md` to the doc list; checklist §1/§2/§3/§5/§7. No stop-and-ask trigger fires for M4 itself (the `system/`/`protocol/` trigger names the M1/M2 commits, approved by the plan).

Edits:

1. `apps/shell/src/launcher.rs` `wait_for_foreground`: after `waitset_drop`, the `UNWATCH` send stays (inputd clears its watcher), then `receive_still_pending` cancels the control receive with `Syscall::future_cancel(control)` before `ipc_disconnect`. The blocking `wait_for_message(control)` drain and the `unwatch_sent` condition on it are gone. `drop_waitset` only detaches children (`FutureRegistry::drop_waitset` → `waitset_graph::detach_all`), so the control future is still live for the cancel; `report_wait` and the kill path are unchanged.
2. `tests-integration/tests/ctrl_c.rs`: new case `a_second_foreground_interrupt_still_lands_after_the_first` — kill one foreground spinner with Ctrl+C, then interrupt a second foreground spinner the same way. This is the plan's added assertion: the watcher connection is reopened per launch and the next command's Ctrl+C still lands after the ack is no longer drained. The existing `ctrl_c_kills_the_running_foreground_app` already covers "a second foreground command works right after the first exits" (`exiter 7` after the kill). `tests-integration/README.md` updated to 5 cases.

Decisions taken:

- `input.md` still states the `UNWATCH` ack exists because "there is no FutureDrop syscall" — made false by M1/M2, updated in M5 as the plan assigns.
- The cancel result is deliberately ignored (`let _ =`): the only wrong answers are `AlreadyCompleted` (a CONTROL frame arrived but the loop broke on the child first — the message dies with the connection, as before) and `Consumed` (impossible here; nothing else consumes the shell's own receive). Either way the disconnect follows and the wire contract is unchanged.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check-m4 cargo xtask check`: `PASS check-m4 exit=0 head=900f117494a7 seconds=16 DIRTY-TREE`.
- `ctrlc-m4-x86_64`: `PASS exit=0 head=900f117494a7 seconds=7` — `--test ctrl_c`, all 5 cases including the new one, fresh x86_64 boot disk.
- `shellbg-m4-x86_64`: `PASS exit=0 head=900f117494a7 seconds=6` — `--test shell_background`, 5 cases.
- `ctrlc-m4-x86_32`: `PASS exit=0 head=900f117494a7 seconds=6` — `--test ctrl_c` with `ROSX_ARCH=x86_32`.
- `shellbg-m4-x86_32`: `PASS exit=0 head=900f117494a7 seconds=5` — `--test shell_background` with `ROSX_ARCH=x86_32`.
- `grep -n "wait_for_message(control)" apps/shell/src/launcher.rs` finds only line 206, the interrupt read inside the loop.
- Not run at M4: the full `cargo xtask test` / `verify` suites (reserved for V).

### M5 — documentation

Edits (docs only; no code):

1. `docs/architecture/ipc-and-futures.md`: a new invariant for `FutureCancel` — what it releases (the unlink-first order, consume vs detach+stamp+notify), the three answers (`FutureAlreadyCompleted` leaves the future, `FutureNotCancellable` for waitsets and task-completion futures, `FutureAlreadyConsumed` for a dead handle), and the class-through-the-trait rule. The stale "a timer cannot be cancelled" claim in the time-future paragraph is replaced: the timer is cancellable, a racing firing is a no-op on the released slot, a blocked waiter wakes to `FutureCancelled`.
2. `docs/architecture/syscall-edge.md`: a `FutureCancel` paragraph in the Design — number 45, the pure decode answer for a bad handle, `FuturesHost::cancel` naming the one kernel call, `KernelFuturesHost::cancel` holding it, and the error mapping in `handle`.
3. `docs/architecture/input.md`: the `UNWATCH` invariant and the mux detail now say the ack stays for wire stability only — the shell cancels its pending receive and the unread `UNWATCHED` dies through the existing `forget` eviction; both link `docs/todo/inputd-unwatch-ack-can-go.md`.
4. `docs/architecture/network-and-ip.md`: the retain-accept rule is now a convention, not a necessity — a loop may cancel the accept first; dropping without cancel still swallows; links `docs/todo/serve-loops-can-cancel-instead-of-retaining-accepts.md`.

Decisions taken:

- The two todo files stay open: dropping the `UNWATCHED` ack is a `protocol/input` wire change and the serve-loop rewrite is explicitly out of scope (plan, Out of scope). No todo file is deleted — none of this commit's work completes them.
- `grep -rn "FutureDrop\|cannot be cancelled\|no cancel" docs/` is empty after the edits: no stale release-theory claim survives in the tree.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check-m5 cargo xtask check`: `PASS check-m5 exit=0 head=d6fff9a806ef seconds=16 DIRTY-TREE` — the tree carried exactly the four docs plus this log entry.
- Not run at M5: any QEMU suite (docs-only change; the plan's M5 gate is `cargo xtask check`).

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

PASS verify-m5 exit=0 head=f1c5c909ac37 seconds=378

- Command: `bash .claude/skills/xtask-verify/scripts/suite.sh verify-m5 cargo xtask verify` — clean tree, no DIRTY flag. The log `target/suite-logs/verify-m5.log` ends `==> verify: gate, build, integration on every arch, and boot-test all green`, `exit=0`; every one of its 216 `test result:` lines reports 0 failed; `boot-test: 26 checkpoints, 0 failures, 0 skipped`; `check-isa x86_32: kernel and 43 user ELFs are 486-clean`. This verdict belongs to head `f1c5c90`; the only commit after it touches this evidence log.

### Review round 1 — the completed-cancel leak in the shell (required finding)

The review (`PRRT_...` inline on `apps/shell/src/launcher.rs:219`, head `8b0945e`) found that `wait_for_foreground` ignored the `future_cancel` answer: a completed control future stays in the registry until consumed, and the shell's group is long-lived, so one slot leaks per occurrence. The path occurs twice over: the loop can break on the child event after the control receive completed, and the `UNWATCH` send precedes the cancel, so `inputd` can complete the receive with `UNWATCHED` before the cancel runs. The old drain consumed the future; the M4 replacement did not.

Fix, per the finding's instruction:

1. `apps/shell/src/launcher.rs`: `AlreadyCompleted` is now handled — `Syscall::wait_for_message(control)` consumes the completed future, exactly as the old drain did. The other answers cannot occur here (an `IpcMessageFuture` is `Parked`, so never `NotCancellable`; nothing else consumes the shell's own receive, so never `Consumed`); a successful cancel consumes as before. `cancel_future` runs under `without_preemption`, so the completed answer and the consume cannot race a delivery in between.
2. `apps/waitset/src/main.rs`: `completed_receive_cancel_is_refused_and_the_message_survives` pins the answer the review names, on the exact future kind the shell holds: a completed message future answers `AlreadyCompleted` and `wait_for_message` then consumes it with the message intact. (The existing timer case pinned the answer for `TimeFuture`; this one pins the message-future pair.)
3. `tests-integration/tests/waitset_timer_order.rs`: `CANCEL_LINES` grows to eight with `waitset cancel: completed message refused ok`.

Gate:

- `PASS check-review1 exit=0 head=8b0945e40827 seconds=17 DIRTY-TREE` (tree carried the fix plus this entry).
- `PASS waitset-review1 exit=0 head=8b0945e40827 seconds=2 DIRTY-TREE` — the eight cancel lines asserted on a fresh x86_64 disk.
- `PASS ctrlc-review1 exit=0 head=8b0945e40827 seconds=6 DIRTY-TREE` — the shell fix's suite, x86_64.
- Full both-arch evidence: PASS verify-review1 exit=0 head=87ddd57c260d seconds=372 — clean tree; `cargo xtask verify` on the fix commit: gate, both-arch builds, integration on x86_64 and x86_32, `boot-test: 26 checkpoints, 0 failures, 0 skipped`; every `test result:` line in `target/suite-logs/verify-review1.log` reports 0 failed. The only commit after it touches this evidence log.

### Review round 2 — the case name said "receive" but held an accept (advisory note)

The round-2 review (`c0943d9`, "No required findings") noted that `completed_receive_cancel_is_refused_and_the_message_survives` parked its future with `ipc_accept_message`, so the name overclaimed: both are `IpcMessageFuture` and the proof held, but the name could mislead a later reader.

Rather than rename to "accept", the case now earns the name: it parks a real connection receive (`ipc_receive_message`) through the same worker-handoff pattern as `cancelled_receive_is_not_swallowed` — a dedicated `hold_completed_connection` holder over `CANCEL_COMPLETED_PREFIX` (reusing `CANCEL_SERVICE_PREFIX` would have cross-connected to the first case's still-live binding, since main's bindings persist until exit) — the main task fills the pending receive by sending over the foreign connection (non-client sender routes to the client mailbox), then the cancel answers `AlreadyCompleted` and `wait_for_message` consumes the message. This is now the shell's exact future kind and consumer, end to end.

Gate:

- `PASS check-review2 exit=0 head=c0943d96e386 seconds=17 DIRTY-TREE` — the log recompiles `waitset` for both arches.
- `PASS waitset-review2-x86_64 exit=0 head=c0943d96e386 seconds=2 DIRTY-TREE` and `PASS waitset-review2-x86_32 exit=0 head=c0943d96e386 seconds=2 DIRTY-TREE` — the eight cancel lines assert on fresh disks; a `fail` verdict in the case would panic the test, so the converted case ran true.
- No production code changed this round; the shell suites were not rerun for it (the final-head `verify` below covers the head as a whole).
- PASS verify-review2 exit=0 head=6433c024a40f seconds=373 — clean tree; `cargo xtask verify` on the round-2 commit: `==> verify: gate, build, integration on every arch, and boot-test all green`, `exit=0`, every `test result:` line at 0 failed. The only commit after it touches this evidence log.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M3 | quiet-host.sh prints 'awk: fatal: cannot use gawk builtin load as variable name' on every suite.sh invocation (host awk incompatibility); harmless but noisy on all runs | ENV-TRAP | seconds per invocation
M3 | suite.sh silently treats a --no-quiet placed after <name> as part of the command (ran it as the command, exit=127); flags must precede the name and no warning is printed for a misplaced one | ENV-TRAP | one wasted invocation
