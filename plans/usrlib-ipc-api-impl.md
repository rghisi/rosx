# usrlib IPC API — implementation evidence log

Parent document: `plans/usrlib-ipc-api.md`. Base: `main@61e4363`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The plan's precondition (PR #248 merged) held at takeover time: `origin/main` carried `2f125ef3` (PR #248) and `055c5d03` (#245). The branch merged `origin/main` at `9a1f95e6` before any M0 work, so every M0 reading is against the merged tree.
- M0's pipe-bug check needs no fix and no report: PR #248's review round "the stdio pipe connection" already removed the static connection cache (`usrlib/src/stdio.rs` now builds a per-call `KernelTransport` and disconnects after each `write`/`read`/`print`), and pins it with `b3_a_spawned_task_prints_into_the_pipe` in `tests-integration/tests/ipc_bugs.rs`. The plan said to record the fix and its test if #248 fixed it; this is that record.
- M0's unbind pin is a new permanent kernel unit test, not a throwaway: the behaviour the migration depends on (a parked client receive is not woken or abandoned by a server's death) is a kernel invariant worth pinning, matching how PR #248's M0 pinned the read and release rules.
- The three **Unverified:** coverage gaps (`threads`, `echo`, `uartd` on riscv64) all turned out to have coverage, so no new characterisation case was added. The evidence per program is in the M0 mapping table below.
- The plan's M1–M10 were bold paragraphs, which `plan-table.sh` (and so `plan-status.sh` and the PR commit table) cannot see: it only recognised M0 and V and printed a wrong `NEXT`. The milestone titles are now `###` headings like M0, V and `plans/ipc-bug-fixes.md` use; the text of every milestone is unchanged.

## Milestones

### M0 — pin the behaviour

Precondition and re-reads. Merged `origin/main` (`9a1f95e6`), which carries PR #248 (`2f125ef3`). Re-read the four behaviours the migration must keep, all present in the merged tree:

- Release rule: `IpcManager::readable_by` is the one predicate for `read_data` and `release_data`; a reader can release a server object, a third task cannot (`docs/decisions/data-release-follows-read-rule.md` matches the code).
- B1, `TcpStream` read state: `protocol/tcp/src/client.rs` holds `ReadState::{Idle, Waiting, Arrived}`, classifies replies with the pure `send_step`, keeps an `Arrived` reply across `send_chunk` and re-arms only from the live entry state.
- B2, `input.rs`: the static connection cache is gone; `transact` connects, exchanges and disconnects per call; the boot-time retry loop stays.
- A2, `ip` client hand-off: no `outbound` list; the payload handle is handed over with `core::mem::forget` only after `ipc_send` succeeded, and every error path drops it.

