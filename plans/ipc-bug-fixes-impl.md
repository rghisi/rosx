# IPC bug fixes — implementation evidence log

Parent document: `plans/ipc-bug-fixes.md`. Base: `main@ce77c9f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M2: the release path reaches the predicate through a new caller-blind `IpcDataManager::object_endpoints` instead of `locate`, whose writer guard would refuse the writer's own release before the predicate runs. The predicate stays the single authority, in `IpcManager`.
- M3: the probe's file name is `/a3probe.bin`, not a longer name — the FAT root enforces the 8.3 stem. The plan's "root is writable" holds on both x86 arches, so no RAM volume mount was needed.
- M4: the probe parks before it sends — `request_status` and `send_ip` run back to back with no sleep, then `receive`. The plan's 200 ms sleep let `ipd` pre-process the Status request, and the wake from `send_ip` then handed the CPU to `ipd`, which drained before the probe could release; with the sleep the case never failed (3 runs). The park-first order is the one `tcpd` lost 6/6 with (`plans/tcpd-impl.md` M7), and it fails 3/3 without the fix.
- M5: the B1b cases bring the network up ipd → `ip config` → tcpd, not in the tcp_slirp order. tcpd only learns the configuration from the bind-time Status reply, so the tcp_slirp order makes the first probe run answer `NotConfigured` and doubles the case time (258 s vs 17 s per pair); the pre-fix failure was re-confirmed with the new order.
- M6: the plan guessed the pre-fix symptom as `write` never returning; the actual symptom is `write failed: Protocol`, because the host's echo `Data` reply lands on the write's future after the `Sent` reply consumed the old one. The gate's observable (no `wrote` line, case FAILED) holds either way, so the fix proceeded.
- M7: the benchmark runs as a probe case (`b2-bench`) with a test caller, so the "no test-only production surface" rule holds and every suite log carries the number; the bench test asserts completion only, never a timing bound.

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

### M2 — A1: a reader can release

Test-first, per the plan. Added to `kernel/src/ipc/ipc_manager.rs`: `a_client_releases_a_server_object_it_read`, `a_server_releases_a_client_object_it_read` and `a_third_task_cannot_release_a_server_object`. On the unchanged code the first two FAIL as the plan requires (`assertion left == right failed`: `release_data` answered `Err(NotFound)` where the reader's release must be `Ok(())`); the third passes before and after — a refusal stays a refusal.

Edits:

- `kernel/src/ipc/ipc_manager.rs`: the one predicate `readable_by` (not the writer, and either the caller or the writer is the connection's client) routes both `read_data` and `release_data` (checklist §2). `release_data` accepts the writer, or a task the predicate lets read; a refusal stays `DataError::NotFound`. The refund stays on the writer's budget because `refund` runs inside `data_manager.release` with the object's own writer.
- `kernel/src/ipc/data_manager.rs`: `release` lost its caller parameter — the authority now lives in `IpcManager`, so the data layer is caller-blind. `locate` keeps the read guard (the writer cannot read its own object) and delegates to the new caller-blind `object_endpoints`, which the release path uses to reach the predicate; without it, a writer's own release would fail the read guard before the predicate ever ran.
- Tests updated to where the authority lives: `release_by_non_writer_is_not_found` became `release_takes_no_caller_the_read_rule_lives_above` (the data layer releases and refunds regardless of caller; the refusal rule is now pinned at the manager layer by `a_third_task_cannot_release_a_server_object`); `server_reply_budget_is_refunded_when_the_writer_releases` became `server_reply_budget_is_refunded_when_the_object_is_released`; `release_of_a_client_written_object_is_writer_only` was deleted — it encoded the refused-reader release the maintainer approved changing on 2026-12-22, and `a_server_releases_a_client_object_it_read` is its replacement.
- `docs/architecture/ipc-and-futures.md`: the release rule is now an invariant, naming `readable_by`, the `NotFound` refusal, the writer-side refund and the caller-blind `IpcDataManager::release`.

Gate: `cargo test -p kernel ipc -- --test-threads=1` — 105 passed, 0 failed (the two tests pass after the fix). Full kernel suite `cargo test -p kernel -- --test-threads=1` — 828 passed, 0 failed. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-gate cargo xtask check` — `PASS m2-gate exit=0 head=68be0783c446 seconds=29 DIRTY-TREE` (the dirty tree is the M2 edit). Clean head after the M2 commit `0037d01`: `PASS m2-gate-clean exit=0 head=0037d01433ef seconds=25`.

Decision taken: the release path reaches the predicate through a new caller-blind `object_endpoints` on `IpcDataManager` rather than through `locate`, because `locate`'s writer guard would refuse the writer's own release before the predicate could accept it. The plan did not name this seam; the predicate stays the single authority in `IpcManager`.

### M3 — A3: replies are freed when read

The **Unverified** claim is verified: the root is writable on both x86 arches (FAT), so the probe writes its file directly and needs no RAM volume. One deviation: the file name had to fit the FAT 8.3 stem — the first run failed with `Vfs(InvalidPath)` on `/ipcprobe-a3.bin`; the probe now writes `/a3probe.bin`.

Edits:

