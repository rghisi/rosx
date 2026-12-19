# tcpd — implementation evidence log

Parent document: `plans/tcpd.md`. Base: `main@d68d2c3`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M0 routing pin: settled as the plan's fallback — the routing sits in the `test = false` ipd binary and is not host-exercisable, so M4's `subscribers` type is its first pin (see the M0 entry).
- M3 core API shape: `set_local` returns `Vec<Notice>` (the abort notices it causes); `send`, `recv` and `abort` return `Option` (None = no live connection for this client, which the daemon maps to `BadConnection`); `close` returns bool. Added `set_attended(owner, attended, now_ms)`, which the plan's API sketch omitted but idle reaping needs: the daemon marks an owner attended while a request is outstanding, and `tick` reaps unattended connections idle for 300 s (`docs/decisions/tcpd-reaps-unattended-connections.md`).
- M3 RST plausibility: a RST aborts when `ack == send_nxt || seq == rcv_nxt || the payload overlaps rcv_nxt`; an implausible RST is ignored.
- M3 `on_unreachable` aborts every connection to the reported destination with `Unreachable`.
- M3 `LastAck` behaves as TimeWait: it expires at 30 s and carries no ACK-retransmit timer in v1.
- M3 zero-window probe: an empty ACK at sequence `send_una - 1`, on the same backoff as data retransmits.
- M3 retransmit schedule: packets at +1 s, +3 s, +7 s, +15 s, +23 s (RTO 1 s doubling, capped at 8 s), `Closed(Timeout)` at +31 s when the sixth deadline passes with `retransmits == 5`.
- M3 the three-way handshake sends an explicit ACK after the SYN-ACK; `recv` takes no `now_ms` (activity is tracked through `set_attended` and `send`).
- M3 a FIN consumes one sequence number (`send_nxt` advances when it is sent), and data segments carry `Flags::ACK` only — no PSH, because v1 has no message-boundary semantics for a receiver to push.
- M3 the peer's advertised MSS is ignored (v1 pins MSS 1460): the core stores no `peer_mss`.
- M3 `apps/tcpd/Cargo.toml` differs from the `ipd` shape in one way: `usrlib` is an unconditional dependency (plus the `target_os = "none"` section that adds the `runtime` feature), because the core's host tests consume `usrlib::random::Pcg32`; `ipd` needs no host-visible usrlib.
- M3 the plan's `MockLink` is implemented as a `Harness` in the core's `#[cfg(test)]` module: a mock peer that encodes with the real codec and decodes our output with it, draining `Core::output()` between exchanges. Same role, plan's intent kept.
- M3 the M3 commit ships a placeholder `main.rs` (bind `"TCP"`, print `[TCPD] bound TCP`, sleep): the plan's M3 crate shape is lib plus `test = false` bin, but the daemon body is M5's; the placeholder compiles for both arch surfaces and nothing starts `tcpd` before M5.

### M4 design review (wire change; `design-review` run before code)

Applicable invariants and the code that keeps them true (`docs/architecture/network-and-ip.md`, `docs/architecture/design-review-checklist.md` §1, §2, §5):