The suspected pipe bug (B2's shape in `stdio.rs`): settled as fixed by PR #248 — see Decisions taken. Its test is `b3_a_spawned_task_prints_into_the_pipe`.

The parked-receive claim, settled by a new kernel unit test. `kernel/src/ipc/ipc_manager.rs` gained `a_parked_client_receive_stays_parked_when_its_server_group_dies`: connect, park a client receive, `unbind_group`, then the future is still live and not completed, nothing was abandoned, and a send on the connection answers `ConnectionNotFound` (the server mailbox is gone). The mechanism read from the code: `unbind_group` removes only the server's mailbox and abandons receives parked on it; the client's receive sits on the client's own mailbox, which only `disconnect` or the client's group reclaim touches. The companion test `unbind_group_removes_the_mailbox_and_keeps_the_clients_connection` already pinned the name unbind, the send failure and the client mailbox staying parkable.

Integration coverage per migrated program (settle of the plan's listing task; `ls tests-integration/tests` plus a `send_line` sweep over the suite):

| program | covering integration case(s) |
|---|---|
| mem | `kstats_mem`, `boot_and_exit_status`, `shell_single_shots`, `rom_release` |
| ps | `ps_listing`, `boot_and_exit_status` |
| shell (incl. `random`) | `ipc_random`, `shell_single_shots`, `shell_background`, `pipes`, `ctrl_c`, `ted_edit` |
| pci client / pcid | `disk_boot` (init runs `pci` to `[INIT] pci ready`), `ipc_listing` (`ipc ls pci`) |
| ata client / atad | `ata_read`, `ata_write`, `ata_identify`, `ata_stress`, `disk_boot` |
| vfs client / vfsd | `ipc_vfs`, `vfs_hdd_flow`, `ted_edit`, `fat_partition_flow`, `partitioned_hdd_flow` |
| block client / blockd | `blockd_refresh_witness`, `disk_boot` |
| ping (rounds and burst) | `ipc_ping`, `ipc_wake_latency` |
| bulk / echo server | `ipc_bulk` (the `bulk` app talks to `bulk/echo0`, started by init) |
| randomd / pong | `ipc_random`, `ipc_ping` |
| init | `disk_boot`, `rom_release` |
| inputd / ps2d | `ctrl_c`, `ted_edit`, `ipc_bugs` b2 (read_char rides inputd); ps2d runs via init's `[INIT] input/ps2keyboard0 ready` probe (`boot_and_exit_status`) and `ipc_listing` |
| TcpStream / tcpd / tcp | `tcp_slirp`, `ipc_bugs` b1, b1-2w, b1b, b1b-close |
| uartd (riscv64) | the verify riscv64 phase runs the shell-session cases over UART, which is uartd's input path; the M0 verify below is its evidence |
| bench | `bench_baseline`, `bench_allocator` (the pipe_path shape has no case; M6 migrates it and the pipes suite is its nearest witness) |
| threads | `boot_and_exit_status` (`returning_threads_terminate_and_wake_their_parent`, `piped_threads_do_not_close_the_pipe_for_the_rest_of_the_program`), `ipc_bugs` b3/b4 (spawned tasks print into a pipe) |
| ne2kd / ne2k | `ne2k_smoke`, `ne2k_watch`, `arp_watch` |
| ipd / ip / arp | `ip_slirp`, `ip_inject`, `ip_arp_retry`, `arp_slirp`, `arp_watch`, `ipc_bugs` a2 |

The plan's three **Unverified:** names settle as: `threads` covered (two `boot_and_exit_status` cases), `echo` covered (`ipc_bulk`), `uartd` on riscv64 covered (the verify riscv64 phase). No characterisation case was added.

Baseline binary sizes (ELF file bytes, `target/rosx-user/release` and `target/rosx-i486-user/release`, built at the M0 merge `9a1f95e6` plus the test-only edit; the comparison point for V is this table):

| app | x86_64 | x86_32 |
|---|---|---|
| mem | 48632 | 45004 |
| ps | 51240 | 46936 |
| shell | 110560 | 104188 |
| pci | 61104 | 55816 |
| ata | 75800 | 70080 |
| vfs | 76152 | 71536 |
| bulk | 55576 | 51160 |
| ping | 65232 | 60312 |
| init | 89992 | 83376 |
| randomd | 49728 | 45144 |
| echo | 51416 | 46508 |
| pong | 58912 | 53840 |
| pcid | 64144 | 59092 |
| blockd | 93800 | 86392 |
| atad | 72888 | 68688 |
| vfsd | 253184 | 252912 |
| inputd | 52320 | 48588 |
| ps2d | 51008 | 46496 |
| bench | 67624 | 62316 |
| threads | 63672 | 58260 |
| tcp | 69616 | 64436 |
| uartd | 54224 | 49272 |
| ne2kd | 86000 | 79580 |
| ipd | 93616 | 88576 |
| arp | 75264 | 69312 |
| ne2k | 74296 | 67740 |
| ip | 81048 | 74432 |
| tcpd | 105992 | 99152 |

Gate:

- `cargo test -p kernel ipc -- --test-threads=1` — 113 passed, 0 failed; the new test alone: 1 passed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-gate cargo xtask check` — `PASS m0-gate exit=0 head=9a1f95e6c1e0 seconds=134 DIRTY-TREE`. The dirty tree is the M0 test edit itself.
- The plan's gate `cargo xtask verify` on the committed M0 head `713bc83e`: `bash .claude/skills/xtask-verify/scripts/suite.sh m0-verify cargo xtask verify` — `PASS m0-verify exit=0 head=713bc83e8c82 seconds=810`; the log ends `verify: gate, build, integration on every arch, and boot-test all green`, 387 test-binary results ok, 0 failed. The merged tree is sound before any migration edit, which is what M0's gate proves. The commit that records this verdict is docs-only.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | the commit was rejected once: the impl log written with the write tool lacked the final newline; check-style caught it at the pre-commit hook | ENV-TRAP | one failed commit attempt