- `apps/ipcprobe`: the `a3` case — pre-clean, write a 64 KiB file, open five `Vfs` connections from one task, read 64 KiB on each and keep all five open, print one `IPCPROBE A3 read <n> ...` line per connection, print `IPCPROBE A3 done <k>/5`, then close, disconnect and delete. The app gained its `vfs-protocol` dependency (arch-rules row updated to `ipcprobe: usrlib vfs-protocol`) and a `help` command row.
- `tests-integration/tests/ipc_bugs.rs`: `a3_five_idle_connections_keep_their_read_replies_freed` asserts the `done 5/5` line.
- The fix: `usrlib::ipc::receive_data` and the `vfs` client's `drain_data_object` now hold a `UserDataHandle` for the token they drain, so its `Drop` releases the object on every path (read complete, or error). A release of a stale token fails on the generation check and is ignored, which is how the servers' next-request fallback coexists with this.

Callers checked before the change, per the plan: `ping`, `pong`, `echo`, `ps` and the bench `pipe_path` each read a message's payload exactly once and none re-sends the drained token; `apps/bulk` already ignores its release errors (`let _ = handle.release()`), which is what the server releasing first now relies on.

Before the fix, on the M2 kernel with the unfixed client (`m3-a3-before`): the case FAILED with exactly the predicted shape —

```
IPCPROBE A3 read 0 ok 65536
IPCPROBE A3 read 1 ok 65536
IPCPROBE A3 read 2 ok 65536
IPCPROBE A3 read 3 ok 65536
IPCPROBE A3 read 4 failed: Vfs(ServerResource)
IPCPROBE A3 done 4/5
```

After the fix:

- `m3-a3-after` (x86_64): `ipc_bugs` 2 passed, 0 failed.
- `m3-regress-x86_64` (x86_64): `ipc_bulk`, `ipc_ping`, `ipc_vfs`, `ps_listing`, `ted_edit` — 10 passed, 0 failed.
- `m3-regress-x86_32` (x86_32): `ipc_bugs` plus the same five — 12 passed, 0 failed. `ipc_vfs` reports its existing `not_ported_to_x86_32` skip guard on x86_32 (0.00 s, passes by skip); that guard predates this plan.
- Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-gate cargo xtask check` — first run FAIL on the final-newline rule for `apps/ipcprobe/src/main.rs` (fixed at the cause), then `PASS m3-gate exit=0 seconds=29 DIRTY-TREE`. Clean head after the M3 commit `ffe4a03`: `PASS m3-gate-clean exit=0 head=ffe4a03a3dc3 seconds=25` (the commit that cites this verdict is docs-only).

### M4 — A2: payloads live until ipd reads them

The **Unverified** claim is verified, with one deviation in the probe sequence. The plan's `request_status`, sleep 200 ms, `send_ip`, `receive` does **not** reproduce the bug: the sleep lets `ipd` process the Status request while the probe sleeps, so the reply is already queued when `send_ip` runs, and `send_ip`'s wake hands the CPU to `ipd`, which drains the payload before the probe can release it — three runs, no `[IPD] send payload unread`. The sequence that reproduces it is the one `tcpd` empirically lost 6/6 with (`plans/tcpd-impl.md`, M7 friction): park first — `request_status`, `send_ip` back to back with no sleep, then `receive`. The client parks before `ipd` has processed anything, so the Status reply wakes the client mid-queue and its release lands before `ipd` drains the `SendIp` payload. Three runs before the fix, all FAIL with `[IPD] send payload unread`; the deviation is recorded under Decisions taken.

Edits:

- `apps/ipcprobe`: the `a2` case — connect, `request_status`, `send_ip` a small payload, `receive`, sleep, `status`, print `IPCPROBE A2 done`; the app gained its `ip-protocol` dependency (arch-rules row now `ipcprobe: ip-protocol usrlib vfs-protocol`) and a `help` command row.
- `tests-integration/tests/ipc_bugs.rs`: `a2_the_payload_outlives_the_read_by_ipd` — `requires_ne2k`, `spawn_ne2k_pci`, `start_ipd`; asserts the log has no `[IPD] send payload unread` **and** has the `[IPD] send to ... refused` line, which proves the unconfigured `ipd` drained the payload before refusing it.
- `apps/ipd/src/main.rs`: the `SendIp` handler releases the payload after `drain_incoming`, on success and on a length mismatch (the new `release_payload` helper; a stale token fails the generation check and is ignored). The reader releases what it drained — allowed by the M2 rule because the writer is the connection's client.
- `protocol/ip/src/client.rs`: the `outbound` list is gone. `send_ip` hands the handle over with `core::mem::forget` only after `ipc_send` succeeded; every error path before that drops the handle, and `Drop` releases it. `consume_receive`, `transact` and `disconnect` no longer release sent payloads on an incoming message — that release was the bug.

Gate:

- Before the fix (x86_64, three runs): FAILED with `[IPD] send payload unread` every time (`m4-a2-before` was the first, sleep-included, non-reproducing run; the park-first variant failed 3/3).
- After the fix (x86_64, three runs): `ipc_bugs` 3 passed, 0 failed.
- `m4-regress-x86_64`: `ip_arp_retry`, `ip_inject`, `ip_slirp`, `tcp_slirp` — 4 passed, 0 failed.
- `m4-regress-x86_32`: `ipc_bugs` plus the same four — 7 passed, 0 failed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m4-gate cargo xtask check` — `PASS m4-gate exit=0 seconds=25 DIRTY-TREE`. Clean head after the M4 commit `5593310`: `PASS m4-gate-clean exit=0 head=559331009c0e seconds=27` (the commit that cites this verdict is docs-only).

