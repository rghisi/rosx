# TCP event-loop server — implementation evidence log

Parent document: `plans/tcp-event-loop-server.md`. Base: `main@d37bf19`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M0 design review: the change is confined to host tests in `apps/tcpd/src/{server,core}.rs`; L4 ownership stays in `tcpd`, every clock input remains explicit `now_ms`, and no wire, `system`, kernel, dependency, `unsafe`, or 486-floor change is made. `Server` keeps its 2 KiB stack pin and the existing connection release paths are untouched.
- M0 design review: the existing `a_pending_request_blocks_the_same_kind_on_another_connection` pin covers a second `Recv` answering `Busy`, and the `bad`/`busy` helpers plus `a_foreign_connection_answers_bad_connection` pin `Err.conn == 0`; `a_resent_accept_is_swallowed_and_the_next_connection_waits_for_a_real_one` covers the swallowed `Accept`. The new tests cover simultaneous pending `send`/`recv` and detached `FinWait2` attendance. No architecture-document claim becomes false, so no doc edit belongs in M0.
- M0 design review (checklist sections 1–2): no module, dependency, production signature or release route changes. The tests use the existing `Server`/`Core` and `ConnId` types; the close pin exercises the existing `complete` path, and the `FinWait2` pin leaves `abort_slot` and generation-based release routing untouched.
- M0 review questions: (1) document claims still match the code because M0 only pins current behaviour; (2) no lower-layer type or trait is named by a new production API; (3) no release path is added or rerouted; (4) no production create/release loop or cost is added; (5) nothing is added to `system` or `protocol/*`; (6) no existing number changes, and the 300 s, 32-connection and 2 KiB pins remain; (7) x86_32 has no production footprint or instruction change, and its three TCP integration cases pass.
- M1 design review (checklist sections 1–2 and 7): `OwnerState` holds per-connection `send`/`recv` vectors, and `Core::set_attended` takes a `ConnId` with a generation check so detached `FinWait2` slots can be attended without reviving stale ids. `next_deadline` includes the 300 s idle deadline only for an unattended connection that is not in `TimeWait`, matching the `tick` reap condition and scheduling the daemon's timer. No module, dependency, new lower-layer trait, wire format, `system`/`protocol/*` item, `unsafe`, or 486-floor change is introduced; the existing owner-scoped `connect`/`accept`, listener routes and generation-checked release paths remain. The M1 document edits update the network invariant, the reap decision, and the now-stale serial-server todo; the FinWait2 todo is removed as planned. The remaining client/API barrier stays in the serial-server todo for M3.
- M1 cost and ownership: each owner has at most one pending send and one pending receive per live connection, with at most 32 live connections; lookups and removals are linear in that bound, and no connection ring buffer or release path is added. Attendance changes only the addressed slot and cannot revive a stale generation.
- M1 review questions: (1) `network-and-ip.md`, the reap decision and the serial-server todo now match the code, and the FinWait2 todo is deleted; (2) no lower-layer type or trait is named by a new production API; (3) the existing generation-checked `abort_slot` and slot-release routes remain authoritative, and attendance uses the same id validation; (4) the pending-state bound and linear lookup cost are recorded above, with no new create/release loop or ring-buffer allocation; (5) nothing is added to `system` or `protocol/*`; (6) the 300 s, 32-connection, 2 KiB server and existing wire sizes are unchanged, and the server-size host test passes; (7) x86_32 builds the same code with the 486 ISA gate and all three TCP integration cases passing; no separate performance claim is made in M1.
- M2 design review (checklist sections 1, 2, 5 and 7): `EventState` is pure and names no `Channel`; `event_client.rs` is the thin adapter, using the same concrete `Channel` pattern as the existing blocking client so the state machine is testable without the lower layer. The plan explicitly approves the `protocol/tcp` client behavior change; no frame layout, wire tag, `system`, kernel, dependency, `unsafe`, or 486-floor change is made. `Channel::release` is the owner-side counterpart for a token parked by `send_holding`; it removes the token from the held FIFO after a successful release or an already-consumed `NotFound` (the peer's `read_data` drop releases the kernel object), and the event driver releases each completed send id on `Sent`, `Closed`, and `Err`, as well as on listener drop.
- M2 choices: `wait` returns `Result<Option<Event>, TcpClientError>` so transport and decode failures are not confused with an empty timeout. `Accepted` exposes only `conn`; peer address and port are decoded but not needed by the planned server. The automatic first `Recv` uses 4096 bytes and `recv` is idempotent while that request is pending; a second send on one connection answers `Busy` until its `Written` or `Failed`. Accept renewal reuses the one logical accept request rather than consuming another request slot. A congested dispatch is requeued for a 10 ms retry. Close and abort retire the open-connection slot at `Ack` while late replies remain accounted and their events are dropped; a peer close queues a cleanup `Close`. If a close happens before the automatic receive is pumped, a queued `Accept` is deferred behind `Close` so the close still clears the handed mark.
- M2 cost and ownership: at most 24 open connections and 32 in-flight requests bound the request and connection scans to linear work over those bounds; queued operations add at most one send and one receive per connection. A send keeps its full buffer until `Written`/`Failed` and copies at most one 4096-byte chunk into each outbound request. `Channel::release` walks at most 32 held tokens, and the driver’s completed-id lookup is linear in the same bound. No unbounded create/release loop or new ring buffer is introduced.
- M2 review questions: (1) the existing network, IPC ownership and syscall-edge claims remain true; the new event API is not yet described as a caller in `network-and-ip.md`, which M3 will update; (2) the pure state machine names no lower-layer type, and the thin driver follows the existing `Channel` adapter pattern; (3) `Channel::release` is the only new release route, it uses the transport’s existing checked release operation, and the driver drops every still-held token on listener drop; (4) the bounded costs are recorded above; (5) the maintainer approved the `protocol/tcp` event-client behavior in the plan, and no wire layout or `system` item changed; (6) the plan’s 24-connection and 32-request numbers are implemented and pinned, while M3/M4 measurements remain pending; (7) x86_32 has no kernel or wire change, and the final gate includes its 486 ISA audit; no M2 QEMU suite was run because the event client has no caller yet.
- M3 design review (checklist sections 1, 2, 5, 6 and 7): `evhttpd` depends only on `http-protocol`, `tcp-protocol`, `usrlib` and `vfs-protocol`; `EventState` remains pure and the thin driver keeps the existing `Channel` pattern. `tcpd` remains the L4 authority, and `Core::abort` uses the existing `reset_slot` RST route before the generation-checked slot release. No frame layout, kernel item, third-party dependency, `unsafe`, or 486-floor change is made; the only `system` change is the approved `APP_DIRECTORIES` row and its pinned tests. The plan approves the `protocol/tcp` behavior changes. `Channel::release` treats `DataError::NotFound` as an already-released token because `tcpd`'s `read_data` owns a `DataObject` whose drop releases it; every other release error still propagates. `EventListener` records at most one write-progress timestamp per live connection and clears it on `Written`, `Failed`, `close` and `abort`.
- M3 cost and ownership: the event client retains the 24-open-connection and 32-in-flight-request bounds, with linear scans over those bounds and at most 32 parked outgoing tokens. The progress vector is bounded by live connections (24), and each send owns one chunk token until its reply completes. `evhttpd` retains at most 24 full response bodies in `EventState` and no separate per-connection response copy; its blocking `vfs.read_whole` remains the documented limitation rather than a new non-blocking VFS design.
- M3 review questions: (1) `network-and-ip.md` describes the event client and `evhttpd`, and the serial todo is replaced by the channel-per-connection todo; (2) the new app names only lower-layer protocol/user-library types, while the pure state machine names no channel or transport; (3) `tcpd` retains ownership of connection release, `reset_slot` emits the RST before `abort_slot`, and `Channel::release` is confined to tokens parked by `send_holding`; (4) the bounded costs are recorded above, with no unbounded progress or response loop; (5) the maintainer approved the `protocol/tcp` behavior in the plan, and no wire layout or other `system` item changed; (6) the plan's 24/32 limits, 5 s head and 30 s write deadlines are implemented, while M4 measurements and V remain pending; (7) x86_32 builds the same code, passes the 486 ISA gate, and passes the real guest matrix. The independent reviewer process exited without a report; the direct audit and real QEMU runs are the evidence.
- M4 design review (checklist sections 1, 2, 5, 6 and 7; `boot-media-and-harness.md`): the load harness remains host-side test code and names no production lower-layer type. `ROSX_LOAD_SERVER` selects only the planned `httpd`/`evhttpd` command, with `httpd` unchanged as the default; the existing guest session, console seams, request timeouts and measurement defaults stay intact. The new mixed case owns its file-loop worker, joins it before reading the console, and records its completion rate as well as p50/p99; every `ab` cell, including the stall case, uses the diagnostic scanner that counts only `tcpd` lines containing both `segment to ` and ` not sent:` plus lines containing `Congested`. No wire, kernel, `system`, dependency, `unsafe` or 486-floor change is made. A measurement is valid only for its commit, so the harness was committed and the full comparison ran from clean commit `13250949df1cf872922505f6b89889f0b4da3d92` for both servers; the earlier dirty-tree smoke and discarded diagnostic runs are not final comparison evidence.
- M4 review questions: (1) the existing load-test documentation remains accurate because the default server and cases are unchanged; (2) no new production module or dependency arrow is introduced; (3) the worker has one stop flag and is joined before session teardown, with no release path added; (4) each mixed run has one host file-loop client and one `ab` client, with samples bounded by completed requests during the run; (5) nothing is added to `system` or `protocol/*`; (6) all final figures name the harness commit and the results commit updates the plan and PR in the same series; (7) M4 is x86_64-only as the plan specifies, and no x86_32 performance claim is made.

## Milestones

### M0 — pin the behaviour

Edits, all in host test modules; no production code changes:

- New `close_with_send_and_recv_pending_answers_one_closed` in `apps/tcpd/src/server.rs`: both requests are pending on one connection, and `close` returns one `Ack` plus one `Closed`, not one reply per request. The existing second-`Recv`/`Busy`, zero-`conn` error, and swallowed-`Accept` pins remain in `a_pending_request_blocks_the_same_kind_on_another_connection`, `a_foreign_connection_answers_bad_connection`, and `a_resent_accept_is_swallowed_and_the_next_connection_waits_for_a_real_one`.
- New `a_detached_fin_wait_two_survives_the_idle_reap_while_attended` in `apps/tcpd/src/core.rs`: after the peer ACKs our FIN, the detached slot is in `FinWait2`; it survives the 300 s idle deadline while attended, then is reaped at the next 300 s deadline after attendance ends.

Build setup for the integration runs: `cargo xtask build x86_64` and `cargo xtask build x86_32` completed and staged the kernels, chain binaries and unified boot disks.

Gate, on head `3132d9e525e6` with these edits uncommitted (so the suite verdicts carry `DIRTY-TREE`):

- `cargo test -p tcpd`: 100 passed, 0 failed. This proves the new pins pass against the unchanged state machine.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check-final cargo xtask check`: PASS, exit=0, head `3132d9e525e6`, 39 s. This proves style, architecture, mode, ISA and workspace unit-test checks still pass on the final edited tree.
- `env ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx/release/rosx bash .claude/skills/xtask-verify/scripts/suite.sh m0-tcp-x86_64 cargo test -p tests-integration --test tcp_slirp --test tcp_listen --test tcp_http -- --test-threads=1`: PASS, exit=0, head `3132d9e525e6`, 162 s; `tcp_http`, `tcp_listen` and `tcp_slirp` each ran one test and passed.
- The same command with `ROSX_ARCH=x86_32` and `ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx-i486/release/rosx-x86_32` (suite `m0-tcp-x86_32`): PASS, exit=0, head `3132d9e525e6`, 160 s; all three cases ran and passed.

What it proves: every M0 behaviour is pinned by a host test, and the existing guest TCP behaviour is unchanged on both required x86 architectures. No integration case was skipped.

M0 commit: `4aff559e29498ff48fe0368e209e231202596ba8` (pushed to `plan-tcp-event-loop-server`).

### M1 — per-connection state in `tcpd`

Edits:

- `apps/tcpd/src/server.rs`: `OwnerState` now stores pending sends and receives per connection; `Busy` is limited to the same connection and request kind, connection-specific `Err` replies carry the connection id, and `complete_for_owner` emits one `Closed` for each pending request while preserving requests on other connections. Owner-scoped `connect`, `accept` and the handed mark remain unchanged.
- `apps/tcpd/src/core.rs`: attendance is changed for one generation-checked `ConnId`, including a detached `FinWait2` slot. `next_deadline` now schedules the idle reap for an unattended non-`TimeWait` connection, so the 300 s reap is driven by the daemon rather than only by a manual tick.
- Host tests: eight connections can each have a pending `Recv` and receive data in reverse order; a close with pending send and receive draws two `Closed` replies; `fail_owner` clears requests on every connection; one pending receive does not attend another connection. The M0 second-connection `Busy` and zero-connection-error pins flip, while the swallowed resent `Accept` pin remains. The new `an_unattended_detached_fin_wait_two_has_the_idle_deadline` test checks both the scheduled deadline and the timeout reply.
- Documentation: updated `docs/architecture/network-and-ip.md`, `docs/decisions/tcpd-reaps-unattended-connections.md` and the remaining serial-server todo; deleted `docs/todo/tcpd-fin-wait-2-has-no-timer.md` as planned.

Final build setup: `cargo xtask build x86_64` and `cargo xtask build x86_32` completed and staged the kernels, chain binaries, ROMs and unified boot disks after the final code edit.

Gate, on head `06ef64e1c39ac587d40649214beea6cc1a3003f6` with these edits uncommitted (so the suite verdicts carry `DIRTY-TREE`):

- `cargo test -p tcpd`: 103 passed, 0 failed; the server-size test is included.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check-precommit cargo xtask check`: PASS, exit=0, head `06ef64e1c39a`, 39 s. This proves style, architecture, mode, ISA and workspace unit-test checks on the final edited tree, including the evidence-log edits.
- `env ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx/release/rosx bash .claude/skills/xtask-verify/scripts/suite.sh m1-tcp-x86_64-final cargo test -p tests-integration --test tcp_slirp --test tcp_listen --test tcp_http -- --test-threads=1`: PASS, exit=0, head `06ef64e1c39a`, 159 s; `tcp_http`, `tcp_listen` and `tcp_slirp` each ran one test and passed.
- The same command with `ROSX_ARCH=x86_32` and `ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx-i486/release/rosx-x86_32` (suite `m1-tcp-x86_32-final`): PASS, exit=0, head `06ef64e1c39a`, 159 s; all three cases ran and passed.

What it proves: the per-connection request, reply, error-id and attendance behavior is pinned on the host, the detached `FinWait2` idle deadline is scheduled and reaped, and the required guest TCP behavior passes on both x86 architectures. No integration case was skipped. The full `cargo xtask verify` merge evidence remains for V; M2–M4 were not run.

M1 commit: `278de0c74d5f2ca443d846f3d3f4eed9ecd81b04` (pushed to `plan-tcp-event-loop-server`).

### M2 — the event client

Edits:

- Added `protocol/tcp/src/event.rs`: a pure, host-tested state machine with request ids, queued/sending/in-flight accounting, the 32-request and 24-connection limits, automatic first receive and next accept ordering, partial-send chunking, close/abort retirement, late-reply dropping, congested retry and coalesced 10 s accept renewal.
- Added `protocol/tcp/src/event_client.rs`: `EventListener::bind`, `wait`, `recv`, `send`, `close` and `abort`, with frame encoding, data-object reading and outgoing payload/token ownership in the thin `Channel` adapter. `Event` is re-exported from this module.
- Added `Channel::release` and its host regression test in `usrlib/src/ipc/channel.rs`; completed sends release their parked token instead of waiting for cap eviction, and listener drop releases every remaining token.
- Host tests cover accept order (including close before the first pump), the 32-request limit, the 24-connection cap and restart, partial `Sent`, one `Closed` per pending request, peer failure, data/EOF, connection errors, congested retry and accept renewal.

Gate on head `9fcf4fe813ad` with these edits staged or unstaged (the suite verdict is `DIRTY-TREE`):

- `cargo test -p tcp-protocol`: 35 passed, 0 failed.
- `cargo test -p usrlib ipc::channel::tests -- --test-threads=1`: 10 passed, 0 failed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check-tracked cargo xtask check`: PASS, exit=0, head `9fcf4fe813ad`, 43 s. The new files were staged before this run, so check-style surveyed them.

What it proves: the pure event state machine and parked-token release behavior pass on the host, and the repository gate passes with the new files tracked. M2 has no production caller yet; M3 integration and the full V merge evidence remain pending. M2 is committed locally and will be pushed with M3 as the plan requires.

M2 commit: `fbd2c22d3ae490721c37bbbbc74ea871719e79ec` (pushed with M3).

### M3 — `evhttpd`

Edits:

- Added `apps/evhttpd` and registered it in the workspace, `USER_APPS`, `APP_DIRECTORIES`, the pinned boot-disk tests, `xtask/arch-rules.txt` and the design-review subsystem map. The app implements the `httpd` routes through `http-protocol`, one event-loop task, per-connection five-second head deadlines and 30-second write-progress deadlines, and the required help spec.
- `EventListener` now records write progress, wakes the app after each processed `Sent` so partial progress can extend the deadline, and clears progress on terminal events and explicit close/abort. `EventState::on_sent` validates `accepted` against the current chunk rather than the remaining whole buffer.
- `Channel::release` accepts an already-consumed token (`DataError::NotFound`) and removes it from the held FIFO; a host regression pins that ownership case. `tcpd`'s `read_data` drop releases the outgoing object before `Sent`, so a second kernel release is not an error for this driver.
- `Core::abort` now uses the existing `reset_slot` path, so an aborted established connection emits a RST before its slot is released. A host regression pins the RST and generation-checked release; the silent-head guest deadline exposed the missing reset.
- Added the `tcp_http` case for `/`, `/file`, 404, a held silent connection during another GET, eight concurrent file downloads and the five-second silent-head close. Updated `network-and-ip.md`, deleted `docs/todo/tcpd-serve-connections-concurrently.md`, and added `docs/todo/tcp-channel-per-connection.md`.

Final build setup: `cargo xtask build x86_64`, `cargo xtask build x86_64-mmu` and `cargo xtask build x86_32` completed after the final code edit and staged the kernels, chain binaries, ROMs and unified boot disks.

Gate on head `fbd2c22d3ae490721c37bbbbc74ea871719e79ec` with these edits uncommitted (so the suite verdicts carry `DIRTY-TREE`):

- `cargo test -p tcp-protocol`: 36 passed, 0 failed.
- `cargo test -p usrlib ipc::channel::tests -- --test-threads=1`: 11 passed, 0 failed.
- `cargo test -p tcpd -- --test-threads=1`: 104 passed, 0 failed, including the abort-RST regression and the server-size test.
- `cargo test -p system`: 138 passed, 0 failed, including the 54-app registration pins.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-check-final cargo xtask check`: PASS, exit=0, head `fbd2c22d3ae4`, 46 s. This proves style, architecture, mode, help, ISA and workspace unit-test checks on the final edited tree.
- `env ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx/release/rosx bash .claude/skills/xtask-verify/scripts/suite.sh m3-integration-x86_64-final2 cargo test -p tests-integration --test tcp_http --test rom_release --test boot_and_exit_status -- --test-threads=1`: PASS, exit=0, head `fbd2c22d3ae4`, 166 s; `tcp_http` ran 2 tests and passed, `rom_release` 1 and `boot_and_exit_status` 1.
- The same command with `ROSX_ARCH=x86_64-mmu` and `ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx-mmu/release/rosx-x86_64-mmu` (suite `m3-integration-x86_64-mmu-final2`): PASS, exit=0, head `fbd2c22d3ae4`, 166 s; the same 2 + 1 + 1 tests passed.
- The same command with `ROSX_ARCH=x86_32` and `ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx-i486/release/rosx-x86_32` (suite `m3-integration-x86_32-final2`): PASS, exit=0, head `fbd2c22d3ae4`, 166 s; the same 2 + 1 + 1 tests passed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh m3-boot-test-final2 cargo xtask boot-test`: PASS, exit=0, head `fbd2c22d3ae4`, 29 s; 26 checkpoints, 0 failures, 0 skipped.

What it proves: the real guest HTTP routes, concurrent downloads and silent-head deadline pass on x86_64, x86_64-mmu and x86_32; the ROM and boot integration targets pass on all three, and the standalone boot-test matrix passes. The 30-second write deadline is implemented with progress wakeups and bounded progress tracking, but no direct host test or separate stalled-write guest measurement is claimed. These are pre-commit `DIRTY-TREE` verdicts, not V merge evidence; M4 and the final `cargo xtask verify` remain pending.

M3 commit: `ef6f1b6a7596f02b152729baebd46dcf303e5823` (pushed to `plan-tcp-event-loop-server`).

### M4 — compare

Edits:

- Extended `tests-integration/tests/tcp_load.rs` with `ROSX_LOAD_SERVER=httpd|evhttpd` (default `httpd`), precise `segment ... not sent` and `Congested` scans for every `ab` cell including stall, and the planned mixed `/` + `/file` case with file-loop completion rate and p50/p99.
- Added `plans/tcp-event-loop-server-results.md` with the complete median/spread, failure, latency, memory, content and diagnostic record. Updated the plan status through M4; V remains pending.
- Harness commits: `1e45da8afb6f1c4ad78761ce098caa379d7b28cc`, `70544da0677f0ce5bbb6e4a7b8bed6dff83f094b`, and measurement commit `13250949df1cf872922505f6b89889f0b4da3d92`. Both server measurements used the last commit; only `ROSX_LOAD_SERVER` differed.
- M4 results review: the plan, implementation log and results document now agree on the measurement commit, commands, architecture, host and acceleration. The M4 series changes documentation and the load harness only, and this results commit changes documentation only; it adds no lower-layer type, release route, `system`/`protocol/*` item, dependency, `unsafe` or x86_32 footprint. The benchmark loops are bounded by the three explicit runs and the existing request counts. The PR description will carry the same values and warnings; M4 makes no x86_32 performance claim, and V supplies the architecture-wide merge evidence.

Gate and build:

- `cargo test -p tests-integration --test tcp_load --no-run`: exit=0 after the final harness edit.
- `cargo xtask build x86_64`: exit=0 before the series; it staged the kernel, ROM, chain binaries and unified boot disk.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m4-complete-harness-check cargo xtask check`: PASS, exit=0, head `70544da0677f`, 40 s, dirty tree. The commit hook also ran the full gate for each harness commit, including `13250949`.
- The six benchmark suites below are clean-tree verdicts on head `13250949df1cf872922505f6b89889f0b4da3d92`; each ran all seven `tcp_load` cases with 7 passed and 0 failed.

| Suite | Exit | Seconds |
|---|---:|---:|
| `m4-final-httpd-r1` | 0 | 703 |
| `m4-final-httpd-r2` | 0 | 701 |
| `m4-final-httpd-r3` | 0 | 730 |
| `m4-final-evhttpd-r1` | 0 | 635 |
| `m4-final-evhttpd-r2` | 0 | 639 |
| `m4-final-evhttpd-r3` | 0 | 638 |

The exact command, host CPU, explicit TCG/no-icount context and all run details are in `plans/tcp-event-loop-server-results.md`. Benchmark values below are median `[minimum–maximum]` over three runs; `Δ` is evhttpd versus the `httpd` baseline on the same commit. The results document also contains every matrix p50/p99 and failure/elapsed spread.

| Case | httpd req/s | evhttpd req/s | Δ |
|---|---:|---:|---:|
| limit `/` `-c 1` | 13.64 [13.43–13.86] | 32.10 [31.88–32.13] | +135.3% |
| limit `/file` `-c 1` | 6.09 [6.03–6.18] | 7.45 [7.42–7.46] | +22.3% |
| limit `/` `-c 8` | 139.45 [110.39–143.30] | 189.27 [125.98–190.42] | +35.7% |
| limit `/file` `-c 8` | 7.90 [7.69–7.94] | 4.93 [4.71–6.87] | -37.6% |
| matrix `-c 1` `/` | 13.93 [13.90–13.99] | 33.66 [32.90–33.76] | +141.6% |
| matrix `-c 1` `/file` | 6.13 [6.04–6.17] | 7.50 [7.44–7.59] | +22.3% |
| matrix `-c 4` `/` | 55.11 [48.85–98.60] | 113.79 [106.38–126.40] | +106.5% |
| matrix `-c 4` `/file` | 7.95 [7.83–8.01] | 5.10 [4.04–5.58] | -35.8% |
| matrix `-c 8` `/` | 174.97 [109.23–187.65] | 197.39 [191.02–198.52] | +12.8% |
| matrix `-c 8` `/file` | 7.72 [7.68–7.80] | 5.19 [5.03–7.39] | -32.8% |
| matrix `-c 16` `/` | 10.64 [6.17–10.82] | 10.33 [10.12–10.80] | -2.9% |
| matrix `-c 16` `/file` | 5.91 [5.71–6.86] | 5.38 [5.14–5.95] | -9.0% |
| matrix `-c 32` `/` | 3.28 [3.02–3.31] | 10.33 [10.28–10.34] | +214.9% |
| matrix `-c 32` `/file` | 3.21 [3.21–3.23] | 5.34 [5.20–6.22] | +66.4% |
| matrix `-c 64` `/` | 1.95 [1.46–2.01] | 2.14 [2.13–2.14] | +9.7% |
| matrix `-c 64` `/file` | 1.45 [1.17–1.46] | 1.82 [1.51–1.88] | +25.5% |
| stall K=1 | 14.54 [14.20–14.80] | 33.44 [32.68–35.32] | +130.0% |
| stall K=4 | 8.10 [8.09–8.14] | 34.88 [34.71–36.22] | +330.6% |
| stall K=16 | 1.57 [1.35–1.57] | 35.07 [35.02–36.06] | +2133.8% |
| mixed root `ab` | 7.38 [7.27–7.38] | 20.38 [20.27–21.79] | +176.2% |
| mixed file-loop | 7.39 [7.11–7.40] | 6.42 [6.39–6.44] | -13.1% |

Additional mixed and other measurements: file-loop p50 `126.4 [125.3–130.5]` ms versus `144.8 [143.3–145.3]` ms (`+14.6%`); p99 `254.8 [253.1–260.0]` ms versus `282.0 [274.7–282.5]` ms (`+10.7%`); completed file loops `41 [40–41]` versus `13 [12–13]`, with zero failures in both. Half-close elapsed was `2.08 [2.07–2.17]` s versus `0.51 [0.51–0.58]` s (`-75.2%`), with 40/40 answered and zero timeouts/failures in both. Memory delta was `72 [72–72]` KiB versus `48 [48–48]` KiB (`-33.3%`). Both `/file` bodies were 70048 bytes and identical to the host `cat` ELF in 3/3 runs.

Warnings:

WARNING: threshold exceeded: limit / -c 1, x86_64, +135.3% (limit 5%)
WARNING: threshold exceeded: limit /file -c 1, x86_64, +22.3% (limit 5%)
WARNING: threshold exceeded: limit / -c 8, x86_64, +35.7% (limit 5%)
WARNING: threshold exceeded: limit /file -c 8, x86_64, -37.6% (limit 5%)
WARNING: threshold exceeded: matrix -c 1 /, x86_64, +141.6% (limit 5%)
WARNING: threshold exceeded: matrix -c 1 /file, x86_64, +22.3% (limit 5%)
WARNING: threshold exceeded: matrix -c 4 /, x86_64, +106.5% (limit 5%)
WARNING: threshold exceeded: matrix -c 4 /file, x86_64, -35.8% (limit 5%)
WARNING: threshold exceeded: matrix -c 8 /, x86_64, +12.8% (limit 5%)
WARNING: threshold exceeded: matrix -c 8 /file, x86_64, -32.8% (limit 5%)
WARNING: threshold exceeded: matrix -c 16 /file, x86_64, -9.0% (limit 5%)
WARNING: threshold exceeded: matrix -c 32 /, x86_64, +214.9% (limit 5%)
WARNING: threshold exceeded: matrix -c 32 /file, x86_64, +66.4% (limit 5%)
WARNING: threshold exceeded: matrix -c 64 /, x86_64, +9.7% (limit 5%)
WARNING: threshold exceeded: matrix -c 64 /file, x86_64, +25.5% (limit 5%)
WARNING: threshold exceeded: stall K=1, x86_64, +130.0% (limit 5%)
WARNING: threshold exceeded: stall K=4, x86_64, +330.6% (limit 5%)
WARNING: threshold exceeded: stall K=16, x86_64, +2133.8% (limit 5%)
WARNING: threshold exceeded: mixed root req/s, x86_64, +176.2% (limit 5%)
WARNING: threshold exceeded: mixed file-loop req/s, x86_64, -13.1% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p50 ms, x86_64, +14.6% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p99 ms, x86_64, +10.7% (limit 5%)
WARNING: threshold exceeded: client-closes-first elapsed, x86_64, -75.2% (limit 5%)
WARNING: threshold exceeded: memory delta, x86_64, -33.3% (limit 5%)

Every `ab` cell was scanned: 60 cells per server across the three runs, with zero `segment ... not sent` and zero `Congested` lines and no missing scan. The silent-stall case does not meet the non-blocking-VFS trigger by itself; the mixed file-load case does meet the performance-stall trigger through its lower file-loop rate and higher p50/p99, without a correctness failure. High-concurrency failure causes remain unverified.

What it proves: both servers were measured on one clean commit and one host with three complete runs each. The results document records the comparison and its limitations; it is not a pass/fail threshold or V merge evidence.

M4 results commit: `1b5b998868d0d6ba74e651aff8d7c64d62bee07d` (pushed to `plan-tcp-event-loop-server`).

## Review fixes — PR #263 comments

- Required retry ordering: `EventState::dispatch` now refuses to dispatch while the front queued request is waiting for its retry, before considering accept renewal or later queue entries. The new `a_delayed_retry_blocks_later_accepts` host test covers a congested first `Recv` followed by an `Accept`.
- Required write-progress evidence: removed the PR-body claim that host tests cover write-progress handling. The review explicitly allowed removing that claim; no direct host test or separate stalled-write guest measurement is claimed.
- Required silent-connection coverage: `evhttpd_serves_concurrently_and_expires_a_silent_head` now measures the GET made while a silent connection is held and asserts completion in under 1 second. The serial `httpd` has a 2000 ms head-read timeout, so this distinguishes the event loop from the serial delay; the assertion is also well below the 5000 ms event-head deadline.
- Terminal events: `ConnectionState::failed` makes the first reported failure terminal for event notification, while later replies still complete cleanup without another `Failed`. The new `a_reset_reports_one_failure_and_drops_later_replies` test covers two `Closed` replies followed by the cleanup `Err(BadConnection)`.
- Error visibility: `evhttpd` prints `evhttpd event wait failed: ...` for a `wait` error and `evhttpd accept failed: ...` for `Failed { conn: 0 }` before ending the loop.
- Response ownership: removed `Connection::response`; the local response is passed directly to `listener.send`, leaving the full response owned by `EventState` rather than retained twice. The plan and cost note now state the single retained-buffer bound.
- Review design questions: the network document now records one terminal failure per connection; no lower-layer type, wire layout, kernel item, dependency, `unsafe`, or 486-floor change is introduced. The existing request/connection bounds still bound the scans, and the response buffer remains bounded by the 24 live connections. The x86_32 guest case passes; no new performance claim is made.

Review-fix gates on head `0adff7000e80f7bc63c26ad78d56216da4f2f752` with these edits uncommitted (dirty tree):

- `cargo test -p tcp-protocol`: 38 passed, 0 failed, including both new event regressions.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet review-fix-check-pre cargo xtask check`: PASS, exit=0, 47 s.
- `cargo xtask build x86_64`, `cargo xtask build x86_64-mmu`, and `cargo xtask build x86_32`: all exit=0 after the final code edit.
- `env ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx/release/rosx bash .claude/skills/xtask-verify/scripts/suite.sh review-fix-tcp-http-x86_64 cargo test -p tests-integration --test tcp_http -- --test-threads=1`: PASS, exit=0, 136 s; 2 tests passed.
- The same command with `ROSX_ARCH=x86_64-mmu` and `ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx-mmu/release/rosx-x86_64-mmu` (`review-fix-tcp-http-x86_64-mmu`): PASS, exit=0, 136 s; 2 tests passed.
- The same command with `ROSX_ARCH=x86_32` and `ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx-i486/release/rosx-x86_32` (`review-fix-tcp-http-x86_32`): PASS, exit=0, 137 s; 2 tests passed.

## V — merge evidence

- Review-fix commit: `bb987766fcac0cfc5c362bb0b2a2fca5923c842c` (pushed to `plan-tcp-event-loop-server`).
- `bash .claude/skills/xtask-verify/scripts/suite.sh verify-review-fixes cargo xtask verify`: **PASS**, exit=0, head `bb987766fcac0cfc5c362bb0b2a2fca5923c842c`, 2025 s, clean tree. The log `target/suite-logs/verify-review-fixes.log` ends with `verify: gate, build, integration on every arch, and boot-test all green`: x86_64, x86_64-mmu, x86_32, riscv64, riscv32 and psx all ran, and boot-test reported 26 checkpoints, 0 failures and 0 skipped. The earlier `verify-final` verdict on `1b5b9988` is superseded; the following commit records this verdict and touches `plans/` only.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | by-hand-env found missing x86_64 kernel and x86 chain artifacts; built both x86 images before integration | ENV-TRAP | 2 builds
M0 | cargo fmt --all -- --check reported pre-existing workspace formatting differences and is not a repo gate | ENV-TRAP | 0 rounds; no files changed
M1 | cargo check -p tcpd on the host cannot build the no_std daemon bin because usrlib::args is runtime-gated and no allocator or panic handler is present; used the host library tests instead | ENV-TRAP | 1 host-test substitution
M1 | final review found that next_deadline omitted the idle reap deadline; added the deadline and a detached FinWait2 regression test, then reran the gate and both TCP suites | UNGUARDED | 1 code fix and 2 architecture reruns
M2 | initial event tests left Accepted events queued and misordered the next Accept in the fixture | UNGUARDED | 2 test-fix rounds
M2 | close handling completed both pending requests for one Closed reply; changed it to one request per reply and added the two-reply regression | UNGUARDED | 1 code fix and host rerun
M2 | the first check-style gate ran before the new files were staged and could not survey them; staged the files and reran the gate | ENV-TRAP | 1 staged gate rerun
M3 | the first guest run failed with Data(NotFound) because tcpd had already released an outgoing object through read_data; made Channel::release idempotent for that case and added a host regression | UNGUARDED | 5 guest diagnostic runs and 1 host test
M3 | the silent-head abort was acknowledged but emitted no RST; routed Core::abort through reset_slot and added a host regression | UNGUARDED | 4 guest diagnostic runs and the final architecture matrix
M3 | partial Sent could leave the app inside wait without refreshing its write deadline; added progress wakeups and terminal/close cleanup, then reran the host gate and all three architecture matrices | UNGUARDED | 1 review fix and 4 final gate runs
M3 | the independent reviewer exited prematurely on two attempts; completed the lifecycle audit directly and used the real guest tests as evidence | ENV-TRAP | 2 review attempts
M4 | the first mixed-case compile lacked the std::thread import; added it and reran the no-run compile | UNGUARDED | 1 compile fix
M4 | the first full series started with uncommitted harness edits; stopped it because the plan requires both servers on one committed tree | UNGUARDED | 1 discarded diagnostic run
M4 | the first clean series exposed that the diagnostic counter also matched non-segment not-sent lines; narrowed it to tcpd segment output and stopped that run | UNGUARDED | 1 discarded clean diagnostic run and 1 counter fix
M4 | the first complete log showed that the stall case lacked the required console scan; added per-cell segment and Congested counts there and restarted the clean series | UNGUARDED | 1 discarded series and 1 stall-scan fix
M3 | the new reset regression initially expected Accept before the cleanup Close; corrected the fixture to dispatch the actual Close and reran all 38 TCP tests | UNGUARDED | 1 test-fixture fix
