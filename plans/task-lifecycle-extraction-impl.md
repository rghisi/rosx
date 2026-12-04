# Task lifecycle extraction — implementation evidence log

Parent document: `plans/task-lifecycle-extraction.md`. Base: `main@ded79bd`. Running log of every milestone gate: what was run, what it printed, what it proved. Host: single Linux box, work branch `ccr-8275748e-uumjoq`; toolchain per `rust-toolchain.toml` (pinned nightly + rust-src).

## Decisions taken

(none yet; record each deviation from the plan's decisions D1-D5 here with its reason)

## Milestones

### M0 — characterisation tests

Tests that already pinned each teardown step, before any change (all in `kernel/src/kernel.rs`'s test module):

| Step | Kill path | Terminate path |
|---|---|---|
| 1 stamp and notify the completion | `kill_ready_task_stamps_interrupted_and_clears_it_away`, `kill_wakes_a_parent_parked_on_the_completion_future` | `termination_of_the_last_group_member_reclaims_the_groups_futures` (stamp visible, no waiter) |
| 2 mark `Terminated` | `kill_ready_task_stamps_interrupted_and_clears_it_away`, `kill_blocked_task_leaves_it_unresurrectable` | — (state not asserted directly; covered via 4 and 5) |
| 3 reap (`reap_task_resources` body) | `kill_discards_the_owners_other_futures_and_spares_the_completion`, `kill_closes_the_victims_ipc_connections`, `kill_abandons_the_parked_receive_on_the_victims_connection`, `the_reap_clears_connections_futures_and_timer_entries_alike` (body directly) | — |
| 4 `portio::revoke` | `kill_surrenders_the_targets_port_grants` | — |
| 5 group gate (last live member) | `kill_reclaims_the_group_only_when_the_last_member_dies`, `a_loaded_program_group_survives_until_the_last_member_dies_via_kill` | `a_loaded_program_group_survives_until_the_last_member_dies_via_exit` |
| 6 retire asymmetry | the kill tests above leave the scheduler state consistent | `exit_drops_the_task_when_the_scheduler_removes_it` (terminate does not remove; the scheduler does) |

Gaps closed by M0, matching the plan's list:

- `terminate_wakes_a_parked_waiter_with_the_status_and_spares_the_completion` — a watcher parked on the dying task's completion is woken to `Ready`, the completion carries `Clean(7)` and stays consumable, and a sleep future owned by the victim is consumed by the sweep.
- `terminate_surrenders_the_dying_tasks_port_grants` — after `terminate_with_status`, a second task can acquire the dead task's port range; without the revoke, `authorize_acquire` answers `PortRangeBusy` (checked in `platform::portio::acquire`).

Both must pass unchanged before and after M2 — the plan's proof of behavioural neutrality.

Gate: `cargo xtask check > /tmp/opencode/task-lifecycle/m0-check.log 2>&1; echo $?` → `exit=0`, tail: `==> check: all stages green`. `cargo test -p kernel -- --test-threads=1` → 553 passed, 0 failed.

### M1 + M2 — lifecycle, adapters, switch-over

(single commit or two, and why; gate output; `unsafe` baseline before and after)

### M3 — documentation

(files updated; grep result for the old names)

### V — merge evidence

(`cargo xtask verify` command, exit code, log path, stage list, per-arch suite results)

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.