### M5 — B1b: tcpd keeps unread data

The **Unverified** claim is verified. The plan's probe sequences fail exactly as written: with the unfixed `serve_accepted`, `b1b` prints `IPCPROBE B1B read failed: Transport` and `b1b-close` prints `IPCPROBE B1B-CLOSE close failed: Transport` — tcpd's `release_held(owner)` on every accepted request freed the `Data` object parked for a read that had timed out, before the client drained it.

Edits:

- `apps/ipcprobe`: the `b1b` and `b1b-close` cases (`ipcprobe b1b <ip> <port>`), plus the `tcp-protocol` dependency (arch-rules row now `ipcprobe: ip-protocol tcp-protocol usrlib vfs-protocol`) and two `help` command rows. `b1b`: connect, `read_timeout` 500 ms (prints `timeout`), sleep 4 s, `write`, `read`, print `IPCPROBE B1B data <n> <text>`, `close`, `done`. `b1b-close`: connect, `read_timeout`, sleep 4 s, `close`, print `closed`, `done`.
- `tests-integration/tests/ipc_bugs.rs`: `early_server` (accept, sleep 1 s, write `early`, keep the socket open draining guest writes) and the two cases `b1b_unread_data_survives_a_later_write` (asserts `IPCPROBE B1B data 5 early`) and `b1b_close_drains_the_held_data_of_its_cancelled_read` (asserts `IPCPROBE B1B-CLOSE closed`), both `requires_ne2k`.
- `apps/tcpd/src/main.rs`: `serve_accepted` no longer calls `release_held(owner)`. The `DATA_HELD_FRAMES` cap and the `forget_owner` release are unchanged, as the plan requires.

One harness deviation: the cases bring the network up in the order ipd → `ip config` → tcpd, not the tcp_slirp order ipd → tcpd → `ip config`. tcpd learns the configuration only from the Status reply at bind time, and a later `ip config` is never pushed, so with the tcp_slirp order the first probe run always answers `NotConfigured` and `run_command` burns its whole budget retrying — 258 s per pair instead of 17 s. Configuring ipd before tcpd starts removes the race; the pre-fix failure was re-confirmed with the new order (both cases FAILED).

Gate:

- Before the fix (x86_64, with the final harness order): both cases FAILED with the `Transport` lines above.
- After the fix: `m5-regress-x86_64` — `ipc_bugs` 5 passed, `tcp_slirp` 1 passed. `m5-regress-x86_32` — the same, 6 passed, 0 failed.
- `cargo test -p tcpd`: 50 passed, 0 failed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m5-gate cargo xtask check` — `PASS m5-gate exit=0 seconds=26 DIRTY-TREE`. Clean head after the M5 commit `b5f0c85`: `PASS m5-gate-clean exit=0 head=b5f0c85a37b2 seconds=25` (the commit that cites this verdict is docs-only).

### M6 — B1: write after a timed-out read

The **Unverified** claim is verified, with a different symptom than the plan guessed. The plan expected the `Sent` reply to complete the old future so `write` never returns. What happens: the `Sent` reply does complete the old future, but the host's echo `Data` reply then lands on the write's fresh future, and the old `send_chunk` catch-all maps a `Data` reply to `Protocol` — so `write` fails fast with `IPCPROBE B1 write failed: Protocol` instead of hanging. The gate's observable holds either way: no `IPCPROBE B1 wrote` line within the budget, and the case FAILED before the fix (`m6-b1-before`, two 60 s attempts, 125 s).

Edits:

- `apps/ipcprobe`: the `b1` case (`ipcprobe b1 <ip> <port>`) — connect, `read_timeout` 500 ms, `write` `hi\n`, print `IPCPROBE B1 wrote`, `read`, print `IPCPROBE B1 data <n> <text>`, `close`, `done`; one `help` command row.
- `tests-integration/tests/ipc_bugs.rs`: `echo_line_server` (accept, wait for a line, reply `echo: <line>`, keep the socket open) and `b1_write_after_a_timed_out_read_returns` — asserts `IPCPROBE B1 wrote` and `IPCPROBE B1 data 9 echo: hi`.
- `protocol/tcp/src/client.rs`: `TcpStream` holds its read state as `ReadState::{Idle, Waiting(future), Arrived(reply)}` instead of `pending` + `outbound`. `send_chunk` waits on the waiting future when there is one and classifies every reply with the pure `send_step(reply, outstanding_read)`: `Sent` finishes the write and re-arms a still-outstanding read; `Data`/`Eof` is stored as arrived, a fresh waiter is parked and the loop waits again for the write's own answer; `Closed` is stored and answers the write with its error; `Err` is the write's answer. `read` and `read_timeout` consume an arrived reply without a new request; `finish` drains or drops it. The sent payload is released only when its own `Send` answer is decoded — the `outbound` list and the release-on-any-reply pattern are gone. No wire change.

One bug found by the suite while fixing, and fixed in the same pass: the first cut re-armed the read from the state at `send_chunk` entry, so a `Data`-then-`Sent` sequence overwrote the stored `Arrived` reply and `b1b` hung on its `read` (`m6-b1-after`, 144 s). The re-arm decision now follows the live state: a deferred `Data`/`Eof` consumed the read, so the `Sent` that follows it does not re-arm.

Gate:

- Before the fix (x86_64): FAILED — `IPCPROBE B1 write failed: Protocol`, no `wrote` line (`m6-b1-before`).
- After the fix (x86_64): `m6-b1-after2` and `m6-regress-x86_64` — `ipc_bugs` 6 passed; three more single-case runs of `b1_write_after_a_timed_out_read_returns`, all passed (5 consecutive). `m6-regress-x86_32` — `ipc_bugs` 6 passed, `tcp_slirp` 1 passed.
- `cargo test -p tcp-protocol`: 18 passed, 0 failed — including one unit test per arm of the Design (`send_step`: `Sent` with and without an outstanding read, `Data`, `Eof`, `Closed`, `Err`, stray `Ack`/`Connected`).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m6-gate cargo xtask check` — `PASS m6-gate exit=0 seconds=29 DIRTY-TREE`. Clean head after the M6 commit `a4f2a86`: `PASS m6-gate-clean exit=0 head=a4f2a8652b58 seconds=25` (the commit that cites this verdict is docs-only).