- A pushed `UserDataHandle` stays parked per owner until the client's next request — `push_datagram` keeps `hold_push`/`release_neigh_for` untouched; only the recipient choice changes.
- The serve loop retains its accept futures — M4 does not touch the loop shape, only the dispatch arm and the fan-out predicate.
- `protocol/ip` holds numbers and layouts only — `SubscribeProtocol` is a tag plus one byte; the claim *policy* lives in `apps/ipd/src/subscribers.rs`, never in the wire crate.
- Size budget: the new request frame uses 2 of 60 bytes (`frame[0] = SUBSCRIBE_PROTOCOL`, `frame[1] = protocol`, zero tail enforced); the remaining 58 bytes stay free for the next consumer.
- One predicate routes both directions — the `subscribers` predicate routes delivery and the claim table routes release: `drop_connection` frees the claim exactly when the delivery path drops the connection on `ConnectionNotFound`.
- Additive wire: the existing `Subscribe` frame and every existing client are unchanged; `IpError::Claimed = 5` is a new code on an existing enum, decoded by `from_byte`, and `Claimed` maps to `Congested` in `From<IpError> for UnreachableReason` so the mapping stays total.
- Stop-and-ask check: the `protocol/ip` wire change is pre-approved by the maintainer for this plan (`plans/tcpd.md`, "Not changed" paragraph); no other trigger fires (no new dependency, no 486 widening, no invariant break).
- M4 the plan's client tests ask for "a fake transport where the client can be separated"; implemented as function seams rather than a trait: `send_request` takes a sink closure and has no receive in its signature (so "posts no receive" is structural, and the host test counts frames), and `dispatch_push` stays a pure frame→event function the host tests call directly. The `PushDatagram` branch drains a data object through `Syscall` and stays host-untestable; the guest suites cover it.
- M4 `PushUnreachable` keeps reaching every subscriber, claimants included: the plan's "no ICMP" rule is about ICMP datagram pushes, and the unreachable notice is what M5's daemon feeds to `Core::on_unreachable`; today's behaviour is unchanged.
- M5 the plan's daemon "library type" is `Server` in `apps/tcpd/src/server.rs`: pure state plus decision logic over the real `Core`, returning `Action`s (`Bind`, `Reply`, `Data`, `AskStatus`, `Exit`) that `main.rs` executes with `Syscall`. The claim-`Ack` gate lives inside `Server` (the first `Ack` yields `Action::Bind`, later ones are silent), so the gate is host-testable; `main.rs`'s start-up loop simply forwards `ipd` events until the binding appears.
- M5 the `Busy` rule for `Connect` is per owner, not per connection: a second `Connect` while any `Connect` is outstanding for that owner answers `Busy` (a per-connection rule is unenforceable before the id exists). `Send` and `Recv` pendings are per connection, as the plan words it.
- M5 the ISN seed: `seed(now_ms, mac)` is `Pcg32::new(now_ms << 32 | mac low 32 bits LE, mac as u48 LE xor 0x9E37_79B9_7F4A_7C15)` — the "detail of M5" the plan leaves open, pinned by a host test (equal inputs give equal draws, a different MAC or clock gives a different one). The daemon seeds at start with a zero MAC and reseeds from the first `Status`'s MAC while no `Connect` has happened yet: the MAC is only knowable from a `Status`, which follows the bind, and a `Connect` before the first `Status` answers `NotConfigured` anyway (the core has no local address).
- M5 `ConnId` gains `bits()`/`from_bits()` (the wire carries the id as a `u32`), and `Core` gains `owner_of()` (the ownership check the flow-control contract needs — `send`/`recv`/`close`/`abort` never took an owner) and `reseed()` (the first-`Status` reseed above). Every addition has a production caller in `server.rs` or `main.rs`.
- M5 deviation from the plan's dependency line: `tcp-protocol` ships with **no** dependencies in M5 — `wire.rs` uses neither `system` nor `usrlib`, and an unused dependency is a cargo warning on every build — so `xtask/arch-rules.txt` carries `tcp-protocol:` (empty, like `fs-core`) until M6's `client.rs` makes `usrlib` a real dependency. The plan's `tcp-protocol: system usrlib` line returns in that shape only if M6 actually uses both.
- M5 deviation from the plan's placement item: only the `("tcpd", Directory::Srv)` row and the `tcpd` `USER_APPS` entry land in M5 (43 → 44); the `("tcp", Directory::Bin)` row and the `tcp` `USER_APPS` entry land with the crate in M6 (44 → 45). The gate builds every `USER_APPS` entry for x86_32 (`gate_stages` → `build_apps`), so an M5 head naming a crate that does not exist yet could not be green, and the plan's own rule (a rule may not name a crate that is not in the workspace) points the same way.
- M6 `read_timeout`'s answer shape: `Ok(Some(n))` bytes, `Ok(Some(0))` EOF, `Ok(None)` timeout — the plan reserves `None` for the timeout, so EOF rides as `Some(0)`; blocking `read` maps EOF to its `0`.
- M6 the timed-out `Recv` resume is structural, not branch-tested: `next_recv_future` reuses the outstanding posted future and posts a second `Recv` only when none is outstanding (the M4 seam philosophy — the property lives in the signature, not in a test double). The daemon side is pinned by M5's deferred-`Recv` test; the guest race (timeout, then `Close` completing the pending `Recv`) is exercised by M7's `tcp_slirp` run, which reads until the 2 s quiet and closes with the `Recv` outstanding.
- M6 `close`/`abort` wait for exactly one reply (reusing the pending future when one is outstanding): `Ack` answers `Ok`; `Err {BadConnection}` answers `Ok` (the connection is already gone — close is idempotent at the edge); any other failed reply answers `Err`. The companion `Closed {Local}` the daemon sends after the `Ack` may stay in the mailbox: the CLI closes once and exits, and v1 has no explicit stream disconnect (process exit tears the connection down).
- M6 the `tcp` CLI prints the plan's five fixed error lines (`tcp no service`, `tcp not configured`, `tcp refused`, `tcp timed out`, `tcp unreachable`); any other client error prints one line `tcp failed: <debug>`. Received bytes print as UTF-8 text; a chunk that is not valid UTF-8 prints `<binary>` (v1: no multi-byte handling across chunk boundaries).
- M6 `apps/tcp` is lib plus `test = false` bin: the lib holds only the argument parsing (no `usrlib`, so the host tests build), the bin holds the `TcpStream` flow. The `tcp-protocol` dependency is now real (`tcp-protocol: usrlib` in arch-rules); `system` stays off the line because nothing in the crate uses it.
- M7 the connection buffers live on the heap: M3's `RingBuffer` kept its 8 KiB array inline, so `Core`'s `[Option<Connection>; 8]` was ~130 KiB and `main`'s `Daemon` local reserved that frame on a 64 KiB (x86_64) / 48 KiB (x86_32) task stack — the guest triple-faulted within a second of any `tcpd` start, before any claim. `RingBuffer.bytes` is now `Box<[u8; BUFFER_BYTES]>`, the heap placement M0's probe measured ("holds eight 16 KiB allocations at once"); a size test pins `Server` ≤ 2048 B and `Connection` ≤ 256 B so the frame cannot silently grow back.
- M7 a `Connect` that fails `NotConfigured` also emits `Action::AskStatus`: the plan sends `Status` "once per timer wake and at each `Connect`", but M5 only asked after a *successful* connect, so a daemon started before `ip config` answered `NotConfigured` forever (no connection means no timer means no wake). The first CLI attempt answers `tcp not configured`; the harness retry lands on the configured daemon. Pinned by `a_connect_on_an_unconfigured_core_asks_for_a_fresh_status`.
- M7 the daemon pumps `Core::output()` before executing actions (`Daemon::run`): the `Ip` client parks outbound data objects until the next received message, which is only safe when every frame precedes any request whose reply could arrive first — the mailbox is FIFO, so a received reply proves every earlier frame was already drained. M5's order (`[Status request][SYN object][SYN frame]`) let the `Status` reply release the SYN's object before `ipd` drained it: `[IPD] send payload unread` on all six SYN transmissions. Residual, recorded not fixed: an inbound push generated from an unrelated ne2kd event can still race a just-sent object — the pre-existing property of the park-until-next-message pattern the `ip` CLI shares; a lost segment retransmits with a fresh object, so v1 accepts it.
- M7 the `tcp_slirp` test's two `tcp` commands carry a 30 s budget (`TCP_BUDGET`), not 120 s: `run_command` spends the full budget on every attempt whose predicate never matched, so the expected first-attempt `tcp not configured` would otherwise cost two minutes per run.
- Review fix (PR #231 finding 4) supersedes the M5 bullet's "Send and Recv pendings are per connection": a pending `Send` now answers `Busy` to every `Send` of that owner on any connection, and a pending `Recv` to every `Recv` — `OwnerState` holds one slot per kind, so a second same-kind request must not overwrite the first. The check stays per kind, not per owner-across-kinds: the M5 test `a_second_request_of_the_same_kind_answers_busy` (reviewed and passed) pins that a `Send` succeeds while a `Recv` is pending, and blocking the other kind would deadlock a client that reads on one connection and writes on another.
- Review fix (PR #231 finding 3) pins the RST rule the plan left as "per RFC 793": an incoming segment for an unknown four-tuple carrying `ACK` draws a RST with sequence `SEG.ACK` and the RST flag only; without `ACK` it draws sequence 0 and `RST | ACK`. The computed `acknowledgement` field stays in the header (the codec always carries it; a peer ignores it without the ACK flag).

### M5 design review (new wire, new protocol crate; `design-review` run before code)

- The `"TCP"` wire and the `protocol/tcp` crate are pre-approved by the maintainer for this plan; no other stop-and-ask trigger fires.
- Size budget: the largest new frame uses 6 of 60 bytes (`Err`: tag, code, conn u32); every frame keeps its zero tail enforced on decode, the `ip-protocol` house style.
- `protocol/tcp` holds numbers and layouts only: no policy, no mechanism; the flow-control policy lives in `apps/tcpd`.
- One predicate routes both directions in the daemon: the owner map routes replies and `fail_owner` routes forgetting; a failed reply send is the only teardown signal (there is no IPC teardown notice), and it drops the owner's map entry with its connections.
- Pushed-data invariant: a `Data` reply's object stays parked per owner until that owner's next request (`release_neigh_for`'s pattern, `docs/architecture/network-and-ip.md`).
- The daemon loop retains its accept and ipd receive futures across waitset iterations (the serve-loop rule, same shape as `apps/ipd/src/main.rs`).

## Milestones

### M0 — pin the behaviour

Edits:

- `apps/ipd/src/stack.rs`: one new host test, `protocol_6_datagrams_travel_both_ways_at_the_mtu_edge` — a 1480-byte protocol-6 payload (`MAX_IP_DATAGRAM_BYTES - HEADER_BYTES`) sends through `MockDevice` and decodes back with the payload intact, and a 1480-byte protocol-6 datagram arriving on the wire is delivered as `Event::Datagram` (settles Unverified 4: `ipd` carries a full-MTU TCP segment both ways without refusal; the daemon-side cap `MAX_IP_PAYLOAD_BYTES = 1480` equals the stack-side ceiling, so nothing between the two drops it).

Findings:

- **Routing pin (M0 item 2):** today's subscriber routing sits in `Daemon::push_datagram` inside `apps/ipd/src/main.rs`, and the `ipd` bin is `test = false`, so the routing is not host-exercisable as written; the `ipd` lib crate exposes only `arp_cache`, `device` and `stack`. The filter (`subscriber.icmp_kind != KIND_ALL && (protocol != 1 || subscriber.icmp_kind != icmp_kind)`) is therefore pinned for the first time at M4's `subscribers` library type, exactly as the plan anticipated. No production change in M0.

- **Heap measurement (M0 item 3, settles Unverified 3).** Throwaway probe app `hprobe` (not committed; built per arch, staged on the session boot master through a temporary `APP_DIRECTORIES` row, then every trace reverted): it (a) scans single `Syscall::alloc` sizes down from 64 MiB, (b) holds eight 16 KiB allocations at once (the tcpd buffer pattern), (c) drains 4 KiB chunks until `alloc` returns 0. Ran under the harness on both arches (`ROSX_ARCH=<arch> ROSX_KERNEL_ELF=<release kernel> cargo test -p tests-integration --test heap_probe`):

  | arch | largest single allocation | 8 × 16 KiB held | total 4 KiB chunks |
  |---|---|---|---|
  | x86_64 | 67108864 B (64 MiB, first size tried — succeeded) | 8 of 8 | 129507328 B (123.5 MiB) |
  | x86_32 | 67108864 B (64 MiB, first size tried — succeeded) | 8 of 8 | 130281472 B (124.25 MiB) |

  A user daemon can hold the plan's worst case (8 connections × 16 KiB = 128 KiB) roughly a thousand times over on both arches. The connection cap stays at 8; M3 does not lower it. (The x86_32 run printed all three lines and then missed the 180 s prompt window — a throwaway-harness artefact of the probe leaking ~124 MiB before exit, not a measurement failure; the numbers above are its printed output.)

- **usrlib count (M0 item 4):** `cargo test -p usrlib` on this tree: 47 passed (lib target) + 3 passed (second target) + 0 doc-tests — matches the plan's 47 baseline.

Commands and results:

- `cargo test -p ipd` → 41 passed, 0 failed (40 existing + `protocol_6_datagrams_travel_both_ways_at_the_mtu_edge`). Proves the M0.1 pin on unchanged production code.
- `cargo test -p usrlib` → 47 + 3 passed. Proves the baseline the plan records.
- Gate `cargo xtask check` (suite `check`, `--no-quiet`): **PASS, exit=0, head 2a4634d, 49 s**, `DIRTY-TREE` — the dirty tree held exactly the M0 change (the stack test and this log), so the verdict covers the commit content. Log: `target/suite-logs/check.log`.

### M1 — `usrlib::random`

M0 commit: `400b044`.

Edits:

- `usrlib/src/random.rs`: `Pcg32` — caller-owned PCG32 (XSH-RR over the 64-bit LCG, multiplier 6364136223846793005), `new(seed, stream)` following `pcg32_srandom_r` (state 0, `inc = (stream << 1) | 1`, step, add seed, step), `next_u32` and `next_below(bound)` (Lemire rejection; bound 0 answers 0). `pub mod random;` in `usrlib/src/lib.rs`. No global state, no new `unsafe`, u64 integer arithmetic only.

Gate:

- `cargo test -p usrlib` → 52 passed (47 baseline + 5 new), 0 failed. The reference test pins the six published values for `Pcg32::new(42, 54)` (`a15c02b7 7b47f409 ba1d3330 83d2f293 bfa4784b cbed606e`, the same stream upstream `pcg-c` prints), plus the bound-0/1 edges, 10 000 in-range draws covering every value of `next_below(7)`, seed sensitivity and reproducibility. Proves the generator is the standard PCG32 before the core consumes it. `cargo xtask check` is judged at the M1–M3 head, per the plan.

### M2 — `net-protocol::tcp`

M1 commit: `5402533`.

Edits:

- `protocol/net/src/tcp.rs`: the total segment codec — `Flags` (FIN/SYN/RST/PSH/ACK; the URG bit decodes but is masked out), `Segment`/`SegmentSpec`, `decode` (pseudo-header checksum, data offset 5..15, MSS parsed, end-of-list/no-op/unknown length-prefixed options skipped, malformed option an error), `encode` (MSS option only on a SYN, ceiling 1480 bytes over header+payload), `seq_lt`/`seq_le`/`seq_diff` (RFC 1982 wrapping arithmetic), `TcpError`.
- `protocol/net/src/ipv4.rs`: `PROTO_TCP = 6`. `pub mod tcp;` in `protocol/net/src/lib.rs`.

Gate:

- `cargo test -p net-protocol` → 71 passed, 0 failed (60 baseline + 11 new). The new tests pin: the SYN-with-MSS round trip; an odd-payload data segment checksumming and decoding; a flipped payload byte and flipped pseudo-header address bytes each failing with `BadChecksum`; data offsets 0/1/4 refused with `BadOffset`; truncation at every length of a 24-byte SYN erroring without panic; unknown and malformed options (skipped / `BadOption`); the sequence functions agreeing across the 2^32 wrap (including 1000 wrap-point pairs); the 1480-byte ceiling encoding at 1480 and refusing 1481, with and without the MSS option; and a pinned plain-ACK wire image. `cargo xtask check` is judged at the M1–M3 head, per the plan.

### M3 — the TCP core

M2 commit: `9c60777`.

Edits:

- `apps/tcpd/Cargo.toml`: the `ipd` shape (lib plus `test = false` bin), with `usrlib` unconditional so the host tests see `Pcg32` (decision above); `"apps/tcpd"` in the workspace `members`; `tcpd: ip-protocol net-protocol tcp-protocol system usrlib` in `xtask/arch-rules.txt` (the `tcp-protocol` arrow names M5's crate and is inert until it exists; `tcp` and `tcp-protocol` rules land with those crates because a rule may not name a crate that is not in the workspace).
- `apps/tcpd/src/buffer.rs`: `RingBuffer` — fixed 8 KiB arrays, `push`/`pop`/`consume`/`copy_front`/`copy_range`, wrap-safe across the array end, plus 5 host tests.
- `apps/tcpd/src/connection.rs`: `Connection` (state, owner, ports, addresses, the two buffers, the sequence window, FIN bookkeeping, RTO/retransmit and TimeWait fields, `attended`/`last_client_ms`), `State`, `CloseReason`, and the plan's constants (MSS 1460, 8 connections, ephemeral base 49152 span 16384, RTO 1 s capped 8 s, 5 retransmits, TimeWait 30 s, idle reap 300 s).
- `apps/tcpd/src/core.rs`: the state machine — `connect` (ISN and ephemeral port from the generator, SYN out), `on_segment` (decode, four-tuple match, RST rule, SYN-ACK completion with an explicit ACK, ACK processing with send-buffer consumption and `Writable`, in-order delivery with overlap trimming, duplicate ACKs otherwise, FIN delivery to `CloseWait`/EOF), `send`/`recv`/`close`/`abort`/`abort_owner`/`set_attended`, `set_local` (aborts every connection with `Reset`), `on_unreachable`, `tick` (backed-off retransmits — SYN, data, FIN, zero-window probe — TimeWait/LastAck expiry, idle reap), `next_deadline`, and `output()`. Pumping chunks data within the peer window (capped at 4×MSS), sends the FIN once queued data has left the buffer, and arms the stall timer. 21 transcript tests over the mock link assert exact segments: handshake and generator ISN; data both ways; the lost-data and lost-SYN schedules with the +31 s abort; RST-as-Refused and RST-as-Reset; EOF after buffered data; local close through TimeWait to slot release; out-of-order drop and duplicate ACK; overlap trimming; the receive window following the buffer and the zero-window probe; partial send acceptance; the RST to an unknown four-tuple; the ninth connect; `set_local` aborting all; `abort_owner` scoping; the 300 s idle reap; sequence wrap mid-transfer; port selection skipping in-use ports and wrapping; and `next_deadline` tracking the earliest timer.
- `apps/tcpd/src/main.rs`: the placeholder daemon (decision above).

Gate:

- `cargo test -p tcpd` → 26 passed, 0 failed (5 buffer + 21 core transcripts).
- Gate `cargo xtask check` (suite `check-m3`, `--no-quiet`): **PASS, exit=0, head 9c60777, 16 s**, `DIRTY-TREE` — the dirty tree held exactly the M3 change (the crate, the workspace and arch-rules lines, and this log), run twice, the second after the final edit. Log: `target/suite-logs/check-m3.log`. The M1–M3 group gate is judged here, per the plan.

### M4 — the `ipd` protocol claim

M3 commit: `855d6a4` (friction lines `e869452`).

Edits:

- `protocol/ip/src/wire.rs`: `SUBSCRIBE_PROTOCOL = 0x06`; `Request::SubscribeProtocol { protocol }` (`frame[1] = protocol`, zero tail from byte 2 enforced both ways); `IpError::Claimed = 5` with the `from_byte` arm and the `From<IpError> for UnreachableReason` arm (mapped to `Congested`, keeping the mapping total). Tests: the new frame round trips at three protocol values, pins its two-byte image and refuses a dirty tail; opcode 6 left the refused-opcode list and 7 entered it; the error-code totality loop now spans 1..=5; `Claimed` pins in the mapping test and the error-reply round trip.
- `protocol/ip/src/client.rs`: `IpEvent` gains `Ack`, `Status(Status)` and `Error(IpError)`; `dispatch_push` returns them for the matching replies instead of failing them as `ClientError` (`Reply::Neigh` stays a protocol error); `Ip::request_claim(protocol)` and `Ip::request_status()` are send-only — both go through the `send_request` seam, which encodes one frame and hands it to a sink and has no receive in its signature, so "posts no receive" is structural. Four host tests: the three new events decode, unreachable pushes still decode, the send-only path posts exactly the right frames and nothing else, and a sink failure surfaces as `Transport`.
- `apps/ipd/src/subscribers.rs` (new library type, generic over the connection identity): `Subscribers<C>` with `subscribe`, `claim` (second claimant of a claimed protocol gets `Claimed`; the same connection re-claiming is idempotent; a claim creates the entry with `KIND_ALL`), `recipients(protocol, icmp_kind)` (a claimant receives only its protocol and no ICMP; `KIND_ALL` still receives everything), `every`, `drop_connection` (frees the claim) and `is_empty`. Six host tests, including the M0 routing pin now exercisable for the first time: a specific-kind subscriber gets no non-ICMP datagram while `KIND_ALL` does.
- `apps/ipd/src/main.rs`: the `Subscriber` struct is gone; the daemon holds a `Subscribers<UserConnectionHandle>`; a `SubscribeProtocol` dispatch arm answers `Ack` or `Err(Claimed)`; `push_datagram` chooses recipients through the library predicate and drops a connection whose send answers `ConnectionNotFound` (freeing its claim); `push_unreachable` keeps reaching every subscriber and drops dead connections the same way.
- `apps/ip/src/main.rs`: an arm for the three new `IpEvent` variants (ignored by the ping loop).

Gate:

- `cargo test -p ip-protocol` → 22 passed (18 wire + 4 client). `cargo test -p ipd` → 47 passed (41 baseline + 6 subscribers). `cargo test -p ip` compiles with the new arm.
- Gate `cargo xtask check` (suite `check-m4`, `--no-quiet`): **PASS, exit=0, head e869452, 18 s**, `DIRTY-TREE` — the dirty tree held exactly the M4 change. Log: `target/suite-logs/check-m4.log`.
- QEMU (`ip_inject`, `ip_slirp`, `ip_arp_retry`, one test each, by hand per the `qemu-integration-debugging` skill, release kernels rebuilt at `d8132f7`): x86_64 suite `m4-ip-x86_64` **PASS, exit=0, 14 s**; x86_32 suite `m4-ip-x86_32` **PASS, exit=0, 13 s**. Logs: `target/suite-logs/m4-ip-x86_64.log`, `target/suite-logs/m4-ip-x86_32.log`. The existing subscribers (`ip ping` through `KIND_ALL`) keep working beside the new claim path.

### M5 — the `"TCP"` wire and the daemon

M4 commits: `d8132f7` (wire, client, subscribers, daemon wiring), `6c8f620` (evidence log).

Edits:

- `protocol/tcp` (new crate, workspace glob member): `wire.rs` — the 60-byte frame codec. Requests `Connect`/`Send`/`Recv`/`Close`/`Abort` (tags `0x01`–`0x05`), replies `Connected`/`Sent`/`Data`/`Closed`/`Ack`/`Err` (tags `0x10`–`0x15`), `Reason` and `ErrCode` with total `from_code` maps, zero tails enforced on every decode, the `Data` length-0↔token-0 coupling, and `SERVICE_NAME = "TCP"`. Seven host tests: tag constants pinned and disjoint, code totality, request and reply round trips, pinned field offsets with zero tails, dirty tails/unknown tags/bad ranges refused, and a bit-flip sweep over the first 11 bytes of four frame kinds that never panics. The crate ships dependency-free in M5 (decision above); `xtask/arch-rules.txt` carries `tcp-protocol:`.
- `apps/tcpd/src/core.rs`: `ConnId::bits()`/`from_bits()`, `Core::owner_of()` (generation-checked owner lookup) and `Core::reseed()` — the three additions the daemon needs (decisions above). No behaviour change; the 26 M3 tests still pass untouched.
- `apps/tcpd/src/server.rs` (new library type): `Server` — the request-handling logic factored out of the daemon so deferred replies are host-testable against the real core. `on_connect`/`on_send`/`on_recv`/`on_close`/`on_abort` (owner, connection bits, payload/max, `now_ms`), `on_ip_event` (`Datagram` feeds the core only for protocol 6, `Unreachable` aborts, the first `Ack` yields `Action::Bind`, `Status` reseeds-then-`set_local`s, `Error(Claimed)` yields `Action::Exit`), `on_timer` (`tick` then the per-wake `AskStatus`), `fail_owner` (`abort_owner` plus forgetting the owner's pendings), `output()`/`next_deadline()` proxies. Flow control per the contract: one outstanding `Connect` per owner and one `Send`/`Recv` per connection (a second answers `Busy`); a `Send` with no room parks the drained payload (≤ 4096 bytes) and is answered `Sent {accepted}` on the `Writable` notice; a `Recv` on an empty buffer parks and is answered by the `Readable` notice (`Data`, or `Data` length 0 on EOF); `Close`/`Abort` answer `Ack` at once and complete the connection's pendings with `Closed {Local}`; a foreign or unknown connection id answers `BadConnection`; the attended flag follows the owner's pending set. Fourteen host tests over mock peer segments: the handshake answering `Connected`; a deferred `Recv` answered with data; `Recv` on EOF answering length 0; a `Send` deferred on a full buffer then answered; `Busy` for a second request of each kind; foreign ids answering `BadConnection`; `Close` completing pendings; `fail_owner` aborting and forgetting; one event stream dispatching a `Status` amid pushes by tag; a lost `Status` tolerated across two wakes; a new-address `Status` aborting every connection; `Connect` using the cached address; the claim-`Ack` gate; and the seed mix pinned to its inputs.
- `apps/tcpd/src/main.rs`: the daemon, replacing the M3 placeholder — `ipd` connect, `request_claim(6)`, the start-up loop forwarding `ipd` events until `Action::Bind` (bind `"TCP"`, print `[TCPD] bound TCP`, first `request_status`), then the serve loop: one waitset over the accept future, the single `ipd` receive future and the armed timers, every future retained across iterations (the serve-loop rule); each wake feeds `Core::tick`, runs the actions, re-asks `Status` (loss-tolerant), drains `Core::output()` through `send_ip`, and re-arms one timer per earliest deadline. Replies go to the owner's remembered connection; a `Data` reply writes its object, parks it per owner until that owner's next request (`hold`/`release_held`, 32 deep, the `ipd` pattern); a failed reply send calls `fail_owner` and forgets the owner. The blocking `Ip::status()` is not used (its `transact` would post a second receive), per the plan.
- `apps/tcpd/Cargo.toml`: `ip-protocol` and `tcp-protocol` dependencies (the arch-rules line already allowed both).
- `system/src/boot_disk.rs`: `("tcpd", Directory::Srv)` (43 → 44; `tcpd` in `srv_taxonomy_is_pinned`; the count test renamed to `table_carries_forty_four_apps_with_unique_names`). The `tcp` row lands with M6's crate (decision above).
- `xtask/src/arch.rs`: `tcpd` in `USER_APPS` (43 → 44), so the gate builds it for x86_32.

Gate:

- `cargo test -p tcpd` → 40 passed, 0 failed (5 buffer + 21 core + 14 server). `cargo test -p tcp-protocol` → 7 passed, 0 failed. `cargo test -p system` → 129 passed, 0 failed (the placement table). Both new-app bins build for both user targets (`rosx-i486-user`, `rosx-user`).
- Gate `cargo xtask check` (suite `check-m5`, `--no-quiet`): **PASS, exit=0, head 6c8f620, 34 s**, `DIRTY-TREE` — the dirty tree held exactly the M5 change. Log: `target/suite-logs/check-m5.log`.

### M6 — `TcpStream` and the `tcp` CLI

M5 commit: `f2e4222`.

Edits:

- `protocol/tcp/src/client.rs`: the wrapper — `Tcp::connect_service()` (fifty attempts at the `"TCP"` binding, then `NoService`), `TcpStream::connect(address, port)` (one `Connect` request, answered `Connected` or a failed reply mapped through `From<Reason>`/`From<ErrCode>` into `TcpClientError`), `write` (loops `Send` requests of at most 4096 bytes through the `write_chunks` seam, retrying the remainder after a partial accept, returning the total), `read` (0 is EOF), `read_timeout` (a waitset over the `Recv` reply future and one `TimerStart`; on the timer the `Recv` stays outstanding inside the stream and the next read resumes it — decisions above), `close`/`abort` (one reply waited, `BadConnection` answering `Ok`). Outbound `Send` data objects park until the next received reply, the `Ip` client's pattern; a `Data` reply's object is drained by token and released. Five host tests over the seams: the two error mappings total, `outcome` classifying every reply kind, the write loop chunking at 4096, the partial-accept retry, and the stalled-chunk/stall-error/empty-data edges. The wait and drain paths ride `Syscall` and are proven at M7.
- `apps/tcp` (new crate, workspace member): `lib.rs` — `parse_arguments` for `tcp <ip> <port> [text]` (dotted quad, port 1..=65535, at most one text word; five host tests cover the shapes, the bad addresses, the bad ports and the usage line) and `USAGE`; `main.rs` — connect, write `text` plus `"\r\n"` when given, print received bytes until EOF or 2 s of quiet (`read_timeout`), close; errors print the one line from the decision above. `Cargo.toml` is the lib plus `test = false` bin shape with `usrlib`/`tcp-protocol` under the `target_os = "none"` section.
- `system/src/boot_disk.rs`: `("tcp", Directory::Bin)` (44 → 45; `tcp` in `bin_taxonomy_is_pinned`; the count test renamed to `table_carries_forty_five_apps_with_unique_names`).
- `xtask/src/arch.rs`: `tcp` in `USER_APPS` (44 → 45). `xtask/arch-rules.txt`: `tcp: tcp-protocol usrlib` and `tcp-protocol: usrlib` (the dependency is real now).

Gate:

- `cargo test -p tcp` → 5 passed; `cargo test -p tcp-protocol` → 12 passed (7 wire + 5 client); `cargo test -p system` → 129 passed; `cargo test -p tcpd` → 40 passed. Both new-app bins build for both user targets.
- Gate `cargo xtask check` (suite `check-m6`, `--no-quiet`): **PASS, exit=0, head f2e4222, 32 s**, `DIRTY-TREE` — the dirty tree held exactly the M6 change. This is the M4–M6 group gate, judged on the group's head per the plan. Log: `target/suite-logs/check-m6.log`.

### M7 — the slirp proof

M6 commit: `bdd0a61`.

`design-review` before the commit: no wire, dependency, floor or invariant change in M7 (`protocol/` and `system/` untouched; the branch-wide `Cargo.toml` diff entry was reviewed at M5); checklist §1, §2, §5, §7 apply and the decisions above carry the answers.

Edits:

- `tests-integration/src/shared.rs`: `start_tcpd(session)` beside `start_ipd` (`start_service(session, "/srv/tcpd", "[TCPD] bound TCP")`).
- `tests-integration/tests/tcp_slirp.rs`: one test. A host `TcpListener` on `127.0.0.1:0` whose thread accepts one connection, reads one line and answers `echo: <line>` then closes; a second listener is bound and dropped to name a port nothing listens on. The test boots `spawn_ne2k_pci`, starts `ipd` and `tcpd`, configures `10.0.2.15/24 gw 10.0.2.2`, runs `tcp 10.0.2.2 <port> hello-tcpd` and asserts the output contains `echo: hello-tcpd` and the host thread saw exactly `hello-tcpd`; then `ip ping 10.0.2.2 2` still reports `2 received` while `tcpd` holds the protocol 6 claim; then `tcp 10.0.2.2 <closed port> probe` prints `tcp refused`.
- `apps/tcpd/src/buffer.rs`: `RingBuffer.bytes` is `Box<[u8; BUFFER_BYTES]>` (the stack-overflow fix, decision above).
- `apps/tcpd/src/server.rs`: the `NotConfigured`-refresh action (decision above) plus the two new host tests (the refresh, the size pins).
- `apps/tcpd/src/main.rs`: `Daemon::run` pumps `Core::output()` before executing its actions (the drain-order fix, decision above).

Settlements:

- **Unverified 1 settled:** guest TCP to `10.0.2.2` reaches a listener bound to `127.0.0.1` on the host — slirp's host-loopback alias works as-is; the `guestfwd` fallback is not needed. Proven on both arches by `tcp_slirp` (the host thread saw `hello-tcpd` and echoed it back through the guest stack).
- **Unverified 2 settled:** slirp answers a guest SYN to a closed host port with a RST — `tcp refused` prints on both arches; the case stays.
- The claim neither starves nor steals ICMP: `ip ping 10.0.2.2 2` reports `2 received` in the same run, with `tcpd` bound and holding the claim, on both arches.

Gate:

- `cargo test -p tcpd` → 42 passed, 0 failed (40 prior + the refresh test + the size pins).
- Suite `m7-int-x86_64` (`tcp_slirp`, `ip_slirp`, `ip_arp_retry`, `--no-quiet`): **PASS, exit=0, head dcfd805, 47 s**, `DIRTY-TREE` — the dirty tree held exactly the M7 change. Log: `target/suite-logs/m7-int-x86_64.log`.
- Suite `m7-int-x86_32` (same three targets): **PASS, exit=0, head dcfd805, 46 s**, `DIRTY-TREE`. Log: `target/suite-logs/m7-int-x86_32.log`.
- Gate `cargo xtask check` (suite `check-m7`, `--no-quiet`): **PASS, exit=0, head dcfd805, 16 s**, `DIRTY-TREE`. Log: `target/suite-logs/check-m7.log`.

### M8 — documentation

M7 commits: `98b7a37` (code), `0f0d8db` (log).

Edits:

- `docs/architecture/network-and-ip.md`: the invariants gain the L4 line (`tcpd`, the single TCP authority above `ipd`, reaching the wire only through the protocol-6 claim); the manual-configuration invariant and the IP paragraph drop TCP from the non-goal list (UDP, fragmentation, multicast and IPv6 stay); a TCP architecture paragraph lands after the IP paragraph — layers, the claim and its routing, the core's pinned rules (8 connections, heap ring buffers, MSS 1460, the +1/3/7/15/23 s schedule with the +31 s abort, TIME_WAIT, idle reap, PCG32 ISN), the loss-tolerant `Status` refresh including the `NotConfigured` case, the wire's deferred replies, the frames-before-requests drain order, and the `tcp_slirp` proof on both arches.

The grep gate: `grep -rn "TCP" docs AGENTS.md README.md` leaves only the plan's own records — the out-of-scope `docs/todo/tcp*` and `telnet*` files, the two `docs/decisions/tcpd-*`/`isn-*` records, and the new paragraph itself. `ipc-and-futures.md` and `exit-status-and-ownership.md` carry no TCP or "ipd is the only IP-facing daemon" claim (checked); `AGENTS.md`'s invariants-index line names `ne2kd`/`ipd` and is not made false by L4 (and editing it needs approval anyway).

Gate:

- Gate `cargo xtask check` (suite `check-m8`, `--no-quiet`): **PASS, exit=0, head 0f0d8db, 16 s**, `DIRTY-TREE` — the dirty tree held exactly the doc change. Log: `target/suite-logs/check-m8.log`.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

- Suite `verify-m7-final` (`cargo xtask verify`, quiet host, `--no-quiet`): **PASS, exit=0, head d59b2e5, 446 s** — the gate, both arches' builds and full integration (230 `test result: ok`, 0 failed, `tcp_slirp` among them on both arches) and the boot-test (26 checkpoints, 0 failures), on the clean final head. Log: `target/suite-logs/verify-m7-final.log`.

### Review fixes — PR #231, four required findings

The reviewer's summary review and four inline comments (all in `apps/tcpd`), addressed as instructed:

1. **Data plus FIN in one segment** (`core.rs`): `deliver` ran every FIN-flagged segment to `deliver_fin` before reading the payload, and `deliver_fin` placed the FIN at `sequence`, dropping the payload of a segment that carries data and the FIN together. `deliver` now runs the payload path first (the same trim logic), then `deliver_fin` checks the FIN at `sequence + payload.len()` against `rcv_nxt`; the `Established` branch pushes `Readable` only when the payload path did not. A data+FIN in `SynSent` or a stale data+FIN still lands in the existing ack-and-drop paths before the FIN is read. New test `data_and_fin_in_one_segment_deliver_both` (transcript: data, then `Data` + `Eof` from `recv`, final ACK covers data + FIN).
2. **`peer_window` never updated after the SYN-ACK** (`core.rs`): `acknowledge` now stores `segment.window` on every accepted segment — including the no-progress pure ACK (`ack == send_una`), which is exactly how a zero-window release frees the sender; an ACK beyond `send_nxt` is still ignored. `handle_known` already pumps after `acknowledge`, so the release sends in the same call. New test `the_peer_window_tracks_every_accepted_segment`: SYN-ACK window 64 holds a 1 000-byte send at 64 bytes on the wire; a non-progressing ACK with window 4 096 releases the remaining 936.
3. **RST for an unknown four-tuple** (`core.rs`): `answer_unknown` branches on the incoming `Flags::ACK` — with it, sequence `SEG.ACK` and RST only; without it, sequence 0 and `RST | ACK` (RFC 793). The existing test's input carries `ACK`, so its ack field became 777 to make the sequence distinguishable, and now asserts RST-without-ACK at sequence 777; the new `an_unknown_segment_without_ack_draws_a_rst_with_zero_sequence` covers the other branch.
4. **One pending slot per owner, one check per kind** (`server.rs`): the `Busy` checks compared only the same connection number, so a second `Send`/`Recv` from the same owner on another connection overwrote the pending slot and the first request never got a reply. Both checks now reject when the owner has a pending slot of the same kind on any connection (decision above). New test `a_pending_request_blocks_the_same_kind_on_another_connection` establishes two connections for one owner and pins both kinds.
5. **Data+FIN on a detached connection** (`core.rs`, second review round): after `close` the slot is detached, and `deliver`'s early return acknowledged the old `rcv_nxt` without reading the FIN flag — a peer's data-plus-FIN never left `FinWait2` and the connection never reached `TimeWait` while the peer retransmitted. The early path now processes the FIN after acknowledging: the payload is discarded (when the segment starts at or before `rcv_nxt` and the FIN sits at or past it, `rcv_nxt` advances to the FIN), then `deliver_fin` runs its position check as usual; a stale duplicate or an out-of-order segment still only re-acknowledges. New test `data_and_fin_on_a_detached_connection_still_reaches_time_wait` (close, ACK our FIN, then data+FIN: the ACK covers data+FIN+1 and `next_deadline` is the 30 s TimeWait).

Gate:

- `cargo test -p tcpd` → 46 passed, 0 failed (42 prior + 4 new).
- Gate `cargo xtask check` (suite `check-m7-fix`, `--no-quiet`): **PASS, exit=0, head b7d5d58, 18 s**, `DIRTY-TREE` — the dirty tree held exactly the review-fix change. Log: `target/suite-logs/check-m7-fix.log`.
- Behaviour change in the core, so the M7 guest proof re-ran on both arches after rebuilding the boot disks (by hand, `--test-threads=1`): `tcp_slirp` **ok** on x86_64 (35.9 s) and **ok** on x86_32 (35.8 s), against kernels rebuilt from this tree.
- Suite `verify-review-fixes` (`cargo xtask verify`, quiet host, `--no-quiet`): **PASS, exit=0, head a01d0df, 440 s** — the gate, both arches' builds and full integration (230 `test result: ok`, 0 failed) and the boot-test (26 checkpoints, 0 failures), on the clean review-fix head. Log: `target/suite-logs/verify-review-fixes.log`. This supersedes `verify-m7-final` as the merge evidence.

### Review fixes, second round — one more required finding

Finding 5 (data+FIN on a detached connection) arrived after the first fix round pushed. Fixed above; evidence:

- `cargo test -p tcpd` → 47 passed, 0 failed (46 prior + 1 new).
- Gate `cargo xtask check` (suite `check-review-fix2`, `--no-quiet`): **PASS, exit=0, head 3111859, 17 s**, `DIRTY-TREE`. Log: `target/suite-logs/check-review-fix2.log`.
- Core behaviour changed again, so `tcp_slirp` re-ran by hand on both arches after rebuilding the boot disks: **ok** on x86_64 (35.8 s) and **ok** on x86_32 (36.2 s).
- Suite `verify-review-fix2` (`cargo xtask verify`, quiet host, `--no-quiet`): **PASS, exit=0, head 86ab9fb, 442 s** — the gate, both arches' builds and full integration (230 `test result: ok`, 0 failed) and the boot-test (26 checkpoints, 0 failures), on the clean second-round head. Log: `target/suite-logs/verify-review-fix2.log`. This supersedes `verify-review-fixes` as the merge evidence.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | throwaway probe app named heapprobe (9 chars) staged onto the FAT volume hid behind an LFN entry the FAT engine skips, so the shell answered Unknown command; renamed to hprobe (fits 8.3); the harness copy path has no 8.3 name check (xtask's require_names_fit_8_3 covers only USER_APPS) | ENV-TRAP | two failed QEMU runs (~6 min)
M0 | first cold-build script used arch/x86_64/rosx-user.json (the tests-integration facts strings read relative to arch/); cargo rejected the path; correct paths are arch/x86/x86_64/rosx-user.json and arch/x86/x86_32/rosx-i486-user.json | ENV-TRAP | one failed launch
M1 | first M1 commit failed check-style: random.rs was written without a final newline; appended and recommitted | TASK | one failed gated commit
M2 | first net-protocol test run failed 4 of 11 new tests: seq_lt formula inverted vs RFC 1982, hand-built header missing the urgent-pointer bytes, option length/value byte mismatches and a missing 4-byte pad in the test fixtures — all caught by the tests themselves on the first run | TASK | one failed test run (~1 min)
M3 | the pre-checkpoint core.rs draft never compiled: borrow-checker conflicts across every slot loop, a missing FIN-send path, and a u16 overflow in the ephemeral-port wrap; rewrote the file coherently instead of patching | TASK | one full rewrite (~30 min)
M3 | two RingBuffer tests were born with wrong expectations (free space 4 not 96; a pop that cannot cross the wrap it claims to test); fixed the tests, not the buffer | TASK | one failed test run
M3 | send_fin never advanced send_nxt, so a FIN did not consume its sequence number and every FIN ack was refused as out of window; three transcript tests caught it on the first run | TASK | one failed test run
M4 | the first subscribers predicate inverted the existing skip filter (wrote protocol != 1 where the pin is protocol == 1), and two test expectations ignored entry order and KIND_ALL's reach; the tests caught all three on the first run | TASK | one failed test run
M5 | protocol/tcp was drafted with the plan's system+usrlib dependency line, but wire.rs uses neither and cargo warned on every build; the crate ships dependency-free and the line returns with M6's client | TASK | one revision before first compile
M5 | server.rs first compile had six errors (two double-borrow apply(core.x()) sites, a 6-byte mac read as u64, on_abort missing now_ms, closure reference compares); fixed in two rounds | TASK | one failed test run
M5 | the deferred-send test ACKed 8192 bytes in one segment though the peer window was 4096, so the ACK was out of window and the test failed; the test learned the window, not the core | TASK | one failed test run
M5 | suite.sh was invoked with --no-quiet after the suite name, so the flag became the command and the suite exited 127 before running; flags precede the name | ENV-TRAP | one wasted suite launch
M6 | parse_arguments indexed requested[1] behind only a len>3 guard and panicked on a one-argument call; the test caught it on the first run | TASK | one failed test run
M6 | the CLI used core::str::from_utf8_lossy, which lives in alloc, not core; one compile error before the match fallback | TASK | one compile error
M7 | the first real `tcpd` run triple-faulted the guest: M3 left ~130 KiB of connection state (8 slots x two 8 KiB ring buffers) inline in `main`'s stack frame against 64/48 KiB task stacks, so the frame alone overflowed before any syscall; host tests could not see it (8 MiB host stacks); diagnosed with a throwaway debug test that captured QEMU's exit status (0 under `-no-reboot` = guest reset); fixed by boxing the ring buffers | TASK | three failed QEMU runs plus four debug-test iterations (~40 min)
M7 | the daemon answered `NotConfigured` forever when started before `ip config`: Status was only asked after a successful connect and an idle daemon never wakes; the plan's "at each Connect" rule now also fires on the failed path | TASK | one failed QEMU run (~10 min)
M7 | ipd logged `[IPD] send payload unread` for every SYN transmission: the daemon sent the Status request before the SYN frame, so the Status reply released the SYN's parked data object before ipd drained it; `run()` now pumps output before actions | TASK | one failed QEMU run (~15 min)
M7 | `run_command` spends its whole budget on every attempt whose predicate never matched, so a success-only predicate turned the expected first-attempt `tcp not configured` into a 120 s stall per attempt; the tcp commands got a 30 s budget | ENV-TRAP | one slow failed run (~11 min)
M7 | the M7 commit failed check-style on a missing final newline (the write tool dropped it); the retry used `git commit --amend`, but the failed commit had never been created, so the amend rewrote the already-pushed dcfd805 with the M7 code; recovered with `git reset --soft dcfd805` and two clean commits — check the log before amending after a hook failure | TASK | one history rewrite, undone, no push
review | the restructured `deliver` pushed the payload's `Readable` after the FIN dispatch, so a data+FIN segment notified nobody, and the window test summed a drained `received()` tail as if it accumulated; both new tests caught it on the first run and the fix moved the push before the FIN branch | TASK | one failed test run
