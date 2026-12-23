# IPC bug fixes — implementation evidence log

Parent document: `plans/ipc-bug-fixes.md`. Base: `main@ce77c9f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.

## Milestones

### M0 — pin the behaviour

Edits: `kernel/src/ipc/ipc_manager.rs` test module gained two tests. Three of the five M0 behaviours were already pinned at the manager layer: `read_membership_rejects_non_client_intruder` (the client reads a server object; a third task gets `NotReadable`) and `client_written_object_readable_by_server_task` (the server task reads a client object). The other two were pinned only at the `data_manager` layer (`writer_cannot_read_own_object_is_not_readable`, `budget_exhaustion_then_refund_after_release`), so M0 adds:

- `a_task_cannot_read_the_object_it_wrote` — the client writes on its own connection and `read_data` answers `NotReadable`. This is the one case where the `locate` writer guard and the membership predicate interact (the predicate alone would allow the connection's client), and it is the pin M2 must not break.
- `release_by_the_writer_refunds_the_written_budget` — four 64 KiB writes exhaust the 256 KiB budget, the fifth fails with `BudgetExceeded`, a release by the writer refunds it and the write succeeds again.

Gate 1: `cargo test -p kernel ipc -- --test-threads=1` — 103 passed, 0 failed. The two new tests pass on the unchanged code, which is what M0 requires: the behaviour is pinned, not changed.

Gate 2: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-gate cargo xtask check` — `PASS m0-gate exit=0 head=1d6f0ec6283c seconds=143 DIRTY-TREE`. The dirty tree is the edit itself.

Gate 3, clean head after the M0 commit `5674256`: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-gate-clean cargo xtask check` — `PASS m0-gate-clean exit=0 head=5674256fb320 seconds=28`. The gate is green on the committed M0 head; no document claim changed, so no doc edit accompanies it.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