### M7 — B2: read_char from a spawned task

The **Unverified** claim is verified exactly as the plan predicted. Before the fix the worker prints `IPCPROBE B2 char '\0'` with no key ever involved (`m7-b2-before`): the main task's `try_read_char` cached its connection in the static, the worker's send on that connection never reaches `inputd` as its own request, and the worker's wait gets no reply.

Edits:

- `apps/ipcprobe`: the `b2` case — the main task calls `try_read_char` once, spawns the worker and waits for it; the worker prints `IPCPROBE B2 waiting`, calls `Syscall::read_char` and prints `IPCPROBE B2 char <ch>`; the main task prints `done`. The `b2-bench` case — 1000 `try_read_char` calls timed with `Syscall::now`, printing `IPCPROBE B2-BENCH 1000 calls <ms> ms`.
- `tests-integration/tests/ipc_bugs.rs`: `b2_read_char_from_a_spawned_task_gets_its_key` — waits for `waiting`, sends one `x` key, asserts `IPCPROBE B2 char 'x'`; `b2_bench_completes_a_thousand_nowait_reads` — runs the bench case and eprintlns the bench line so every suite log carries the number.
- `usrlib/src/input.rs`: the static connection cache is gone. `transact` connects, exchanges and disconnects per call; the boot-time retry loop (50 attempts, 100 ms) stays in `connect`.

