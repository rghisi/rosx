# Future registry split — implementation evidence log

Parent document: `plans/future-registry-split.md`. Base: `main@ba1f46c`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

## Decisions taken

- D1–D4, D6 and D7 held; the only deviation touches D5's exact signature.
- D5 held; `accept_message` returns `()` because no caller read the `bool` (PR #209 review item 7): the house rule "production API with no caller is deleted" applies to return values too, and neither `FutureRegistry::deliver` nor any test read it.
- Constructor renames beyond the plan's minimum: `MailboxManager::new_with_notifier` → `new_with_ports` (its argument is now the `MailboxPorts` bundle, not a notifier), and the `#[cfg(test)] IpcManager::new()` went with `NoopIpcNotifier`; `ipc_manager` tests all build through `manager_with_ports()` over the real adapters. Reason: the word "notifier" names a concept this PR deletes.
- The M0 mailbox delivery test keeps byte-identical assertions but its constructor line moved to `new_with_ports(real_ports())` — M2 deletes the API it was written against. The registry-side M0 tests pass with zero textual change.
- Recorder-based registry tests use a per-registry recorder (`recorded_registry()` returns the registry and its own leaked `RecordingWaker`), so no test sees another test's wakes and none needs a drain (PR #209 review item 2, fixing the global recorder that `3a3ed3e` had introduced). The two registry-side M0 tests differ from `ee0c283` only in the wiring lines that change forced: the constructor line (`let (mut registry, recorder) = recorded_registry();`) and the wake reads (`take_wakes()` → `recorder.take()`); the drain lines are gone and every expected value is byte-identical.

## Milestones

### M0 — pin the behaviour

Host: Linux x86_64, current rust-toolchain.toml nightly pin (per `rust-toolchain.toml`).

Unverified claims settled by grep:

- `rg 'FutureRegistry::(new|default)\(' kernel arch` — 37 hits, all `FutureRegistry::new()` inside the `#[cfg(test)] mod tests` of `kernel/src/future/mod.rs`; zero production callers. `FutureRegistry::default()` — zero hits anywhere. `Default` and `new()` are test-only. M3 may delete them.
- `rg new_with_notifier kernel` — production call sites: `kernel/src/kernel_services.rs:114` (`IpcManager::new_with_notifier`, the only production constructor) and `kernel/src/ipc/ipc_manager.rs:87` (`MailboxManager::new_with_notifier` called from `IpcManager::new_with_notifier`). Test call sites: `mailbox_manager.rs` ×5, `ipc_manager.rs` ×1 (`manager_with_notifier`).

Existing tests that pin the plan's behaviours (in `kernel/src/future/mod.rs` unless noted):

| Pinned behaviour | Test |
|---|---|
| cascade: completed child records into the set and wakes its waiter | `notify_child_records_event_and_wakes_parent_waiter`, `fan_in_records_into_every_attached_set` |
| already-complete child records its event at attach | `attach_latches_already_completed_child` |
| stale-event skip in `take_pending` | `take_pending_drops_events_whose_child_is_dead` |
| `drop_waitset` order (wake, prune, consume, idempotent) | `drop_waitset_wakes_blocked_waiter_prunes_child_and_is_idempotent` |
| `consume` unlinks a child from its parents | `consume_prunes_edge_and_row_and_recycled_slot_starts_clean`, `notify_after_parent_consumed_prunes_link_without_recording` |
| `reclaim_group` waking cross-group waiters | `reclaim_wakes_a_parked_cross_group_waiter_which_consumes_to_an_honest_error`, `reclaim_purges_the_childs_parent_links_and_leaves_the_waitset_alive` |
| mailbox prune (dead parked handle before pop) | `notify_waiters_prunes_dead_handles_without_swallowing_the_message` (mailbox_manager.rs) |
| mailbox abandon | `remove_consumes_the_futures_parked_on_the_mailbox` (mailbox_manager.rs), `close_connections_of_abandons_parked_receives` (ipc_manager.rs) |

Tests added in M0 (the gaps):

- `notify_wakes_the_handles_own_waiters_before_the_waitset_cascade` — pins the `notify_inner` wake order with a recording `ForWakingTasks` (child's waiter woken before the set's).
- `a_second_completed_child_records_without_waking_the_parent_again` — pins that the cascade wakes the set only when it becomes signalled.
- `the_timer_port_completes_the_time_future_and_wakes_the_waiter` — pins `ForCompletingExpiredTimers::complete_timer_future` (stamp + wake) before M2 routes it through `FutureRegistry::complete`.
- `delivery_makes_the_message_visible_and_wakes_the_waiter` (mailbox_manager.rs) — pins the IPC delivery pair (message on the future, waiter woken) that M2 merges into `deliver`.

Gate: `cargo xtask check` on the tree that became `ee0c283` → `exit=0`, final line "==> check: all stages green" (captured in `/tmp/opencode/frs/m0-check.log`; the pre-commit hook ran the same gate at `ee0c283`). Kernel unit tests: 645 passed, 0 failed. The gate's stage list is identical for every milestone through M4: check-style · check-arch · check-isa · tests → "==> check: all stages green".

### M1 — waitset graph

`kernel/src/future/waitset_graph.rs` added: `FutureSlots` (five methods: `is_live`, `is_completed`, `kind`, `waitset_mut`, `parents_mut`), `SlotKind`, `ParentRow` (= `Option<Vec<ParentLink>>`, row kept on `FutureEntry` per D2), and the pure rules `attach` (returns whether the set became signalled), `detach`, `take_pending`, `cascade` (returns the parents to wake), `unlink_child`, `detach_all`. No `unsafe`, no `KernelCell`, no `services()`, no `ForWakingTasks` in the module. `FutureRegistry` implements `FutureSlots` over its arena; `FutureEntry::add_parent/take_parents/set_parents` and the `as_waitset`/`is_waitset` downcast helpers and `cascade_to_waitsets` are gone; the registry's `attach`/`detach`/`take_pending`/`drop_waitset`/`is_waitset`/`consume_inner`/`notify_inner` delegate to the graph. Section discipline unchanged per D7; wake order (own waiters before cascade) preserved in `notify_inner`.

Waitset tests moved from `future/mod.rs` to `waitset_graph.rs` (against `FakeSlots`; deleted from `mod.rs` in this commit):

| Moved test | Graph-level name |
|---|---|
| attach_rejects_absent_parent_and_leaves_child_row_untouched | same |
| attach_rejects_parent_that_is_not_a_waitset | same |
| attach_rejects_absent_child | same |
| attach_rejects_waitset_child_and_self_attach | same |
| attach_rejects_duplicate_child | same |
| attach_rejects_child_beyond_capacity | same |
| attach_latches_already_completed_child | attach_latches_already_completed_child_and_reports_signalled |
| is_waitset_distinguishes_waitsets_plain_futures_and_absent_handles | is_waitset_distinguishes_waitsets_plain_slots_and_absent_handles |
| fan_in_records_into_every_attached_set | fan_in_records_into_every_attached_set_and_returns_both_parents |
| notify_after_parent_consumed_prunes_link_without_recording | cascade_prunes_links_to_dead_parents_without_recording |
| take_pending_drops_events_whose_child_is_dead | same |
| detach_purges_both_sides_and_allows_reattach | same |
| detach_rejects_absent_and_non_waitset_parents | same |
| take_pending_on_non_waitset_or_absent_handle_is_gone | same |

Graph tests added beyond the moved set: `attach_reports_not_signalled_for_a_pending_child`, `cascade_keeps_links_to_live_parents_across_repeat_completions`, `detach_all_prunes_every_edge_and_reports_a_live_waitset`, `unlink_child_removes_the_edge_from_live_parents_only`.

Tests kept in `future/mod.rs`: the ones pinning storage mechanics (slot recycle and generations, owner indexes, reclaim, discard_owned) and wake observation through the real or recording waker — `consume_prunes_edge_and_row_and_recycled_slot_starts_clean`, `notify_with_stale_generation_restores_occupant_row_without_recording`, `drop_waitset_wakes_blocked_waiter_prunes_child_and_is_idempotent`, `fresh_waitset_reports_not_completed_and_empty_take`, `notify_child_records_event_and_wakes_parent_waiter`, plus the M0 additions.

Gate: `cargo xtask check` → `exit=0`, "check: all stages green" (`/tmp/opencode/frs/m1-check.log` before the final `is_live` delegation; re-run after as `/tmp/opencode/frs/m1-check-final.log`, whose last line is "==> check: all stages green"), on the tree that became `e0d001d`; the pre-commit hook ran the same gate at `e0d001d`. Kernel unit tests: 649 passed, 0 failed, `--test-threads=1`. The four M0 tests pass unchanged. Superseded in part by review item R2: the two registry-side M0 tests pass with identical assertions and values but with the per-test recording wiring.

### M2 — narrow ports

`ForNotifyingFutures` (five methods) deleted, replaced by `ForRegisteringFutures` (register) and `ForSettlingReceives` (deliver/abandon/is_live) in `ports/driven.rs`. `Future::accept_message(Message) -> bool` added with a `false` default; `IpcMessageFuture` overrides it (D5) — the downcast is gone from `kernel_services.rs` (the file no longer names `IpcMessageFuture`). `FutureRegistryNotifierUseCase` split into `FutureRegistryRegistrar` + `FutureRegistryReceiver`; `FutureRegistryTimerUseCase::complete_timer_future` is one call to the new `FutureRegistry::complete` (stamp + wake under one `FUTURE_SECTION` acquire). New registry methods `deliver(handle, message)` and `complete(handle)` — each: one `FUTURE_SECTION` acquire, one arena borrow to stamp, `notify_inner`. `MailboxPorts { registrar, receives }` bundles the pair like `SchedulerPorts`; `IpcManager::new(ports)` takes the bundle (plan-mandated rename), `MailboxManager::new_with_ports(ports)`. `NoopIpcNotifier` and `NoopNotifier` deleted.

Tests:

- Added to `future/mod.rs`: `deliver_stamps_the_message_and_wakes_the_waiter_in_one_call`, `deliver_to_a_dead_handle_wakes_nothing`, `deliver_to_a_non_ipc_future_leaves_it_incomplete_and_wakes_its_waiter`, `registry_complete_marks_the_future_and_wakes_the_waiter` — all with the M0 recording waker, no `services()`.
- Mailbox tests converted to a recording fake (`FakeFutures` implements both new ports over `KernelCell` statics, test-only): `test_pop_front_async`, `remove_consumes_the_futures_parked_on_the_mailbox`, `discard_futures_prunes_parked_lists_by_identity`, `notify_waiters_prunes_dead_handles_without_swallowing_the_message`; `test_push_back_notifies_waiters` became `test_push_back_delivers_to_parked_waiters_in_park_order` (the real-registry wake path it covered is now pinned by the M0 delivery test).
- One real-registry adapter test kept: `delivery_makes_the_message_visible_and_wakes_the_waiter`. Its constructor line changed with the API (`new_with_ports(real_ports())`); its assertions are byte-identical to M0.
- `ipc_manager` tests: `manager_with_notifier` → `manager_with_ports` (real adapters over the shared registry); the four data tests' `IpcManager::new()` (test constructor, deleted with `NoopIpcNotifier`) now use `manager_with_ports()`.

Deviations recorded:

- `IpcManager::new_with_notifier` → `new` per plan; `MailboxManager::new_with_notifier` → `new_with_ports` (the argument is no longer a notifier). The `#[cfg(test)] IpcManager::new()` constructor went with `NoopIpcNotifier`.
- Comment baseline: `mailbox_manager.rs` 9→4 (the converted tests' step comments deleted); ratcheted with `cargo xtask check-style --update-baseline`, no `--allow-increase`. `future/mod.rs` held at 11 (a new section header comment was caught by the gate and deleted).

Gate: `cargo xtask check` → `exit=0`, final line "==> check: all stages green" (`/tmp/opencode/frs/m2-check2.log`), on the tree that became `f230579`; the pre-commit hook ran the same gate at `f230579`. Kernel unit tests: 653 passed, 0 failed (`--test-threads=1`); all four M0 tests pass (the mailbox delivery test with the constructor line adapted as above, assertions unchanged). Superseded in part by review item R2 for the two registry-side M0 tests: identical assertions, per-test recording wiring.

### M3 — test-only surface

Deleted from production `future/mod.rs`: `FutureRegistry::new()`, `impl Default for FutureRegistry`, `NoopWakeController`, `DEFAULT_WAKE_CONTROLLER` (M0 confirmed none had a non-test caller). Production builds the registry only through `new_with_wake_controller`. Every `#[cfg(test)]` registry construction now uses `new_with_wake_controller(&RECORDING_WAKER)`; the recorder (added M0, `KernelCell<Vec<Vec<TaskHandle>>>`) is the test waker. Tests asserting wake lists drain `take_wakes()` first so they are independent of residual empty wakes recorded by other tests. Two registry-only tests moved off `services()` to the local recorder registry (`consumed_task_completion_future_carries_the_stamped_status`, `notify_with_status_on_unknown_handle_is_inert`); vestigial `setup()` calls removed from four pure-data tests. Superseded by review item R2: each test now builds its registry with `recorded_registry()`; no test drains a shared recorder.

`services()` in `future/mod.rs` tests: 63 calls in 10 tests (survey baseline: 79 in 54; M2 start: 67 in 12). Why each of the ten remains — all assert a real task-state change through the scheduler adapter (a wake that must flip `Blocked` to `Ready`, or a `task_manager` add/remove), which is the plan's rule for adapter-level tests:

- `notify_moves_waiters_to_ready`, `notify_does_not_double_wake`, `notify_with_status_stamps_task_completion_future_and_wakes_waiters`, `notify_with_status_wakes_non_task_future_waiters_and_carries_no_status`, `reclaim_wakes_a_parked_cross_group_waiter_which_consumes_to_an_honest_error`, `notify_child_records_event_and_wakes_parent_waiter`, `drop_waitset_wakes_blocked_waiter_prunes_child_and_is_idempotent` — wake must flip `Blocked`→`Ready`.
- `task_completion_state_is_decoupled_from_task_state`, `stamped_completion_survives_task_removal_and_slot_recycling` — real `task_manager` state changes around the registry.
- `the_timer_port_completes_the_time_future_and_wakes_the_waiter` — adapter-level test of `ForCompletingExpiredTimers` through `services().timer_handler`.

Gate: `cargo xtask check` → `exit=0`, final line "==> check: all stages green" (`/tmp/opencode/frs/m3-check.log`), on the tree that became `3a3ed3e`; the pre-commit hook ran the same gate at `3a3ed3e`. No baseline moves reported. Kernel unit tests: 653 passed, 0 failed (`--test-threads=1`).

### M4 — documentation

`docs/architecture/ipc-and-futures.md` now names the new owners: the waitset rules live in `future/waitset_graph.rs` as a pure layer over `FutureSlots` returning effects (D1); the wide `ForNotifyingFutures` port is replaced by `ForRegisteringFutures` and `ForSettlingReceives`, and the delivery pair by `FutureRegistry::deliver` (D4/D6). Ownership sentences updated in the same places; no other doc names the deleted port (`rg ForNotifyingFutures docs/` is empty).

Gate: `cargo xtask check` → final line "==> check: all stages green" (`/tmp/opencode/frs/m4-check.log`), on the tree that became `68fd54e`; the pre-commit hook ran the same gate at `68fd54e`.

### V — merge evidence

`cargo xtask verify` run alone on a quiet host (load average 0.19, `pgrep -x qemu-system-x86` empty at launch), captured to `/tmp/opencode/frs/verify.log` with the exit code appended: `VERIFY_EXIT=0`, final line "verify: gate, build, integration on every arch, and boot-test all green". **This verdict belongs to head `68fd54e`.** Later commits: `1d36c64` (plans only), `b24921f` (`AGENTS.md`, ledger; no gate input changed) — with the gate re-run green on every commit through them by the pre-commit hook, so the verdict stood for their trees. The review round below changes code and therefore carries its own fresh verify at `c32d1a5`, recorded there; the final docs-only head `25b2978` re-ran `cargo xtask check` explicitly: exit 0, "==> check: all stages green", stamped 15:41:54→15:42:08 (`/tmp/opencode/frs/r-final-check.log`).

Stage list, all green: check-style · check-arch · check-isa (x86_32: kernel and 43 user ELFs 486-clean) · build x86_64 · integration x86_64 · build x86_32 · integration x86_32 · boot-test.

- Integration: **2118 passed, 0 failed on each arch** (4236 total). `shell_single_shots_share_one_session` — which runs `shell_waitset_or_composition_roundtrip` (3 OR-composition rounds plus the five negative rows: nesting rejected, child rejected, waitfuture guarded, detach purged, drop idempotent, and the `leaky` pool-exhaustion round) — passes on both arches; the IPC suites (`ipc_ping`, `ipc_bulk`, `ipc_random`, `ipc_vfs`, `ipc_wake_latency`) pass on both arches, as do `ctrl_c`, ATA, `ne2k`, `boot_and_exit_status`.
- Boot-test: 26 checkpoints, 0 failures, 0 skipped.
- `[IRQGUARD]` appears 0 times in the whole verify log (grep over the captured output of both arches and the boot-test); the tripwire stayed silent.
- Release kernel size, base `ba1f46c` → head `68fd54e`: x86_64 1,383,464 → 1,383,864 bytes (+400); x86_32 282,844 → 283,024 bytes (+180). Build logs: `/tmp/opencode/frs/build-{base,head}-{x86_64,x86_32}.log`.

## Review round (2026-12-05)

Review of head `b24921f` (PR #209, 11 items). One commit per item; item numbers are the review table's.

R1 — the cascade owner claim (must fix, `ipc-and-futures.md:6`). The invariant named `FutureRegistry::notify`; the cascade runs in the private `notify_inner`, reached from `notify`, `notify_with_status`, `deliver`, `complete`, `attach` and `drop_waitset`. Both the invariant and the Design paragraph now name `notify_inner`; the invariant also states the "own waiters first, then cascade" order. `rg 'FutureRegistry::notify' docs AGENTS.md` returns only these two corrected lines.

R2 — per-registry recorder (must fix, `mod.rs:422`). `RecordingWaker` gained its own `KernelCell<Vec<Vec<TaskHandle>>>` field and a `take(&self)`; helper `recorded_registry()` leaks one recorder per call and hands back `(FutureRegistry, &'static RecordingWaker)`. Deleted: `RECORDING_WAKER`, `WOKEN_TASKS`, `take_wakes` and the five `take_wakes();` drain lines `3a3ed3e` had added. The two registry-side M0 tests now differ from their `ee0c283` text only where steps 1-4 of the comment force it — the constructor line and the wake reads (`take_wakes()` → `recorder.take()`); logic, order and expected values are unchanged. Proof: kernel unit tests `--test-threads=1` 653 passed, and a shuffled run (`-Zunstable-options --shuffle`) 653 passed, so no test depends on another's wakes.

R3 — verdict bound to its head (must fix, `impl.md:112`, commit `6273274`). The V claim "the only commit after it touches `plans/` only" was false (`b24921f` touched `AGENTS.md` and the ledger). The V section now bounds the verdict to `68fd54e`, names the docs-only commits that followed, and states the review round carries its own verify.

R4 — gate lines (must fix, `impl.md:43`, commit `52e1ede`). M0's empty `Gate:` line filled from `/tmp/opencode/frs/m0-check.log` (exit=0, 645 kernel unit tests, tree of `ee0c283`); M1–M4 gate lines now name their SHAs (`e0d001d`, `f230579`, `3a3ed3e`, `68fd54e`), the captured log's final line, and the hook re-run at the commit. The identical stage list is recorded once at M0 so no evidence lives only in `/tmp`.

R5 — approval record (must fix, `AGENTS.md:105`, commit `fa41571`). The stamp-bracket rule's ledger row now records the maintainer's in-session approval of 2026-12-05 under which it landed.

R6 — plan status (must fix, `plans/future-registry-split.md:3`). Status "proposed" → "implemented on PR #209", with the impl-log pointer and review-round note, in the style of `plans/task-lifecycle-extraction.md`.

R7 — `accept_message` returns `()` (should fix, `mod.rs:47`). No production caller or test read the `bool`, so it is deleted per "production API with no caller is deleted"; recorded as a deviation under D5 in `## Decisions taken`.

R8 — one lookup per handle in the graph (should fix, `waitset_graph.rs:20`). `FutureSlots::kind` and `is_completed` merged into `slot(handle) -> Option<SlotState>` (`SlotState { kind, completed }`), implemented with one `arena.borrow` in the registry and one index in `FakeSlots`; the trait is four methods. `attach` now costs 3 arena lookups — `slot(child)` + `waitset_mut(set)` + `parents_mut(child)` — the same count as the pre-split registry `attach` (`borrow(child)` + `borrow_mut(set)` + `borrow_mut(child)`); mid-PR it was 4. Cost correction (follow-up comment `4811886078`): `cascade` costs `2 + P` for the call itself; each parent it signals re-enters `notify_inner`, whose `cascade(parent)` costs 2 more (a waitset never carries a parent row, nesting being forbidden). So `deliver` and `complete` cost `3 + P + 2W` — W parents signalled, W ≤ P — worst case `3 + 3P`, not `3 + P`. On the section: on `main@ba1f46c` only `notify` took `FUTURE_SECTION`; the old `complete_ipc_message` and the old timer `complete` stamped outside it, so the old delivery path took the section once, not twice. The real change is that the new path stamps and wakes inside that one acquire. Code untouched; the `cascade` early-return on an empty row is routed to `docs/todo/waitset-cascade-empty-row-early-return.md`.

R9 — mailbox fake lives in `mod tests` (should fix, `mailbox_manager.rs:18`). `FakeFutures`, its two impls and the five `FAKE_*` statics moved from the top of the file into `mod tests` (module-scoped `#[cfg(test)]` suffices); the `#[cfg(test)] MailboxManager::new()` left the production impl and the tests build through `fake_manager()`. The optional single-`FakeState`-cell reset was not done here — out of scope with the review's own rule — and is routed to `docs/todo/mailbox-fake-state-single-cell.md`.

R10 — the "wakes nothing" assertion can fail (should fix, `mod.rs:917`). `assert!(take_wakes().iter().all(|woken| woken.is_empty()))` passed on an empty recorder too; replaced with `assert_eq!(recorder.take(), alloc::vec![Vec::new()]);`. Pins both facts the comment asked for: a dead handle wakes no task, and `notify_inner` still makes its one empty wake call. Negative control: mutating the expected value to one non-empty wake makes the test fail.

R11 — complete the futures doc (should fix, `ipc-and-futures.md:14`). Added the stamp-and-wake invariant to `## Invariants` (deliver + complete under one `FUTURE_SECTION` acquire, own waiters before the cascade) and the paragraph sentence naming `FutureRegistry::complete` and `ForCompletingExpiredTimers`.

Review-round merge evidence — `cargo xtask verify` at **head `c32d1a5`** (last code commit `1bc1e10`; everything after it docs only), run alone on a quiet host (load 0.25, no `qemu-system-x86` at launch), bracketed per the stamp rule: start `2026-12-05T15:17:46+00:00`, end `2026-12-05T15:23:22+00:00` (5 m 36 s, warm target), `VERIFY_EXIT=0`, log `/tmp/opencode/frs/r-verify.log`. Stages, all green: check-style · check-arch · check-isa (43 user ELFs 486-clean) · build x86_64 · integration x86_64 · build x86_32 · integration x86_32 · boot-test. Kernel unit tests 653 passed, 0 failed; integration 2118 passed, 0 failed on each arch, including `shell_single_shots_share_one_session` (the waitset roundtrip) twice; boot-test 26 checkpoints, 0 failures, 0 skipped; `[IRQGUARD]` appears 0 times in the whole log. Release kernel sizes at `c32d1a5` (explicit `cargo xtask build` on both arches, `/tmp/opencode/frs/r-size{64,32}.log`): x86_64 1,383,616 (+152 over base `ba1f46c`; the review round is 248 bytes smaller than `68fd54e`), x86_32 283,040 (+196 over base, +16 over `68fd54e`).

Commit map for the round: R1 `23fff08`, R2 `b24c235`, R3 `6273274`, R4 `52e1ede`, R5 `fa41571`, R6 `74f7579`, R7 `23e4206`, R8 `fd8a2e0`, R9 `5cf065d`, R10 `1bc1e10`, R11 `c32d1a5`; second wave R12 `9a38c88`, R13 `25b2978`, R14 `5e12b02` (+ PR text), R15 no change (already paired); third wave R16 `274b09c`, R17 `743ce3e`, R18 PR text only.

R12 — later-commit enumeration (comment `4811082574`, `impl.md:112`). The V line now lists the later commits exactly as the comment asked (`1d36c64` plans only; `b24921f` AGENTS.md + ledger) and records the gate re-run on the final head: `cargo xtask check` at `25b2978` → exit 0, "==> check: all stages green", stamped 15:41:54→15:42:08. `b24921f` changes no gate input (docs only). The PR description names the head for the 653-test count.

R13 — plan status wording and DoD notes (comment `4811082580`, commit `25b2978`). Status line adopted from the review; two notes under `## Definition of done` record where the work settled differently: the M0 tests' recording wiring (R2) and the unit-returning `accept_message` (R7). No other plan text touched.

R14 — AGENTS.md rule kept, sentences split (comment `4811082585`). The rule stays in this PR with the maintainer's in-session approval quoted in the PR description (option 1 of the comment); the 60-word sentence was split into three short ones in `5e12b02`. Both `1d36c64` and `b24921f` are in the PR commit table and the gate re-ran on the final head (R12).

R15 — ledger row stays paired with the rule (comment `4811082588`). Row and `AGENTS.md` change landed together in `b24921f` and remain in the branch as one unit; the row's evidence (`future-registry-split-impl.md` friction V) is unaffected by the sentence split.

R16 — cost claims corrected to match the code (comment `4811886078`, commit `274b09c`). The R8 cost paragraph and the PR description now read: `cascade` is `2 + P` for the call, each signalled parent re-enters `notify_inner` and costs 2 more, so `deliver`/`complete` are `3 + P + 2W` (W ≤ P, worst `3 + 3P`); the old path took `FUTURE_SECTION` once (only `notify` acquired it, the stamps ran outside) and the new path stamps and wakes inside that one acquire. Code untouched; `docs/todo/waitset-cascade-empty-row-early-return.md` holds the empty-row early-return idea.

R17 — supersede pointers on the pre-R2 milestone texts (comment `4811886086`, commit `743ce3e`). M3 keeps its history and names `recorded_registry()` as the superseding construction; the M1 and M2 gate lines' "pass unchanged" claims get the same pointer for the two registry-side M0 tests.

R18 — `new_with_notifier` caller count in the PR description (comment `4811886090`). Reworded per the comment to follow the impl log's grep evidence: one external production caller (`kernel_services.rs`) and one internal delegation (`IpcManager` to `MailboxManager`). PR text only, no commit.

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.

M0 | session worktree sat on a stale detached HEAD; `plans/future-registry-split.md` was absent until PR #209's branch was fetched and checked out | ENV-TRAP | 0
M0 | first `cargo xtask check` on the worktree needed a full cold build before the gate verdict | ENV-TRAP | 0
M1 | first build of `waitset_graph.rs` failed: `WaitsetFuture::is_completed` used as a path in `map_or` without the `Future` trait in scope, and `removed.parents.take()` needed `let mut` | TASK | 1 round
M2 | the gate rejected a new `// ===` section header in `future/mod.rs` (12 > 11 frozen comments); deleted | TASK | 1 gate run
M2 | an edit copied TimeFuture's `fn complete` into `IpcMessageFuture` and left one `self.notifier` call site un-renamed; two build errors | TASK | 1 round
M3 | an edit meant to delete `NoopWakeController` inserted a duplicate copy; caught by reviewing the file before building | TASK | 0
M4 | commit 68fd54e shipped with the impl log's `### M4` section left empty; filled at V close-out | TASK | 0
V | the background `cargo xtask verify` launch wrote no start stamp, so the run's wall time is not readable from stamps as AGENTS.md asks; the log itself was complete (exit line present) so the verdict stands | ENV-TRAP | 0
R2 | `cargo test -- -Zunstable-options --shuffle --seed` — this toolchain's libtest rejects `--seed`; shuffled without it | ENV-TRAP | 0
R10 | the negative-control `git checkout kernel/src/future/mod.rs` also reverted the uncommitted fix itself; reapplied from the same edit | TASK | 0
R14 | two `git commit` commands launched in parallel collided on `index.lock`; second retried sequentially | TASK | 0
R12 | a recorded stamp pair was written from estimate before reading the stamp files; corrected from the files | TASK | 0
R12 | the review-comment fetch truncated at 120 lines; four inline threads went unanswered until the GraphQL thread enumeration showed 12 roots against 8 replies | ENV-TRAP | 1 round

