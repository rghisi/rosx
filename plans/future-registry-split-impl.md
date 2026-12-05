# Future registry split — implementation evidence log

Parent document: `plans/future-registry-split.md`. Base: `main@ba1f46c`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

## Decisions taken

(none yet; record each deviation from the plan's decisions D1-D7 here with its reason)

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

Gate:

### M1 — waitset graph

(tests moved to the graph module; gate output)

### M2 — narrow ports

(call sites rewired; tests added; gate output)

### M3 — test-only surface

(`services()` calls remaining in `future/mod.rs` tests, with reasons; baseline changes)

### M4 — documentation

### V — merge evidence

(`cargo xtask verify` command, exit code, log path, stage list, per-arch results; release kernel size before and after, both arches)

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.