Benchmark (1000 `try_read_char` calls, `Syscall::now` around the loop, guest-side, 3 runs per tree first, 8 for x86_64 after the borderline first cut; baseline tree = `fd38225`'s `usrlib/src/input.rs` plus the bench harness, new tree = the M7 commit):

- x86_64: baseline median 35 ms (samples 30,30,30,30,40,40,40,40), new median 60 ms (50,50,50,60,60,60,60,60) — **+71% (1.7x)**.
- x86_32: baseline median 60 ms (60,60,60), new median 90 ms (90,90,100) — **+50% (1.5x)**.
- The plan's stop line is "more than twice as slow"; neither arch crosses it, so the work continues. The worst single-sample pairing on x86_64 (30 vs 60 ms) is exactly 2x, not more. New tree SHA: `5f6c7a4` (the M7 commit); its clean head: `PASS m7-gate-clean exit=0 head=5f6c7a4300c5 seconds=27` (the commit that cites this verdict is docs-only).

Gate:

- Before the fix (x86_64): FAILED — `IPCPROBE B2 char '\0'`, no key (`m7-b2-before`).
- After the fix: `m7-regress-x86_64` — `ipc_bugs` 8 passed, `ctrl_c` 1, `shell_background` 1, `ted_edit` 6; `m7-regress-x86_32` — the same, 16 passed, 0 failed.
- `cargo test -p usrlib`: 93 + 3 passed, 0 failed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m7-gate cargo xtask check` — `PASS m7-gate exit=0 seconds=28 DIRTY-TREE`. The clean-head verdict follows the commit.

## V — merge evidence

The first full-verify run (`v-verify2`, head `602afb0`) failed on `a3_five_idle_connections_keep_their_read_replies_freed`: all five reads succeeded (`IPCPROBE A3 done 5/5` printed in full), but the harness race bit — the test waited for the needle `IPCPROBE A3 done`, a strict prefix of the asserted line, and `content_since` read the buffer before the trailing ` 5/5` chunk arrived. The product output was correct; the defect was in the test. Fix: the needle is now the complete asserted fact (`IPCPROBE A3 done 5/5`); the predicate runs against the accumulated buffer, so chunk splits no longer matter. No other case waits on a prefix of its assertion — every other report assertion checks content printed before the waited needle, which the contiguous buffer covers.

After the fix: the A3 case passed 3/3 on x86_64 and 3/3 on x86_32, the full `ipc_bugs` suite passed 8/8 on x86_64 (`v-flake-gate` PASS, `cargo xtask check` exit=0).

The second full verify (`v-verify3`, head `f2b6513`) failed on the riscv64 phase's `rom_release`: free 253158 KiB against the pin 253426. Attribution by measurement: the base tree (merge commit `1d6f0ec`, no fixes) measures free 253423 KiB and passes; the fixed tree measures 253158 KiB, stable across three runs. The growth is the plan's own footprint — `ipcprobe` (178 KiB, new in the riscv64 roster), 36 apps relinked against the changed usrlib (+0.5–1.1 KiB each), +260 B kernel text — and riscv64 rides its whole app set in the ramfs root, so the ROM's 3420 → 3619 KiB growth lands on free RAM. The release invariant itself held on the fixed tree (one release, 3619 KiB, no `BAD-FREE`, no `[IRQGUARD]`). Re-pinned 253426 → 253158 with the decision record `docs/decisions/ipcprobe-free-pin-repin.md`, the ratchet both earlier pin records prescribed; the x86 pins and the vfsd cap are untouched. Gate after the re-pin: `v-repin-gate` PASS, `cargo xtask check` exit=0; the riscv64 `rom_release` passes with the new pin.

RISC-V `ipc_bugs`: verify's riscv64 phase ran all 8 cases — 8 passed, 0 failed. The NE2K cases (a2, b1, b1b, b1b-close) skip by their `requires_ne2k` guard on the diskless port; a3, b2, b2-bench and the help case ran for real.

Final verdict, from the `xtask-verify` verdict files: `PASS v-verify4 exit=0 head=aa245adffbe2 seconds=717` — `cargo xtask verify`, all seven stages (build + integration on x86_64, x86_32 and riscv64, boot-test), 387 test-binary results ok, 0 failed, the boot-test's four harness probes all answer as designed.

## PR review: the stdio pipe connection (same shape as B2)

The maintainer's review comment on PR #248 pointed at `usrlib/src/stdio.rs`: the `kpiped` connections sat in process-wide statics, so a spawned task printing into a pipe sends on another task's connection — and the kernel routes a send by `caller == client_task` (`ipc_manager.rs`), sending a non-client's message to the connection's **client** mailbox. The worker's own Write request lands in the main task's mailbox, the worker's `ipc_receive_message` pops it back as its own "reply" (`pop_front_async` pops a queued message at once), `decode_reply` fails, `print` swallows the `Protocol` error and the line vanishes.

Reproduced test-first, exactly as predicted: `b3-before` — `ipcprobe b3 | cat` prints `IPCPROBE B3 main` and `IPCPROBE B3 done` but the worker's line never arrives.

Fix: the connection cache is gone. `KernelTransport` holds its connection for the duration of one `write`/`read`/`print` call and disconnects after; `close_end` connects fresh for the `Close` request. Per-task connections — the comment's preferred shape — need a task identity the ABI does not expose (no task-id syscall exists), so they stay with the IPC API plan #249. kpiped accepts the per-call shape: pipe identity is the generation-carrying pipe id, not the connection, and a parked peer holds its connection while waiting, so `peer_died` never fires for a live task.

**Void, see M9 below.** Benchmark (500 piped line writes, `ipcprobe b3-bench | wc -l`, writer and reader both through stdio; baseline = `5bf6613`'s `stdio.rs` plus the bench harness):

| arch | baseline (cached) | new (per-call) | difference |
|---|---|---|---|
| x86_64 | 60 ms (60,60,60) | 70 ms (70,70,70,80,80) | +17% |
| x86_32 | 80 ms (80,80,80) | 100 ms (100,100,100,100,150) | +25% |

Gate:

- Before the fix: `b3-before` FAILED (worker line missing).
- After: `b3-after` — `ipc_bugs` 9 passed, `pipes` 1, `shell_background` 1, `shell_single_shots` 1; `b3-regress-x86_64` and `b3-regress-x86_32` — `ipc_bugs` 10 passed, `ctrl_c` 1, `pipes` 1, `shell_background` 1, `ted_edit` 6 each.
- `cargo test -p usrlib`: 93 + 3 passed, 0 failed.
- `b3-gate` PASS, `cargo xtask check` exit=0. Clean head after the fix commit `a8ae33c`: `PASS b3-gate-clean exit=0 head=a8ae33c5dfb0 seconds=27` (the commit that cites this verdict is docs-only).

Final merge evidence for the branch head, from the `xtask-verify` verdict files: `PASS b3-verify exit=0 head=9b9ec6767b39 seconds=734` — `cargo xtask verify`, all seven stages, 387 test-binary results ok, 0 failed; the riscv64 phase ran all 10 `ipc_bugs` cases (b3 included; the NE2K cases skip by their guard). This supersedes `v-verify4` (head `aa245ad`), which predates the stdio fix.

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## PR review round 2: four required findings

The maintainer left four required inline findings on PR #248 (all `usrlib/src/stdio.rs`-anchored except the first):

1. `protocol/tcp/src/client.rs:294` — `send_chunk` overwrites a stored `ReadState::Arrived(reply)` with `Idle`, so a second write (or the second chunk of one large write) drops the echo stored during the first, loses the TCP data and leaves the object charged to tcpd.
2. `kernel/src/kpiped.rs` — per-call connections break the dead-peer notice: `reader_conn`/`writer_conn` are recorded only at the first `Read`/`Write`, so `peer_died` for a parked request on a later connection finds no pipe end.
3. `kernel/src/kpiped.rs` — the `bulks` map grows without a limit: one entry per connection that gets a `DataBulk` reply, removed only when the same connection gets a second bulk reply, which per-call connections never do.
4. `docs/architecture/pipes.md` states rules the code no longer follows (writer-only release, one bulk object per reader connection, first-`Read`/`Write` connection binding).

### Finding 1: the stored read reply survives `send_chunk`

Reproduced test-first, exactly as the finding describes: the `b1-2w` probe case does a timed-out read, one small write, waits 500 ms for the echo to queue, then one 5000-byte write (two `send_chunk` calls over `MAX_PAYLOAD_BYTES`), then reads. The first chunk's wait receives the queued `Data` before its `Sent` (`Deferred` stores it as `Arrived`); the second chunk's `send_chunk` entry overwrote it with `Idle`. Pre-fix the probe prints `IPCPROBE B1-2W echo lost`; post-fix `IPCPROBE B1-2W data 10 echo: one`.

Fix, exactly as prescribed: `send_chunk` sets `Idle` only when it takes a `Waiting` future; an `Arrived` state survives the call and the next `read`/`read_timeout` takes it through `take_arrived`. The `Done` path re-arms only when the entry state was `Waiting` (`outstanding`), so the preserved `Arrived` is never overwritten. `finish` already drains an `Arrived` object on close/abort.

Gate evidence (x86_64, head `6973975` + working tree):

- Pre-fix: `b1-2w-before` FAILED exit=101 (report shows `echo lost` — the finding's observable).
- Post-fix: `b1-2w-after2` PASS exit=0 seconds=8; `b1-family` PASS exit=0 seconds=26 (`ipc_bugs` b1, b1b, b1b-close, b1-2w: 4 passed).
- `b1-gate` PASS exit=0 seconds=32, `cargo xtask check` all stages green.

### Finding 2: the pipe ends follow the current request's connection

`PipeTable` recorded `reader_conn`/`writer_conn` only at the first `Read`/`Write`, but per-call connections mean every parked request can sit on a later connection. `peer_died` matches victims by those two fields, so a dead peer's later connection found no pipe end: a killed writer left its reader without `Eof`, and a killed reader left a full ring's writer parked forever.

Fix, the finding's first option: `write` and `read` now record the connection of the current request for their end on every request that is not answered `Busy` (a Busy answer keeps the recorded connection of the parked request it refused). The `Busy` guard moves ahead of the recording in both paths; in `write` the guard also moves ahead of the `reader_open` check, which is neutral because every path that clears `reader_open` (`close` on the reader end, `peer_died` on the reader) also takes the parked write. Recording on the `Eof` and `BrokenPipe` answers as well lets a dead task's last connection still free its slot through `peer_died`.

Test-first, the finding's two cases, as unit tests on `PipeTable`:

- `peer_died_closes_the_writer_end_when_the_parked_write_used_a_later_connection`: fill the ring, park the write on a later writer connection, `peer_died` that connection; after draining, the ring answers `Eof` (the writer end is closed) instead of parking. Pre-fix: FAILED (the end stayed open).
- `peer_died_closes_the_reader_end_when_the_parked_read_used_a_later_connection`: serve a read on the first reader connection, park the next read on a later one, `peer_died` that connection; the next write answers `ERROR_BROKEN_PIPE`. Pre-fix: FAILED (the write woke the parked read instead).

Gate evidence:

- `cargo test -p kernel kpiped -- --test-threads=1`: pre-fix 2 failed / 30 passed; post-fix 32 passed.
- `cargo test -p kernel -- --test-threads=1`: 830 passed, 0 failed.
- `f2-pipes` PASS exit=0 seconds=64 (x86_64: `ipc_bugs` 11 passed including the new b1-2w, `pipes` 1 passed).
- `f2-gate` PASS exit=0 seconds=31, `cargo xtask check` all stages green.

### Finding 3: the bulk object belongs to the reader; kpiped keeps no per-connection state

The `bulks` map held one entry per connection that received a `DataBulk` reply and removed it only when the same connection received a second bulk reply. Per-call connections never repeat, so every bulk read left one entry in the kernel heap forever; disconnect freed the data object but not the map entry. The map's only job — releasing the previous object when a reply replaced it — died with the cached-connection design.

Fix: the map is gone. `deliver` writes the object and answers the token; `serve_one`, `reply_all` and `main` carry no bulk state; `KpipedHost::release_bulk` has no caller left and is removed from the trait, the kernel host and the fake. Ownership follows the M2 reader-release rule: the reader releases the object after reading it. `usrlib::stdio::read_bytes` now drops the bulk token after `read_bulk` (through the existing `drop_bulk`, best-effort), and the `bench` pipe-path drain loop releases after `ipc_data_read` — it holds one long-lived connection, so without the release its objects would accumulate against kpiped's budget. An object nobody reads is reclaimed by `gc_connection` on disconnect or task death, as before.

Test-first:

- Kernel: the existing replacement-release test was flipped to `FAKE_BULK_RELEASED.is_empty()` — pre-fix FAILED (kpiped released `[9]`). With the recorder removed together with the trait method, the test is now `a_bulk_reply_carries_its_own_object_on_every_read`: every read answers its own `DataBulk` token and writes its own object.
- usrlib: `a_bulk_reply_is_read_through_the_data_object` now asserts `dropped == [0x77]` — pre-fix FAILED (`dropped` was empty).

Gate evidence:

- `cargo test -p kernel kpiped -- --test-threads=1`: 32 passed post-fix; `cargo test -p usrlib`: 93 + 3 passed.
- `f3-gate` PASS exit=0 seconds=52, `cargo xtask check` all stages green.
- `f3-pipes` PASS exit=0 seconds=66 (x86_64: `ipc_bugs` 11, `ipc_bulk` 1 — the 73 KiB echo, budget and refund paths — and `pipes` 1, whose `cat /bin/shell | wc` rides the bulk reply path).
- The `bench` pipe-path release is compile-checked only; no integration case runs that app.

### Finding 4: `pipes.md` states the rules the code now follows

`docs/architecture/pipes.md` carried four claims the code no longer met: writer-only release (M2 moved release authority to `IpcManager::readable_by`), one bulk object per reader connection released by the next reply (the map is gone), end connections bound at the first `Read`/`Write` (the table now records the current request's connection), and stdio's cached connection (per-call since the B3 fix). The invariants (lines 13–14) and the design text (peer-death matching, bulk ownership, the stdio client half) are rewritten with the fixes above; the subsystem map now routes `kernel/src/kpiped.rs` and `usrlib/src/stdio.rs` to `pipes.md`, which no path rule did before.

### Round-2 review questions

1. Document claims vs code: `pipes.md` now states the current-connection recording, the reader-release rule and the per-call stdio connection; `system::pipe` is untouched; `data-release-follows-read-rule.md` matches `readable_by`.
2. Lower-layer names: `kpiped` still names only the `KpipedHost` trait and `system::pipe` numbers/layouts; the trait lost its one uncalled method (`release_bulk`), so it is smaller. The tcp client names `usrlib::syscall::Syscall`, the established syscall boundary.
3. Wrong-route release: a third party releasing a `DataBulk` object is stopped by `release_data` (`readable_by`: the connection must exist and the caller must be its client or the object's writer); kpiped no longer releases at all, so the service side has no release route to misuse.
4. Create-one/release-one loop: a bulk read used to insert a map entry that per-call connections never removed; it now writes one object the reader releases once, with `gc_connection` as the backstop. The loop no longer accumulates kernel-heap state.
5. `system`/`protocol/*` additions: none on the wire. `protocol/tcp/src/client.rs` changes the client-side read state machine only, and the change is the maintainer's own inline instruction (finding 1).
6. Stale numbers: the PR body's earlier verify verdict (`b3-verify`, head `9b9ec67`) is superseded by this round's verify; the b3-bench write-path numbers stand — this round does not touch the stdio write path.
7. x86_32 cost: no arch-specific code changed and no new feature-floor use; the x86_32 suites in the final verify carry the evidence. A bulk pipe read now costs one extra reader-side release syscall, replacing the dead kernel-side replace-release; no throughput number is claimed for it.

### Round-2 merge evidence

- `r2-verify` PASS exit=0 head=0b3df82 seconds=752 — `cargo xtask verify`: gate, build, integration on x86_64, x86_32 and riscv64, and boot-test all green ("verify: gate, build, integration on every arch, and boot-test all green", log `target/suite-logs/r2-verify.log`).
- The riscv64 `rom_release` free pin (253158 KiB) held with the grown ipcprobe: the pin is a floor (`free + FREE_SLACK_KIB >= pinned_free`), not an exact count, and both the x86_32 and riscv64 `rom_is_released_once_after_the_boot_plan` runs pass in this verify.
- The docs-only commit on top of the verified head records these verdicts; no code changed after `0b3df82`.

### Round-3 review: the false reuse clause and the shared-pipe `Busy` limit

Two comments after round 2.

1. Required, `docs/architecture/pipes.md` line 14: my "so a connection is never reused" clause was false — `apps/bench/src/pipe_path.rs` `drain_loop` holds one connection for all its reads, and kpiped does not control the connection a client uses. The clause is deleted; the invariant keeps the true claims (no per-connection bulk state, no reply waits on an unread object).
2. Question, `usrlib/src/stdio.rs`: two tasks of one program can write the same pipe; a full ring parks the first `Write` and the second is answered `ERROR_BUSY`, which `write_bytes` maps to `StdioError::Protocol` and `print`/`write` discard — silent output loss. The reviewer offered accepting the limit with a todo; accepted. The fix needs the stdio write entry to report errors (today it swallows because the console path cannot fail) or a per-pipe park queue — both are API-visible changes outside this PR. Recorded in `docs/todo/stdio-swallows-busy-when-two-tasks-share-a-pipe.md`.

Docs-only round; the round-2 merge evidence (`r2-verify` PASS head `0b3df82`) still covers the code, which this round does not touch.

### M8 step 0: the ring is 1024 bytes

Merged `origin/main` (`61adba3`, gate PASS 144 s). `RING_BYTES` 4096 to 1024, `pipes.md` and `docs/decisions/pipe-ring-is-1-kib.md`.

### M8: a refused writer waits and sends again

Edits: `kpiped` takes a write whole or parks it; `usrlib::stdio` retries `Busy` and `ConnectionCongested` (read and close retry the latter); `ipcprobe b4`; one integration case; `pipes.md`, `pipe-back-pressure-by-retry.md`; the todo file is deleted. No `unsafe`, no comment, no wire change.

Before the fix: `b4_two_tasks_writing_one_pipe_lose_nothing` failed on x86_64 with `IPCPROBE B4 main 21 worker 500 bytes 13405`. `a_parked_write_wakes_only_when_all_its_bytes_fit`, `a_short_write_does_not_pass_a_parked_one`, `a_write_that_does_not_fit_parks_until_it_fits_whole` and `a_busy_write_is_sent_again` (`Err(Protocol)`) failed.

After: `cargo test -p kernel -- --test-threads=1` 847 passed; `cargo test -p usrlib` 100 + 3 passed; `m8-gate` PASS; `ipc_bugs` 12, `pipes`, `shell_background`, `ctrl_c` pass on x86_64 and x86_32; the B4 case passed three more times on x86_64 and once on x86_32 (`main 500 worker 500 bytes 25780`).

No host test reaches `close_end`: it calls `Syscall` directly.

Decisions taken: the existing test `write_beyond_the_room_…` still passes (its second write fits), so it stays; the whole-or-parked test is new. `close_end` and `KernelTransport::wait` share one `pause` function.

### M8 benchmark: `bench pipe_path`

1 MiB, elapsed ms, median of 5 runs (values), x86 QEMU on one host. Both trees have the 1024-byte ring.

| shape | before (`92001a8`) | M8 (`7a1357b`) |
|---|---|---|
| x86_64 inline | 1010 (820, 1390, 740, 1010, 1060) | 570 (820, 560, 570, 550, 760) |
| x86_64 bulk | 130 (120, 280, 130, 140, 130) | 100 (170, 100, 100, 90, 100) |
| x86_32 inline | 710 (710, 700, 740, 700, 950) | 700 (700, 710, 700, 690, 820) |
| x86_32 bulk | 100 (100, 100, 100, 110, 150) | 110 (110, 110, 100, 130, 110) |

WARNING: threshold exceeded: x86_32 bulk 100 to 110 ms (+10%), one tick of the 10 ms clock. The stop line (2x) is not near.

### M9: the piped-write benchmark has a reader

The strict assertion (`500 2000 13390`) failed with `| wc -l` (`wc cannot read -l: Vfs(InvalidPath)`) and passes with `| wc`.

The earlier `b3-bench` table is void: `wc` never read the pipe, so it timed writes with no reader.

`b3_bench_completes_its_piped_lines`, ms, 5 runs. Baseline: `5bf6613` with the probe of `a8ae33c`, `| wc` and a 1024-byte ring. Head: `7a1357b` plus the M9 command.

| arch | baseline | head | change of median |
|---|---|---|---|
| x86_64 | 70, 70, 60, 70, 70 | 60, 70, 70, 90, 80 | 70 to 70 |
| x86_32 | 60, 60, 70, 110, 70 | 90, 90, 80, 80, 80 | 70 to 80 (+14%) |

WARNING: threshold exceeded: x86_32 `b3-bench` +14% (one tick of the 10 ms clock), below the 2x stop line.

### V after M8 and M9

- `m8m9-verify` FAIL exit=101 head=2d23850 seconds=696: x86_64 and x86_32 passed; the riscv64 integration phase could not spawn `qemu-system-riscv64`, which the session container did not have.
- `m8m9-verify2` PASS exit=0 head=2d23850 seconds=729, after installing it: gate, build, integration on x86_64, x86_32 and riscv64, and boot-test. `ipc_bugs` 12 passed on each arch; the riscv64 `rom_release` pin held.
- The commit that records these lines is docs-only; the verdict covers its code.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M1 | commit rejected twice: three new files lacked the final newline; the gate caught it both times | TASK | two commit attempts
M3 | write tool dropped the final newline again; check-style caught it at the gate | ENV-TRAP | one failed gate run
M4 | the plan's probe sequence (sleep 200 ms after request_status) did not reproduce A2; the park-first order does, 3/3 | PLAN-DEFECT | two probe builds and six QEMU runs
M5 | tcpd reads the IP config only at its bind-time Status reply; the tcp_slirp bring-up order made the first probe run answer NotConfigured and burned 240 s of retry budget per case | ENV-TRAP | one 258 s suite run and a stash/rebuild cycle to re-confirm the pre-fix failure
M6 | the plan's guessed B1 mechanism (write never returns) was wrong; the Data reply lands on the write's future and fails with Protocol, though the gate's observable held | PLAN-DEFECT | one 125 s pre-fix suite run and the trace through the mailbox waiter order
M7 | the first benchmark cut (3 runs per tree) landed exactly on the 2x stop line on x86_64 (30 to 60 ms); five more runs per tree were needed to settle the medians at 1.7x | TASK | ten extra VM runs and two rebuilds
V | the a3 harness race (needle a strict prefix of the asserted line) surfaced only in the full verify; every milestone run had missed it | UNGUARDED | one failed 711 s verify run and a rebuild cycle
V | the riscv64 phase of verify caught a stale free pin the plan never priced in: adding ipcprobe to the diskless roster moves free RAM by 265 KiB | MISSING-FACT | one failed 677 s verify, a base-worktree attribution build and a re-pin cycle
R2 | the session worktree reset mid-analysis and the uncommitted reading notes vanished; the four findings had to be re-fetched and the code re-read before the first edit | ENV-TRAP | one full re-analysis pass
R2 | the b1-2w assertion needle counted 9 bytes for "echo: one\n" (10), so the post-fix run failed on the needle while the fix itself worked | TASK | one extra 8 s QEMU run and a needle fix
V2 | the session container had no qemu-system-riscv64, found only in the riscv64 phase of verify | ENV-TRAP | one 696 s verify run
