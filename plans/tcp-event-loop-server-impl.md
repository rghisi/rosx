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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | by-hand-env found missing x86_64 kernel and x86 chain artifacts; built both x86 images before integration | ENV-TRAP | 2 builds
M0 | cargo fmt --all -- --check reported pre-existing workspace formatting differences and is not a repo gate | ENV-TRAP | 0 rounds; no files changed
M1 | cargo check -p tcpd on the host cannot build the no_std daemon bin because usrlib::args is runtime-gated and no allocator or panic handler is present; used the host library tests instead | ENV-TRAP | 1 host-test substitution
M1 | final review found that next_deadline omitted the idle reap deadline; added the deadline and a detached FinWait2 regression test, then reran the gate and both TCP suites | UNGUARDED | 1 code fix and 2 architecture reruns
