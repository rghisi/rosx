# TCP listen and accept — implementation evidence log

Parent document: `plans/tcp-listen-and-accept.md`. Base: `main@b6f42f3`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M0: the plan's one **Unverified:** claim (which bit of `ConnId` is free for a listener id) is explicitly assigned to M2 by the plan, which settles it from `ConnId::from_parts` and pins it with a test; M0's work does not touch it, so M0 settles nothing and changes no claim.
- M0 design review: `docs-for.sh` lists only `docs/architecture/network-and-ip.md`; none of its invariants change — the change is two host tests, and `apps/tcpd/src/core.rs`'s tests must keep the three pinned answers true (bare SYN to an unknown four-tuple → `RST|ACK` sequence 0; SYN-ACK to an unknown four-tuple → `RST` echoing its acknowledgement; repeated SYN-ACK to an established connection → ignored). No stop-and-ask path fires.

- M1 design review: `docs-for.sh` lists `docs/architecture/network-and-ip.md`, checklist sections 1 and 2. §1: no new lower-layer type is named — the change stays inside `apps/tcpd` and every clock reading still enters as `now_ms`, so frame transcripts stay provable on the host. §2: the listener create path (`listen`) and every release path (`close_listener`, tick expiry, `abort_owner`) route through the one `close_listener`/`reset_slot` route, keyed by the same port and owner predicates; a failed validation (`answer_listen` at a full backlog or with no free slot) logs nothing and keeps the listener — it answers nothing and lets the peer retry. No stop-and-ask path fires; no wire change yet, per the plan.
- M1: simultaneous open stays out of scope (the plan names `docs/todo/tcpd-simultaneous-open.md`): a SYN-ACK to a listened port is not a connection request and keeps drawing today's RST, pinned by `a_syn_ack_to_a_listening_port_still_draws_a_rst`. Only a bare SYN (SYN without ACK) takes the listen path.
- M1: the backlog cap counts `SynReceived` plus queued slots together per listener (the plan's "at most 4 slots per listener are SynReceived or queued"), and is judged when the SYN arrives; a final ACK only moves its own slot, so the count never grows there.
- M1: `reset_slot` emits the RST with `sequence = send_nxt` and `acknowledgement = rcv_nxt`. These numbers are pinned by the host tests; M4's real host is where they must still hold.
- M1: a `SynReceived` slot freed by the retransmit cap emits no RST — the same answer a `SynSent` timeout gives today. Only close and expiry (and `abort_owner` through them) send RST, as the plan words it.
- M1: `ListenerId` is a core-only handle, `(generation << 2) | slot`. The plan's wire listener id ("a bit that no connection id sets") stays an M2 question; the core representation does not settle it.
- M2 design review: `docs-for.sh` lists `docs/architecture/network-and-ip.md`, checklist sections 1, 2 and 5, and the stop-and-ask trigger "system/ or protocol/ changed: an ABI or wire change needs the maintainer's approval first". The approval is the plan's own header — "The maintainer approved the additions to protocol/tcp and one-connection-at-a-time serving" — and the frames implemented are exactly the plan's M2 design table (`Listen` 0x06, `Accept` 0x07, `Listening` 0x16, `Accepted` 0x17, `ErrCode::PortInUse` 6); nothing beyond the table is added.
- M2 settled the plan's Unverified claim: the free bit is the top one, `LISTENER_BIT = 0x8000_0000`. A `ConnId` packs a 28-bit generation (masked by `CONN_GENERATION_MASK` in `from_parts`) left-shifted 3 over a 3-bit slot, so no connection id can ever set it; a `ListenerId` packs a 29-bit generation (masked by `LISTENER_GENERATION_MASK`) left-shifted 2 over a 2-bit slot, likewise clear before the server ORs the bit in. Pinned by `no_connection_id_sets_the_listener_bit` and `no_listener_id_sets_the_listener_bit_before_the_server_adds_it`.
- M2: `Close` and `Abort` with a listener id close the listener, as the plan's wire section words it. Both answer `Ack` echoing the listener id; a foreign or unknown id answers `BadConnection`; a pending `Accept` parked on a closed listener is dropped, so the next `Accept` for that id answers `BadConnection`.
- M2: a repeated `Accept` from the same owner for the same listener renews the lease and is not `Busy` (the plan's lease rule — it is how a blocked `accept` keeps a dead-owner listener alive for its lease); an `Accept` for a *different* listener while one is parked answers `Busy`, the same rule `connect`, `send` and `recv` already follow.
- M2: the server maps the core's `TooManyListeners` to `ErrCode::TooManyConnections` — the plan's wire table adds only `PortInUse`, so listener exhaustion reuses an existing code rather than adding a seventh one.
- M2: `Reply::Accepted` reports the peer's address and source port — the four-tuple the listening socket would return — read from the accepted connection at accept time.
- M2: the deferred pending-`Accept` wake landed as `Notice::Enqueued`: when a final ACK queues a connection, the server answers a parked `Accept` for that listener at once with `Accepted`; with no parked `Accept` the notice does nothing and the connection waits in the queue.
- M3 design review: `docs-for.sh` lists `docs/architecture/network-and-ip.md`, checklist sections 1, 2 and 5, and the stop-and-ask trigger on `protocol/`. M3 adds no wire content — `TcpListener` sends only the M2 table's `Listen`, `Accept` and `Close` frames — so the plan-header approval covers it unchanged.
- M3: the accepted stream borrows the listener (`TcpSource::Borrowed`), as the plan's client section words it: `Channel` is not `Clone`, and the borrow is the enforcement — while an accepted stream lives, the listener cannot be used again, so one connection at a time is a compile-time fact, not a convention.
- M3: `accept` waits with `receive_timeout(10 s)` and resends `Accept` on each timeout. The resend is the lease heartbeat while the client lives; a client killed in `accept` stops resending and its listener expires 30 s later — goal C ("a port held by a dead program frees itself") rides on this.
- M3: a stale pending `Accept` no longer answers `Busy` forever. Found while writing the client's retry loop: a listener whose lease expired in the core tick left the owner's parked `Accept` pointing at a dead id, and the owner's next `Accept` — even for a freshly re-listened port — answered `Busy`. `on_accept` now drops a parked `Accept` whose listener no longer resolves to the owner, pinned by `a_stale_pending_accept_does_not_block_a_new_listener`.
- M3: `tcp listen <port>` binds, accepts one connection, echoes one arrival (a single read written back), closes the stream and the listener and exits — goal B. The connect form is unchanged; `Arguments` became an enum (`Connect`/`Listen`) so the listen form cannot smuggle a text argument.
- M4 design review: `docs-for.sh` lists `docs/architecture/boot-media-and-harness.md`, `docs/architecture/network-and-ip.md`, checklist sections 1, 2, 5 and 7, and the stop-and-ask trigger on `system/` or `protocol/` — that trigger is the M2 wire change against the base, already covered by the plan-header approval; M4 itself changes no wire and no protocol crate. §5 is vacuous for M4; §7: the integration test asserts behaviour (an echo crossing the wire), not a measurement.
- M4: the forward's host port is chosen by the test — bind `127.0.0.1:0`, read the port, drop the listener, hand the port to `hostfwd` — the standard free-port race, accepted because QEMU binds it at spawn and nothing else on the host knows it.
- M4: the dead-program proof rides the lease: Ctrl+C (the same `\x03` the shared-session reset sends) kills a waiting `tcp listen`; an immediate re-listen must answer `PortInUse`, and after a 32 s sleep (the 30 s lease plus margin) a third run must bind and echo. The sleep is the only way to outwait a timer the guest owns.
- M4: `Nic::Ne2kPciForward { host_port, guest_port }` joins the `Nic` enum in `runner-core`; only the x86 runner implements it (the `hostfwd=tcp:127.0.0.1:<host>-:<guest>` on the `user` netdev), and the riscv runner refuses it by the existing "any NIC" refusal, its test now naming the variant.
- M5 design review: same doc list as M4 plus `design-review-checklist.md`; the stop-and-ask trigger is still the M2 wire change against the base, covered by the plan-header approval — M5 changes docs only. §7 applies in its literal sense: every number the new prose states (30 s lease, four listeners, four backlog slots, the 85–86 s test durations) is pinned by a named check — the core tests and the `target/suite-logs/` verdicts recorded above.
- M5: the lease decision record is `status: decided`, not `open` — the mechanism shipped and is proven by `tcp_listen`; the `revisit-when` names the two events that would reopen it (a kernel IPC teardown notice, or a listener that must outlive a renewing-but-not-serving client).
- M4: `tcp listen` prints `tcp listening on <port>` once bound — the integration test's needle, and the same observability the connect form gets from the server's answers. The first `Listen` after `ip config` can race ipd's status push to tcpd and answer `NotConfigured` (the server sends `AskStatus` and self-heals); the test rides the same `run_command` resend that `tcp_slirp`'s connect flow already rides for the same race — the client does not retry, matching `TcpStream::connect`'s today-answer.

## Milestones

### M0 — pin the behaviour

Edits: `apps/tcpd/src/core.rs` gains two host tests. `a_syn_ack_for_an_unknown_four_tuple_draws_a_rst` pins today's answer to a SYN-ACK for an unknown four-tuple: a bare `RST` whose sequence is the segment's acknowledgement field and whose acknowledgement is the segment's sequence plus one (the SYN byte). `a_repeated_syn_ack_after_the_handshake_is_ignored` pins a SYN-ACK that arrives again after the connection is `Established`: no notice, no output, the connection stays usable. The bare-SYN answer was already pinned by `an_unknown_segment_without_ack_draws_a_rst_with_zero_sequence` (`RST|ACK`, sequence 0); no new test duplicates it.

Gate, on head `406bbef0` with the M0 edits in the tree:

- `cargo test -p tcpd`: 52 passed, 0 failed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check`: `PASS m0-check exit=0 head=406bbef0527d seconds=266 DIRTY-TREE`. The dirty tree is the M0 edits themselves, committed next; the content the gate saw is the commit's content.
- `tcp_slirp` on x86_64 (`ROSX_ARCH=x86_64`, kernel `target/rosx/release/rosx`, suite `tcp-slirp-x86_64`): `PASS exit=0 head=406bbef0527d seconds=44`; the log shows `tcp_crosses_slirp_to_the_host ... ok` in 41.93 s — the test ran, it was not skipped.
- `tcp_slirp` on x86_32 (`ROSX_ARCH=x86_32`, kernel `target/rosx-i486/release/rosx-x86_32`, suite `tcp-slirp-x86_32`): `PASS exit=0 head=406bbef0527d seconds=42`; the log shows the test ok in 41.72 s.

What it proves: the three answers the listen feature reroutes are now pinned on the host — a bare SYN to an unknown four-tuple draws `RST|ACK` with sequence 0, a SYN-ACK to an unknown four-tuple draws `RST` echoing its acknowledgement, and a repeated SYN-ACK to an established connection is ignored. M1 changes only the listened-port case and must keep these three for every other four-tuple.

Commit: `bd3bc9d3` (pushed). The pre-commit hook ran the full `cargo xtask check` on it: all stages green.

Not run at M0: the full integration suites and `cargo xtask verify` — only the `tcp_slirp` target on x86_64 and x86_32, as the gate names.

Retro (step end): signals show no reverts, no fix-shaped commits and no first-run gate failures.

Friction: none.

Lesson: none.

### M1 — listen and the handshake in the core

Edits. `apps/tcpd/src/connection.rs`: the `SynReceived` state and the three constants the plan names — `MAX_LISTENERS` (4), `MAX_BACKLOG` (4), `LISTENER_LEASE_MS` (30 s). `apps/tcpd/src/core.rs`:

- `ListenerId` (a core-only `(generation << 2) | slot` handle), `ListenError` (`NotConfigured`, `PortInUse`, `TooManyListeners`) and the private `Listener` (port, owner, `expires_at`, a queue of accepted `ConnId`s).
- `Core::listen`: a repeated listen from the same owner on the same port renews the lease and answers the same id; a port held by a connection source port or another listener answers `PortInUse`; a fifth listener answers `TooManyListeners`.
- `Core::accept`: renews the lease, pops the first queued connection that still resolves and skips stale entries.
- `Core::close_listener`: removes the listener and `reset_slot`s its queued and `SynReceived` slots — each emits an RST (`sequence = send_nxt`, `acknowledgement = rcv_nxt`) before the slot frees.
- `on_segment` routes a bare SYN for a listened port to `answer_listen`: a free slot becomes `SynReceived` and a SYN-ACK goes out; a full backlog (4 `SynReceived` plus queued for that listener) or no free slot answers nothing, so the peer retries. A SYN-ACK or any other segment for a listened port keeps today's RST answer.
- `handle_known`: a repeated SYN on a `SynReceived` four-tuple resends the SYN-ACK without taking a second slot; the final ACK (`acknowledgement == send_una + 1`) moves the slot to `Established`, queues it on the listener and lets the existing `deliver` path deliver the ACK's data.
- `fire_retransmit` retransmits the SYN-ACK in `SynReceived` (`Kind::SynAck`); the existing tick logic frees the slot after the fifth retransmit.
- `tick` closes expired listeners; `next_deadline` includes the expiry; `port_in_use` counts listener ports; `abort_owner` closes the owner's listeners before it aborts the owner's connections.

Tests: 16 new host tests in `core.rs` — the happy path with accept, data on the final ACK, the lost SYN-ACK backoff to the freed slot, RST during the handshake, the fifth pending SYN, no free slot, `abort_owner` resetting pending and queued slots, lease expiry with its RST, accept renewing the lease, port-in-use, same-owner renewal against a second owner, the fifth listener, `NotConfigured`, the repeated SYN, the SYN-ACK to a listened port still drawing RST, and `close_listener` with its failed second close.

Gate, on head `39bc93c8` with the M1 edits in the tree:

- `cargo test -p tcpd`: 68 passed, 0 failed (52 before M1, plus the 16 above).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check`: `PASS m1-check exit=0 head=39bc93c88fa9 seconds=43 DIRTY-TREE` — the dirty tree is the M1 edits themselves.

What it proves: the core now completes a passive open on the host — SYN in, SYN-ACK out, final ACK queues the connection, accept hands it over with its data — and every slot a listener holds is released with an RST when the listener closes, expires or its owner dies, while the three answers M0 pinned still hold for every four-tuple that is not a listened port.

Not run at M1: any QEMU suite — the gate is `cargo xtask check`, and the plan moves the QEMU proof to M4.

Commit: `ddd3f16c` (pushed). The pre-commit hook ran the full `cargo xtask check` on it: all stages green.

Retro (step end): signals show no reverts, no fix-shaped commits and no first-run gate failures.

Friction: none.

Lesson: none.

### M2 — wire and server

Edits. `protocol/tcp/src/wire.rs`: the plan's five additions, exactly the design table — `Request::Listen` (0x06, `port: u16`), `Request::Accept` (0x07, `listener: u32`), `Reply::Listening` (0x16), `Reply::Accepted` (0x17, `conn`, `address`, `port`), `ErrCode::PortInUse` (code 6) — plus `LISTENER_BIT = 0x8000_0000`. The pinned tests move with the wire: tag disjointness, code totality, round trips, field offsets and zero tails, and `decode_refuses_dirty_tails_unknown_tags_and_bad_ranges` now treats 0x06/0x16 as known and keeps 0x08/0x0f/0x18/0xff unknown. `protocol/tcp/src/client.rs`: `TcpClientError::PortInUse` and the two exhaustive-match arms (`outcome`, `send_step` answer `Protocol` to a stray `Listening`/`Accepted`).

`apps/tcpd/src/core.rs`: `ConnId::from_parts` masks its generation with `CONN_GENERATION_MASK` (28 bits) and `ListenerId` with `LISTENER_GENERATION_MASK` (29 bits), so the top bit stays free for the listener on both id kinds; `ListenerId` gains `bits()`/`from_bits()` for the wire; a new `Notice::Enqueued { listener, id }` fires when a final ACK queues a connection; `Core::peer_of` and `Core::owner_of_listener` expose what the server needs.

`apps/tcpd/src/server.rs`: `OwnerState` gains `accept: Option<u32>`. `on_listen` answers `Listening` (bit set), `NotConfigured` + `AskStatus`, `PortInUse` or `TooManyConnections`. `on_accept` checks the bit and ownership, answers `Busy` to a different parked listener, renews and stays parked for the same one (no reply — the client's `receive_timeout` resend is the renewal heartbeat), and answers `Accepted { conn, address, port }` when a connection is queued. `on_close`/`on_abort` route a listener id to `on_close_listener`, which closes the listener, drops a parked `Accept` for it and answers `Ack`. `apply` wakes a parked `Accept` on `Notice::Enqueued`. `apps/tcpd/src/main.rs` dispatches `Listen` and `Accept`.

Tests: 10 new host tests — two pinning the bit (`no_connection_id_sets_the_listener_bit`, `no_listener_id_sets_the_listener_bit_before_the_server_adds_it`) and eight in `server.rs` (listen answers and renews, `PortInUse` against a second owner, `NotConfigured` + status, accept parks / same-listener renewal is not `Busy` / a different listener is `Busy`, the wake on the queued connection answers `Accepted` and the connection then serves data, missing and foreign listener ids answer `BadConnection`, `Close` with a listener id RSTs its pending slot and frees the port, `Abort` likewise, a pending `Accept` forgotten on close, the fifth listener answering `TooManyConnections`).

Gate, on head `2dc5cf5e` with the M2 edits in the tree:

- `cargo test -p tcpd`: 78 passed, 0 failed (68 before M2, plus the 10 above).
- `cargo test -p tcp-protocol`: 18 passed, 0 failed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check cargo xtask check`: `PASS m2-check exit=0 head=2dc5cf5eba9a seconds=43 DIRTY-TREE` — the dirty tree is the M2 edits themselves.

What it proves: the listen/accept capability now crosses the wire — a peer can `Listen`, park an `Accept`, and be answered `Listening`/`Accepted` with the connection's four-tuple, the listener id carries a bit no connection id can ever set, and `Close`/`Abort` with a listener id release it. The wire stays additive: every today-frame round-trips unchanged and unknown tags still answer `Protocol`.

Not run at M2: any QEMU suite — the gate is `cargo xtask check`, and the plan moves the QEMU proof to M4.

Commit: `73729ace` (pushed). The pre-commit hook ran the full `cargo xtask check` on it: all stages green.

Retro (step end): signals show no reverts, no fix-shaped commits and no first-run gate failures.

Friction: none.

Lesson: none.

### M3 — client library and `tcp listen`

Edits. `protocol/tcp/src/client.rs`: `TcpStream` gains a lifetime and a `TcpSource` (`Owned` for `connect`, `Borrowed(&Tcp)` for accepts); `TcpListener` with `bind(port)` (send `Listen`, answer `Listening` or the error), `accept()` (send `Accept`, wait `receive_timeout(10 s)`, resend on each timeout — the resend renews the server's lease — and answer `Accepted` as `(TcpStream<'_>, address, port)`) and `close()` (send `Close` with the listener id, tolerate `BadConnection` as already-closed, as `TcpStream::finish` does).

`apps/tcpd/src/server.rs`: `on_accept` drops a parked `Accept` whose listener no longer resolves to the owner before the `Busy` check (the stale-pending fix, see Decisions taken).

`apps/tcp/src/lib.rs`: `Arguments` becomes an enum — `Connect { address, port, text }` and `Listen { port }`; `parse_arguments` answers `Listen` only for the exact two-word form `listen <port>` with a nonzero port. `apps/tcp/src/main.rs`: `tcp listen <port>` binds, accepts one connection, echoes one arrival (a single read written back), closes the stream and the listener and exits; the connect form is unchanged, split into `connect()`; the `Spec` names both forms in usage and examples.

Tests: `tcp` 6 (the listen form parses its port and rejects `listen`, `listen 0`, `listen 8x`, `listen 80 extra`; the usage line names both forms), `tcpd` 79 (the new `a_stale_pending_accept_does_not_block_a_new_listener`), `tcp-protocol` 18 unchanged.

Gate, on head `eaf600aa` with the M3 edits in the tree — three runs:

- Run 1: `FAIL m3-check exit=1 seconds=1` — check-style: the two files rewritten wholesale (`apps/tcp/src/lib.rs`, `apps/tcp/src/main.rs`) were missing their final newline.
- Run 2: `FAIL m3-check exit=101 seconds=3` — `to_string` on `&str` in `apps/tcp/src/main.rs` needs `alloc::string::ToString` in scope under `no_std`. `cargo test -p tcp` never caught it because the bin target sets `test = false`; only the gate's user-ELF build compiles the bin. Fixed by building the payload from bytes instead.
- Run 3: `PASS m3-check exit=0 head=eaf600aa9c61 seconds=42 DIRTY-TREE` — the dirty tree is the M3 edits themselves.

What it proves: the client surface a guest program rides exists — bind, a blocking accept that renews its lease while it waits, an accepted stream that borrows the listener so one-connection-at-a-time is enforced by the borrow checker, and a `tcp listen <port>` that echoes one arrival and exits. Goal B is implementable end to end; the QEMU proof is M4.

Not run at M3: any QEMU suite — the gate is `cargo xtask check`, and the plan moves the QEMU proof to M4.

Commit: `0786e479` (pushed). The pre-commit hook ran the full `cargo xtask check` on it: all stages green.

Retro (step end): signals show no reverts. `0786e479` trips the fix-shaped heuristic — a false positive: the subject is the milestone name and the body merely records the stale-pending fix it carries; the commit is the M3 feature, not a fixup. Two first-run gate failures happened (final newlines; the no_std bin-only compile error) and are in the friction log.

Friction: two gate reruns, both recorded above with their cause classes.

Lesson: none beyond the friction log — the gate caught both, and `cargo test -p <pkg>` never compiles a bin with `test = false`, so a gate run is the only host-side proof a bin change compiles.

### M4 — QEMU proof

Edits. `arch/runner-core/src/lib.rs`: `Nic::Ne2kPciForward { host_port, guest_port }`. `arch/x86/x86-runner/src/lib.rs`: `attach_ne2k_pci_forward` puts `hostfwd=tcp:127.0.0.1:<host>-<guest>` on the `user` netdev and pins the args in `the_forward_nic_pins_its_hostfwd_line`. `arch/riscv/riscv-runner/src/lib.rs`: the existing any-NIC refusal test now also names the forward variant. `tests-integration/src/qemu.rs`: `QemuSession::spawn_ne2k_pci_forward`. `tests-integration/tests/tcp_listen.rs`: the new case — boot with the forward, `ip config`, then three runs of `tcp listen 8080`: the first echoes the host line back across the wire, the second on the same port proves the port freed when the first exited, and the third — after Ctrl+C on a waiting listener, an immediate `PortInUse` answer, and a 32 s lease wait — binds and echoes again.

Host units: `cargo test -p x86-runner -p riscv-runner -p runner-core`: x86-runner 39, riscv-runner 13, runner-core 1 — all passed, 0 failed.

Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m4-check cargo xtask check`: `PASS m4-check exit=0 head=184878b9675e seconds=45 DIRTY-TREE` — the dirty tree is the M4 edits themselves.

Builds: `cargo xtask build x86_64`, `cargo xtask build x86_64-mmu`, `cargo xtask build x86_32` — all green, boot disks and stage chains included.

QEMU runs (verdicts from `target/suite-logs/`):

- x86_64 `tcp_listen` (`tcp-listen-x86_64`, head `184878b9`, dirty tree = the M4 edits): run 1 `FAIL exit=101 seconds=250` — QEMU refused the hostfwd line (`Missing guest address`); the format was fixed to the plan's `-:<guest>`. Run 2 `FAIL exit=101 seconds=4` — the host connect raced the guest's bind and the guest reset the first connection. Run 3 `FAIL exit=101 seconds=33` — the first `tcp listen` answered `tcp not configured` (the ipd-status race, see Decisions taken). Run 4: `PASS exit=0 head=184878b9675e seconds=86` — the log shows `test result: ok. 1 passed`: the first listener echoed `hello-listen`, the second run on the same port echoed `second-listen`, the Ctrl+C'd listener's port answered `PortInUse` immediately and freed itself after the 32 s lease wait for `third-listen`. The review later showed this PASS proved the wrong thing: the third listener never bound — it answered `PortInUse` from the second run's TIME_WAIT connection and exited before `^C` arrived, so the `held` `PortInUse` was TIME_WAIT, not the lease (review round, finding 1).
- x86_64-mmu `tcp_listen` (`tcp-listen-x86_64-mmu`, head `184878b9`, dirty tree = the M4 edits): run 1 `FAIL exit=101 seconds=0` — my kernel-ELF path was wrong (`target/rosx-x86_64-mmu/...` does not exist; the dir is `rosx-mmu`), the harness said so at once. Run 2: `PASS exit=0 head=184878b9675e seconds=85` — `test result: ok. 1 passed` in 85.22 s, the same three exchanges.
- x86_32 `tcp_listen` (`tcp-listen-x86_32`, head `184878b9`, dirty tree = the M4 edits): `PASS exit=0 head=184878b9675e seconds=86` — `test result: ok. 1 passed` in 85.29 s, the same three exchanges on the 486 baseline.
- `tcp_slirp` on x86_64 (`tcp-slirp-x86_64-m4`, head `184878b9`, dirty tree = the M4 edits): `PASS exit=0 head=184878b9675e seconds=43` — `test result: ok. 1 passed` in 42.12 s; the connect flow is unchanged by M4 and still crosses slirp.
- `tcp_slirp` on x86_32 (`tcp-slirp-x86_32-m4`, head `184878b9`, dirty tree = the M4 edits): `PASS exit=0 head=184878b9675e seconds=42` — `test result: ok. 1 passed` in 41.96 s.

What it proves: the whole feature crosses the wire on all three x86 ports — a guest `tcp listen` takes a forwarded connection, echoes it back, and exits; the port frees when the listener exits; and a listener whose program was killed holds its port until the 30 s lease expires, then frees. The connect flow still crosses slirp unchanged.

Commit: `2afacae8` (pushed). The pre-commit hook ran the full `cargo xtask check` on it: all stages green.

Retro (step end): signals show no reverts; the two fix-shaped hits are the M3 commits already recorded as false positives. Friction: four events, all in the friction log — the hostfwd format typo (the plan's format was right; my arg-pinning test mirrored my typo, and only the real QEMU caught it), the bind race, the ipd-status race, and the hand-built mmu kernel path (`by-hand-env.sh` already knows the right one — I should have used it).

Lesson: none beyond the friction log.

### M5 — docs and records

Edits. `docs/architecture/network-and-ip.md`: one new invariant line (the listener lease, linking the decision record) and the TCP paragraph rewritten to cover passive open — the listen handshake, the four-entry listener table with bit-31 ids, the new wire requests and replies, `tcp listen`, and both QEMU proofs. `docs/decisions/tcpd-listeners-hold-a-lease.md`: the lease decision — chosen over freeing on peer death (no teardown notice exists), keeping the listener forever, and probing the owner (nothing local to probe). `docs/todo/tcpd-serve-connections-concurrently.md` and `docs/todo/tcpd-simultaneous-open.md`: the two out-of-scope pieces, each with its trigger. `docs/todo/tcp-listen-and-accept.md`: deleted — its trigger (a use case needing inbound TCP) arrived and is served.

Doc accuracy checked against the code: the invariant and decision lines claim the tick RSTs a closed listener's pending and queued slots — `close_listener` does exactly that (queued slots via `reset_slot`, plus every `SynReceived` slot on the port); the simultaneous-open todo names `a_syn_ack_to_a_listening_port_still_draws_a_rst`, which exists in `core.rs`. `cargo xtask decisions` lists both new todos and no longer the deleted one.

Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m5-check cargo xtask check`: `PASS m5-check exit=0 head=280517d03c2b seconds=45 DIRTY-TREE` — the dirty tree is the M5 edits themselves, all staged.

Commit: `bc44f1c2` (pushed). The pre-commit hook ran the full `cargo xtask check` on it: all stages green.

Retro (step end): signals show no reverts; the two fix-shaped hits are the M3 commits already recorded as false positives. Friction: one event — the `write` tool's dropped final newlines on the three new doc files, caught by the pre-commit `tail -c` habit before the gate ever saw them (an untracked file is invisible to check-style, so a green gate on an un-staged tree proves nothing about new files).

Lesson: stage new files before trusting a green gate — check-style surveys `git ls-files`, and the first gate run of M5 passed precisely because the three new docs were still untracked.

## V — merge evidence

PASS v-verify exit=0 head=86ca5aad7ccf seconds=1837

`bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet v-verify cargo xtask verify`: **PASS v-verify exit=0 head=86ca5aad7ccf seconds=1837** — the gate, every registered arch's build and integration (`x86_64`, `x86_64-mmu`, `x86_32`, `riscv64`, `riscv32`, `psx`) and the boot-test, zero `FAILED` lines in the whole log. Inside it, `tcp_listen_serves_the_forwarded_port_and_frees_it_again` runs on all six stages: the three x86 stages assert the full echo/PortInUse/lease-expiry flow (the review later corrected this lease reading — the test at this head passed on TIME_WAIT timing, not the lease; review round, finding 1), the riscv and psx stages skip through `requires_ne2k` (the runner refuses the forward NIC by design). The head it ran on is the last code head; the only commit after it is this evidence record, docs-only.

Milestone-level evidence already in this log: the per-arch `tcp_listen` runs of M4 (86/85/86 s) and the `tcp_slirp` regressions (43/42 s), each with its verdict file; the five `m*-check` gate runs.

PR body: refreshed through the `pr-description` skill after this commit (the Commits table drifts with every push).

## Review round (PR #256, review of 2026-12-28)

The maintainer's review carries five Required findings and one Note, each with a host reproduction. Each fix below names the finding, its test and the verdict of running the test against the unfixed tree (the reproduction discipline the review demands).

- Finding 2 (`core.rs` `port_in_use`): a closing connection no longer owns its port — `listen` counts only `SynSent`, `SynReceived` and `Established` slots; the six closing states no longer block. `a_closing_connection_does_not_own_its_port` reproduces the review's sequence (accept, close both, peer FIN, a second owner listens): `FAILED Err(PortInUse)` without the fix, green with it. The test first failed for a second reason worth keeping: re-listening as the *same* owner takes the renewal path and never reaches `port_in_use` — the reproduction needs a second owner, as the QEMU scenario has.
- Finding 6, Note (`core.rs` `backlog_full`): the backlog counted dead connections. A peer that RSTs after the handshake frees its slot but left its `ConnId` in the listener queue, so after four such peers the fifth SYN was ignored. `drop_queued` now runs on every slot release — `abort_slot` (RST, retransmit cap, idle reap, `close_listener`'s resets) and the tick's TIME_WAIT expiry — so a queue holds only live ids and `queue.len()` is the true count. `a_reset_frees_its_queued_slot_from_the_backlog` (the review's four-peers-then-RST, then a fifth SYN): `FAILED` without the fix, green with it.
- Finding 3 (`core.rs` lease): an accepted connection now remembers the listener it came from — `listener_origin`, stamped in `Core::accept` — and `tick` renews the expiry of any listener holding a live, non-closing connection with that origin (slot and generation must match, so a closed listener's old connections hold nothing). A program serving one accepted connection past the 30 s lease keeps its listener, and queued peers survive. `a_held_connection_keeps_the_lease_alive` walks the review's sequence (accept one, queue a second, tick past the lease): without the fix the queued peer is RST (`FAILED` on the output assertion), with it the next `accept` answers it. The origin is stamped at accept, not at handshake: a queued-but-never-accepted connection holds nothing, so the decision record's 30 s dead-owner guarantee for queued connections is unchanged, and the M1 expiry test stands as written. A dead owner's accepted connection is cleaned up by the peer's FIN/RST, a failed reply send, or the 300 s idle reap — `docs/decisions/tcpd-listeners-hold-a-lease.md` records the new consequences.
- Finding 5 (`server.rs` immediate accept): the path that answers `Accept` at once (queue non-empty when the request arrives) never called `sync_attended`, so the accepted connection stayed `attended=true` forever — an owner killed while serving never had its connection idle-reaped, which held one of the eight slots and kept the connection owning its port, so `listen` answered `PortInUse` indefinitely. The path now syncs attended after the `Accepted` reply, and a silent owner's connection is reaped 300 s after the accept. Verifying this exposed the same bookkeeping gap on the read side: `on_recv`'s immediate `Data` and `Eof` branches answered without stamping client activity (only the parking branch synced), so a read-only client whose reads always hit buffered data never refreshed `last_client_ms` and was idle-reaped 300 s after its last sync even while actively reading; both branches now sync. `an_immediately_accepted_connection_is_reaped_when_its_owner_goes_silent` (accept at once, owner goes silent, tick just past 300 s later: the connection is reaped, the listener's hold lapses on the same tick, and a second owner binds the port) answers `PortInUse` without the fix; `a_read_only_client_that_keeps_reading_is_not_reaped` (one immediate read off a buffered peer segment, then a tick that reaps the connection 300 s after the handshake but not after the read) fails without the branch stamps.
- Finding 4 (`server.rs` resent accept): the client's accept loop resends `Accept` every 10 s until answered, and a resend can cross the `Accepted` reply that already answered the first request. The second `Accept` then found an empty queue and parked — a request with no connection coming, parked after the reply that answered it, and blocking the owner's next real `Accept` with `Busy`. The server now stamps a handed mark (`(listener wire, conn)`) on `OwnerState` whenever an `Accepted` reply goes out (both the immediate/dequeue path and the `Enqueued` auto-accept path); an incoming `Accept` for the same listener while the mark is set consumes it and does nothing — no park, no reply, no dequeue. Any request touching the handed connection (`on_send`, `on_recv`, `on_close`, `on_abort`) clears the mark, so a legitimate later `Accept` is never swallowed; closing the listener clears the mark for that listener too. The mailbox's per-owner FIFO order is what makes this safe: a legitimate re-`Accept` always arrives after the owner's serve/close request has cleared the mark. `a_resent_accept_is_swallowed_and_the_next_connection_waits_for_a_real_one` walks the review's sequence (park, handshake answered, resent `Accept`, second handshake completes): without the fix the second connection is auto-accepted by the stray park (`FAILED` — `Accepted` for port 2345 arrives unprompted), with it the second connection stays queued and the owner's real `Accept` takes it; the test's closing phase (read the handed connection, then `Accept` parks again and a second listener's `Accept` answers `Busy`) pins the touch-clears path — neutering `clear_handed` to a no-op fails it on the lingering mark swallowing the real `Accept`.
- Finding 1 (`tcp_listen.rs` + claims): the committed integration test passed without proving the lease. The reviewer's x86_64 run showed the second run answering `PortInUse` on its first attempts — it bound only on the third harness retry, past the first run's TIME_WAIT — and the third `tcp listen` answering `PortInUse` and exiting before `^C` arrived, so `^C` killed nothing and the `held` `PortInUse` was the TIME_WAIT connection, not the lease. The reworked test proves it in three steps: the second run's transcript must carry no `PortInUse` (it binds at once — finding 2's fix is what makes that true); the test must see `tcp listening on 8080` before it sends `^C`, so the listener it kills is alive; only then does `held` read `PortInUse` — after finding 2, TIME_WAIT owns nothing, so the lease is the only owner left. Against the tree with finding 2's fix reverted the new assertion fails (`tcp-listen-f1-repro-x86_64`, `FAILED exit=101` — the second run's transcript carries `tcp failed: PortInUse` twice, the reviewer's exact retry pattern); against the fixed tree it passes (`tcp-listen-f1-x86_64`, `PASS exit=0 head=a678d83d`, dirty tree = the rework). The claims that the test proved the lease — this log's M4 and V lines, `docs/architecture/network-and-ip.md`, `docs/decisions/tcpd-listeners-hold-a-lease.md`, and the PR body — are corrected alongside this round.

### Review round evidence

- Host units: 85 tcpd tests green at the review round head (the suite grew from 80: one test per fix, plus finding 5's read-side test and finding 4's touch-clear phase).
- `tcp-listen-f1-x86_64` (head `a678d83d`, dirty tree = the rework): `PASS exit=0 seconds=53` — the reworked test's first green.
- `tcp-listen-f1-repro-x86_64` (head `a678d83d`, dirty tree = the rework with finding 2's fix reverted): `FAILED exit=101 seconds=50` — finding 1's reproduction; the second run's transcript carries `tcp failed: PortInUse` twice, the reviewer's exact retry pattern.
- `tcp-listen-mmu`, `tcp-listen-x86_32` (head `05875c44`): `PASS exit=0 seconds=53` each — the reworked test on the other two x86 arches.
- `tcp-slirp-x86_64`, `tcp-slirp-x86_32` (head `05875c44`): `PASS exit=0 seconds=42` each.
- `review-verify` (`cargo xtask verify`, head `05875c44`): `FAIL exit=101 seconds=1240` — the three x86 stages fully green (the reworked `tcp_listen` and `tcp_crosses_slirp` ok on all three), then the riscv64 stage's `ipcprobe_answers_help` timed out waiting for `usage: ipcprobe` (captured tail ends in a partial echo `ipc` — a console stall; nothing in the round's diff touches input, the console or riscv). `ipc-bugs-riscv64-rerun` (head `05875c44`): `PASS exit=0 seconds=5` — all 12 tests green on the rerun, so the stall was a flake and the second failure is the real one by the rule.
- `review-verify-r2` (`cargo xtask verify`, head `05875c44`): **PASS exit=0 seconds=1599** — the gate, every registered arch's build and integration (`x86_64`, `x86_64-mmu`, `x86_32`, `riscv64`, `riscv32`, `psx`) and the boot-test, zero `FAILED` lines in the whole log; the reworked `tcp_listen` and `tcp_crosses_slirp` ok on the three x86 stages, riscv and psx skip `tcp_listen` through `requires_ne2k`.

## Review round 2 (PR #256, review of 2026-12-28, second pass)

The maintainer's second review carries three Required findings and one Note against the round-1 fixes. Same discipline: every fix's test shown `FAILED` against the unfixed tree through a compilable neuter before the fix lands.

- Finding 1, `CloseWait` stopped the renewal (`core.rs` `listener_held`): `closing()` includes `CloseWait`, so a peer that closed only its send side stopped the lease renewal although the program still serves the connection and owns it until it calls `close`. `listener_held` now counts `Established` and `CloseWait` slots; the program-closed states still hold nothing. `a_closewait_connection_still_holds_the_lease` walks the review's sequence (accept, peer FIN, queue a second peer, tick at 31 s): with the old check the queued peer is RST and the test fails on the renewal assertion; with the fix the lease renews, the send still succeeds and the next `accept` takes the queued peer.
- Finding 2, the listener expired in the close-to-accept gap (`core.rs` `close`): the renewal happened only when `tick` ran, which is at the old expiry time, so the time remaining after `close` was anything from 0 to 30 s and a program that worked between `close` and its next `Accept` could lose its listener. `close` now renews the origin listener's expiry to `now + 30 s` when a connection that came from a listener starts to close — the review's "give the listener a full lease when a held connection starts to close". `closing_a_held_connection_gives_the_listener_a_full_lease` walks the review's shape (serve, renew at the tick, queue a second peer, close at 59.99 s of the window, tick at 60.1 s): with the renewal neutered the listener expires at the old time and RSTs the queued peer; with it the close renews and the next `accept` takes the queued peer.
- Note, the `handed` mark outlived its connection (`server.rs` `apply`): `on_recv`/`on_send` answer `BadConnection` before `clear_handed` when the peer has already reset, and a program that drops the stream without a request leaves the mark set (`TcpStream` has no `Drop`), so the next real `Accept` is swallowed and the program waits 10 s. Taking the review's second option centrally: the mark is cleared wherever `Notice::Closed` applies, so it can never outlive the connection it names — reset, retransmit cap, idle reap and local abort all clear it, and a dropped stream is covered too, bounded by the 300 s reap that closes the slot. `a_reset_handed_connection_no_longer_swallows_the_next_accept` walks the review's sequence (reset, `Recv`, queue a second peer, `Accept`): with the clear removed the accept is swallowed and answers nothing (`[]`); with it the accept takes the second connection.
- Finding 3, a dead owner holds its port indefinitely (`docs/decisions/tcpd-listeners-hold-a-lease.md` + `docs/architecture/network-and-ip.md` + `docs/todo/tcpd-dead-owner-holds-port.md`): a program that dies while a `read` is parked leaves the connection `attended`, the idle reap skips it, a silent peer causes no failed send, and the accepted connection keeps renewing the lease — the port stays `PortInUse` and the listener stays open to new peers until the peer's FIN or RST. `tcpd` has no teardown notice, so a full fix needs one at the IPC boundary — more than this PR carries. The limit is stated in the decision record's Consequences and the network-and-ip invariant, and carried in a todo whose trigger the record's `revisit-when` names. The record's Chosen section and the invariant also carry the round-2 semantics (CloseWait holds; a closing connection hands over a full lease).

### Review round 2 evidence

- Host units: 88 tcpd tests green at the round-2 head (the suite grew from 85: one test per code fix — the `CloseWait` hold, the close renewal, the slot-close mark clear).
- Each fix's reproduction, run against the unfixed tree through a compilable neuter before the fix landed: the old `!closing()` check fails `a_closewait_connection_still_holds_the_lease` on the renewal assertion; the neutered renewal fails `closing_a_held_connection_gives_the_listener_a_full_lease` on the no-RST assertion; the removed mark clear fails `a_reset_handed_connection_no_longer_swallows_the_next_accept` with the swallowed accept answering `[]`. All three green against the fixed tree.
- `review2-verify` (`cargo xtask verify`, head `ee4e86a98b33`): **PASS exit=0 seconds=1600** — the gate, every registered arch's build and integration (`x86_64`, `x86_64-mmu`, `x86_32`, `riscv64`, `riscv32`, `psx`) and the boot-test, zero `FAILED` lines in the whole log; `tcp_listen` and `tcp_crosses_slirp` ok on the three x86 stages, riscv and psx skip `tcp_listen` through `requires_ne2k`.

## Review round 3 (PR #256, review of 2026-12-28, third pass)

The maintainer's third review carries one Required finding against the round-2 head (`fb55b27`, run before the round-2 push): no frame for a closed stream must reach the next `accept`. The reviewer's x86_64 probe (accept, `read_timeout` timing out, `close`, `accept` again) ended in `tcp failed: Protocol`: a timed-out `read` leaves the `Recv` armed in `tcpd`, `close` makes `on_close` answer `[Ack, Closed]` (the `Closed` completing the armed recv), and the client's `finish` returned at the `Ack` — the `Closed` stayed on the listener's shared channel and the next `accept` decoded it as `Protocol`. The connect streams hid the bug because their owned channel is dropped with the stream; only a listener's accepted streams share the channel.

- The fix (`client.rs` `finish`): when the request is sent with a `Recv` armed, `finish` keeps reading past the `Ack` and consumes the `Closed` that answers it, so the listener channel is clean for the next `accept`. The race the reviewer's sequence exposes: a peer's data landing between the timed-out `read` and the `close` is answered onto the armed `Recv` as `Data` *before* the server processes the `Close` (the mailbox is FIFO and `on_close` always answers `[Ack, Closed...]`), so `finish` drains that `Data`, marks the recv answered and returns at the `Ack` — waiting for a `Closed` that was never generated would hang. The wait is therefore gated on armed-and-unanswered: the state where the server is guaranteed to generate the `Closed` is exactly the state where `finish` waits for it. A `Closed`/`Eof` arriving before the `Ack` (a connection that died first) also marks the recv answered; the follow-on `Ack` or `BadConnection` ends the drain.
- The permanent test is the reviewer's probe made part of the app: `tcp listen` now skips a peer that stays silent — `read_timeout` returning `None` closes the stream and accepts again — and `tcp_listen_skips_a_silent_peer_and_serves_the_next` opens a silent host peer, waits out the 2 s window, then exchanges with a second peer: the echo proves the second `accept` worked and the transcript must carry no `Protocol`. Reproduction discipline: with the fix neutered (`armed` forced false — the pre-fix return-at-`Ack`) the test fails with the reviewer's exact `tcp failed: Protocol`; with it restored the test passes, and the whole `tcp_listen` file passes on x86_64. The server half of the ordering was already pinned by `close_completes_pending_with_local` (`[Ack, Closed(Local)]` for a parked recv plus `on_close`).
- The drop check the reviewer asked for: dropping a stream without `close`/`abort` sends no frame, so no stale `Closed` appears — the channel is clean at the drop. The residue is one step later: the orphaned armed `Recv` stays parked in `tcpd`, and a later `Data` or `Eof` from that peer is answered onto the shared channel and reaches the next `accept`. `TcpStream` has no `Drop` and `tcpd` has no teardown notice, so the client cannot un-park it; a `Drop` impl would trade the stale-frame bug for unreportable stale-frame *sends*. The shipped CLI closes every stream it accepts, and the residue is carried in `docs/todo/tcpd-dead-owner-holds-port.md` next to the dead-owner limit it shares a root with.
- `docs/architecture/network-and-ip.md` carries the new app semantics (a silent peer is skipped) and the client contract (close drains the `Closed` that answers an armed recv), and the `tcp_listen` proof sentence names the new case.

### Review round 3 evidence

- Host units: 88 tcpd tests green; `tcp-protocol` host tests green at the round-3 head.
- `tcp-listen-skip-x86_64-neuter` (client fix neutered through `armed = false`): `FAILED exit=101 seconds=53` — the transcript carries `tcp failed: Protocol`, the reviewer's exact probe outcome.
- `tcp-listen-skip-x86_64-fixed` (fix restored): `PASS exit=0 seconds=23`; `tcp-listen-full-x86_64` (the whole `tcp_listen` file, all cases): `PASS exit=0 seconds=75`.
- A first version of the fix (consume the `Closed` but keep looping for more frames) hung the guest — `close` never returned after `[Ack, Closed]` and the listener never reached the second `accept`; the first QEMU run caught it (`tcp-listen-skip-x86_64`, `FAILED`, transcript ends at the needle) and the `saw_ack` guard replaced it.
- `review3-verify` (`cargo xtask verify`, head `560bffba642c`): **PASS exit=0 seconds=1675** — the gate, every registered arch's build and integration (`x86_64`, `x86_64-mmu`, `x86_32`, `riscv64`, `riscv32`, `psx`) and the boot-test, zero `FAILED` lines in the whole log; `tcp_listen` — including the new `tcp_listen_skips_a_silent_peer_and_serves_the_next`, ok on every x86 stage — and `tcp_crosses_slirp` ok on the three x86 stages, riscv and psx skipping `tcp_listen` through `requires_ne2k`.

## Review round 4 (PR #256, review of 2026-12-28, fourth pass)

The maintainer's fourth review carries two Required findings against the round-3 head (`b2fba5ad`).

- Finding 1, `abort` and a peer reset still lost the listener (`core.rs`): only `Core::close` renewed the origin listener's lease; `abort` and a peer RST freed the slot through `abort_slot` without renewing, leaving 0–30 s of lease for the program's next `accept`. The reviewer's two host sequences (serve, tick to renew at 30 s, end the connection at 59.99 s, tick at 60.1 s) answered `BadConnection` from the next `accept` in both. The renewal now rides every end of a held connection the program can see: `close` (as before, refactored onto `renew_origin_lease`), `abort` (which now takes `now_ms`, like `close`), a plausible peer RST in `handle_known`, `set_local`'s reset of every connection, and the retransmit cap on data a peer never ACKs — all gated by `held_origin` (the connection is `Established`/`CloseWait` with a live origin listener). Two ends deliberately do not renew: the idle reap, whose unattended owner is presumed dead and whose same-tick port release goal C and the round-1 reaping test pin; and `abort_owner`, whose listeners are already closed, making any renewal a no-op. `aborting_a_held_connection_gives_the_listener_a_full_lease` and `a_peer_reset_of_a_held_connection_gives_the_listener_a_full_lease` walk the reviewer's sequences: with the renewals neutered (`held_origin` returning `None`) both fail on the tick-past-expiry assertion while the round-2 close test stays green (its renewal is a separate path); with them restored both pass and the next `accept` takes the queued peer. The decision record's Chosen and Consequences sections carry the generalized semantics.
- Finding 2, the round-3 app change broke goal B (`main.rs`): the plan's goal B is "accepts one connection, echoes what it receives and exits", and the silent-peer skip changed what the user command does — a person who connects and types after 2 s got a closed connection. `tcp listen` is restored to the single `accept` with a blocking `read` (the round-2 app, byte for byte), and the skip integration test is removed. The `read_timeout`/`close`/`accept` sequence is now pinned a different way: `finish`'s drain decision is extracted into a `Drain` state machine that `finish` itself rides, and six host tests script the exact `Reply` frames through `outcome()` into `Drain::step` — the finding's sequence (armed, `[Ack, Closed]` → the drain keeps reading past the `Ack` and finishes on the `Closed`, so no frame reaches the next `accept`), the answered race (`[Data, Ack]` → finishes at the `Ack`, no hang), the unarmed close, a failed frame before the `Ack`, an `Eof` after the `Ack`, and `BadConnection`. A scripted-transport host test of the full `Channel` loop is not possible from this crate: `usrlib::ipc::Message` has no public constructor, so no transport outside `usrlib` can answer a `receive`. With the `Drain`'s `Ack` branch neutered to always finish (the pre-fix behavior), `close_consumes_the_closed_that_answers_an_armed_recv` fails on its first assertion; restored, all six pass. The client fix itself (round 3, `0e9d3a9c`) stands — the finding was about the test vehicle, not the drain.

### Review round 4 evidence

- Host units: 90 tcpd tests green (the suite grew from 88: the abort and reset lease tests); 24 `tcp-protocol` tests green (the suite grew from 18: the six `Drain` tests).
- Each finding's reproduction, run against the unfixed tree through a compilable neuter before the fix landed: the neutered `held_origin` fails both new lease tests on the expiry assertion (the round-2 close test unaffected); the neutered `Drain` `Ack` branch fails `close_consumes_the_closed_that_answers_an_armed_recv`. All green against the fixed tree.
- `r4-tcp-listen-x86_64` (head `b2fba5ad`, dirty tree = the restore): `PASS exit=0 seconds=53` — the restored one-shot app passes `tcp_listen_serves_the_forwarded_port_and_frees_it_again` (one test case, three listener runs).
- `r4-tcp-slirp-x86_64` (same head, same dirty tree): `PASS exit=0 seconds=42` — the `Drain` extraction leaves the connect flow's close path intact.
- `review4-verify` (`cargo xtask verify`, head `428dd7e8f291`): **PASS exit=0 seconds=1599** — the gate, every registered arch's build and integration (`x86_64`, `x86_64-mmu`, `x86_32`, `riscv64`, `riscv32`, `psx`) and the boot-test, zero `FAILED` lines in the whole log; `tcp_listen` (the restored one-shot app) and `tcp_crosses_slirp` ok on the three x86 stages, riscv and psx skipping `tcp_listen` through `requires_ne2k`.

## Review round 5 (PR #256, review of 2026-12-28, fifth pass)

The maintainer's fifth review carries no Required findings, one Note and two statement corrections against the round-4 head (`68d9f454`).

- Note, `on_unreachable` still lost the listener (`core.rs`): the ARP-failure path ended every connection to an unreachable destination through `abort_slot` without renewing, so a held connection ended this way left 0–30 s of lease for the program's next `accept`. The program sees `Closed` with `Unreachable`, so the path belongs to round 4's rule — the renewal now rides it: `on_unreachable` takes `now_ms`, renews every matching held origin (collected before the aborts, since `abort_slot` mutates the slots) and then aborts as before. The decision record's enumeration gains the unreachable next hop, keeping "the idle reap is the one end that does not renew" true. `a_held_connection_made_unreachable_gives_the_listener_a_full_lease` walks the shape: serve, renew at the 30 s tick, deliver the event at 59.99 s, tick at 60.1 s, then handshake and accept a new peer — the queued-peer variant cannot be used here because the event kills every connection to the destination, queued ones included. Reproduction: with the renewal neutered (the `filter_map` yielding `None`) the test fails on the final `accept` answering `BadConnection` — the reviewer's exact outcome — while the other 90 tests stay green; restored, all 91 pass.
- Statement correction 1: this log's round-4 evidence called the `r4-tcp-listen-x86_64` run a pass of "the original three `tcp_listen` cases"; `tcp_listen.rs` holds one test case (`tcp_listen_serves_the_forwarded_port_and_frees_it_again`) with three listener runs. Corrected here and in the PR body.
- Statement correction 2: the PR body's Verification section called more than one commit the last code head; only the latest verify's statement is kept.
- Noted, no action: no QEMU case runs `read_timeout`, `close` and `accept` in sequence any more — the `Drain` host tests pin the client decision and `close_completes_pending_with_local` pins the server order.

### Review round 5 evidence

- Host units: 91 tcpd tests green (the suite grew from 90: the unreachable-lease test).
- The Note's reproduction, run against the unfixed tree through a compilable neuter (the renewal's `filter_map` yielding `None`): `a_held_connection_made_unreachable_gives_the_listener_a_full_lease` `FAILED` on the final `accept`; restored, green.
- Targeted re-runs at the clean head `dd6ea093`: `r5-tcp-listen-x86_64` `PASS exit=0 seconds=53` and `r5-tcp-slirp-x86_64` `PASS exit=0 seconds=42`.
- `review5-verify` (`cargo xtask verify`, head `dd6ea0937a16`): **PASS exit=0 seconds=1611** — the gate, every registered arch's build and integration (`x86_64`, `x86_64-mmu`, `x86_32`, `riscv64`, `riscv32`, `psx`) and the boot-test, zero `FAILED` lines in the whole log; `tcp_listen` and `tcp_crosses_slirp` ok on the three x86 stages, riscv and psx skipping `tcp_listen` through `requires_ne2k`. The head it ran on is the last code head; the evidence commit after it is docs-only.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

M3 | a wholesale `write` of two app files dropped their final newlines; check-style failed run 1 | ENV-TRAP | one gate rerun (1 s)
M3 | `cargo test -p tcp` does not compile the bin (`test = false`), so a no_std bin-only compile error reached the gate; run 2 failed | ENV-TRAP | one gate rerun (3 s)
M4 | the hostfwd line was written `-<guest>` instead of the plan's `-:<guest>`; the arg-pinning test mirrored the typo and only the real QEMU refused it (`Missing guest address`); the first x86_64 run burned its 240 s boot budget | TASK | one QEMU rerun (~4 min)
M4 | the first `tcp listen` after `ip config` can race ipd's status push and answer `NotConfigured` — the same race `tcp_slirp`'s connect flow already absorbs by resending; the test now rides `run_command`'s resend for every listen run | TASK | one QEMU rerun (~1 min)
M4 | the mmu kernel ELF lives under `target/rosx-mmu/`, not a `rosx-x86_64-mmu` dir; the wrong path failed the run in 0 s with the harness naming it | ENV-TRAP | one QEMU rerun (0 s)
M5 | the `write` tool dropped the final newline on all three new doc files; caught by the pre-commit `tail -c` habit, not the gate (the first gate run predates staging, and check-style cannot see untracked files) | ENV-TRAP | zero reruns
review | finding 5's test carried comment lines; check-style failed the commit — test code follows the no-comments rule, and the rule was in AGENTS while I wrote the comments anyway | TASK | one gate rerun (~3 min)
review | `review-verify`'s riscv64 stage: `ipcprobe_answers_help` timed out waiting for `usage: ipcprobe` (captured tail ends in a partial echo `ipc` — a console stall; nothing in the round's diff touches input, the console or riscv); the failed target's rerun passed in 5 s and a second verify was clean | ENV-TRAP | one verify rerun (~27 min)
review3 | the first `finish` fix consumed `[Ack, Closed]` then kept looping for frames that never come, so `close` hung and the listener never reached the second accept; the first QEMU run caught it (transcript ends at the needle) and the `saw_ack` guard replaced it | TASK | one QEMU rerun (~1 min)
review4 | `git checkout <commit> -- <file>` restores the file *and stages it*, so the app restore rode into the core commit; undone with a soft reset and re-split | ENV-TRAP | one commit redo
