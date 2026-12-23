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

### M1 — the probe app and the test file

Edits:

- `apps/ipcprobe/` — the probe app with its `usrlib::help` spec and no cases yet; called bare or with an unknown argument it prints the usage error, `ipcprobe help` renders the spec.
- Registered like `leaky`: workspace `Cargo.toml` members; `xtask/src/arch.rs` `USER_APPS` (50 → 51); `system/src/boot_disk.rs` `APP_DIRECTORIES` as `Directory::Tests` (50 → 51, `table_carries_fifty_one_apps_with_unique_names`), `RISCV64_APPS` (35 → 36, `riscv64_roster_carries_thirty_six_unique_apps` — the app needs only IPC, which the riscv roster rule allows), `tests_directory_taxonomy_is_pinned`; `xtask/arch-rules.txt` row `ipcprobe: system usrlib`.
- `tests-integration/tests/ipc_bugs.rs` — one case, `ipcprobe_answers_help`, that boots, runs `ipcprobe help` and expects the usage and summary lines. Row added to `tests-integration/README.md`.

The help sweep in `boot_and_exit_status` picks the app up from the roster tables automatically; it ran `ipcprobe help` inside both arch runs below. No architecture doc pins an app count, so no doc changed.

Gate 1: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-gate cargo xtask check` — `PASS m1-gate exit=0 head=707c691e1319 seconds=53 DIRTY-TREE` (dirty tree is the M1 edit itself).

Gate 2: `cargo xtask build x86_64` and `cargo xtask build x86_32` — both wrote their unified FAT disks; the boot disk now carries `IPCPROBE` in `/tests` on both.

Gate 3, x86_64: `ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=<target/rosx/release/rosx> … run-suite.sh m1-x86_64 cargo test -p tests-integration --test ipc_bugs --test boot_and_exit_status -- --test-threads=1` — `PASS m1-x86_64 exit=0 seconds=28`; log: `ipcprobe_answers_help … ok`, `boot_shell_and_exit_status_share_one_session … ok` (the sweep covers all 51 apps including `ipcprobe`).

Gate 4, x86_32: same command with `ROSX_ARCH=x86_32` and the i486 kernel — `PASS m1-x86_32 exit=0 seconds=27`; same two tests ok.

Clean head after the M1 commit `d9c106a`: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-gate-clean cargo xtask check` — `PASS m1-gate-clean exit=0 head=d9c106aebc93 seconds=25`. Friction: the final-newline gate rejected the commit twice because the three new files lacked a trailing newline; fixed at the cause, no gate loosened. Lesson: none — the gate did its job on first contact.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M1 | commit rejected twice: three new files lacked the final newline; the gate caught it both times | TASK | two commit attempts
