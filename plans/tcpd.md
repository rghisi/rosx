# tcpd — a TCP client daemon between ipd and applications

> **Status:** planned (2026-12-18). Written against `main@d68d2c3`. Nothing in this plan is built yet.
> **Origin:** the stack ends at IP: `ipd` carries ARP, IPv4 and ICMP, and `docs/architecture/network-and-ip.md` names TCP a non-goal. The goal behind this plan is a `telnet`-style client that connects to any TCP server and exchanges text. `plans/waitable-timer.md` (merged) gave daemons a timer they can wait on beside IPC, which TCP retransmission needs. `plans/ipd-plan.md` §1 recorded the warning that TCP must not be smuggled into `ipd`; this plan puts it in its own daemon, `tcpd`, as the L4 authority above `ipd`.
> **Evidence base:** `protocol/ip/src/{wire,client}.rs`, `apps/ipd/src/{main,stack,arp_cache}.rs`, `protocol/net/src/{lib,ipv4}.rs`, `usrlib/src/{lib,syscall,input}.rs`, `kernel/src/ipc/data_manager.rs` (budget constants), `kernel/src/future/waitset.rs` (`WAITSET_CHILD_CAPACITY`), `system/src/boot_disk.rs`, `xtask/src/arch.rs`, `xtask/arch-rules.txt`, `tests-integration/src/{qemu,shared}.rs`, `tests-integration/tests/{ip_slirp,ip_arp_retry}.rs`, `docs/architecture/{network-and-ip,ipc-and-futures,exit-status-and-ownership,486-baseline,design-review-checklist}.md`, `docs/decisions/service-provisioning-and-consumer-launch.md`, `plans/waitable-timer.md` and its evidence log.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first. Run the `design-review` skill before M4 and M5 (wire formats) and again before each commit that touches a trait boundary.

## Goal

A. `usrlib::random::Pcg32`: the standard PCG32 (XSH-RR) generator with caller-owned state, `next_u32` and `next_below(bound)`.
B. `net-protocol::tcp`: a total TCP segment codec with the pseudo-header checksum and the MSS option, plus wrap-safe sequence arithmetic.
C. `apps/tcpd`: a host-tested TCP core (active open only) and the daemon around it. The core owns the state machine, buffers, retransmission and ISN/port selection; the daemon owns IPC, timers and client bookkeeping.
D. `ipd` gains a protocol claim, so `tcpd` receives only protocol 6.
E. A `"TCP"` binding and its wire crate `protocol/tcp` (`tcp-protocol`: `wire.rs` plus a `client.rs` with `TcpStream`), and a small `tcp` CLI as the wrapper's first production caller and the proof's guest client.
F. A QEMU proof on both arches: the guest `tcp` CLI connects through slirp to a host listener, sends text and prints the echo.

Not changed: the kernel, the syscall surface, `system`'s ABI (one table row each for `tcpd` and `tcp` in `system/src/boot_disk.rs`, no layout), the boot plan (`tcpd` starts by hand, like `ipd`), the 486 floor, new `unsafe`. Three wire and workspace additions are approved by the maintainer for this plan: `SubscribeProtocol` and `IpError::Claimed` in `protocol/ip`, and the new `protocol/tcp` crate.

Scope boundaries (v1): active open only (no listen), IPv4, MSS 1460, no TCP options beyond MSS, out-of-order segments dropped, no fragmentation, no Nagle, no delayed ACK, no keep-alive, no URG.

## Today

- **No L4.** `net-protocol::ipv4` defines `PROTO_ICMP = 1` only (`protocol/net/src/ipv4.rs:10`). There is no `tcp` module. `ipd`'s `on_ipv4` hands every non-fragment datagram addressed to its address to the subscribers (`apps/ipd/src/stack.rs`, `on_ipv4`).
- **Subscribers.** `ip_wire::SUBSCRIBE = 0x04` carries `icmp_kind` in `frame[1]` (`protocol/ip/src/wire.rs:17`, `Request::Subscribe`). In `Daemon::push_datagram` (`apps/ipd/src/main.rs`, around lines 255 to 270) a subscriber whose `icmp_kind != KIND_ALL` receives only ICMP of that kind (`protocol != 1 || subscriber.icmp_kind != icmp_kind` skips it). A `KIND_ALL` (255) subscriber receives every datagram of every protocol. There is no way to ask for protocol 6 alone.
- **Pushed data.** A datagram reaches a subscriber as a data object plus a `PushDatagram {source, protocol, token, length}` notice; `ipd` parks the handle in `push_held` until the owner's next request (`hold_push`, `release_neigh_for`). Payload cap `MAX_IP_PAYLOAD_BYTES = 1480`; `ipd` refuses fragmentation.
- **Sending.** `Request::SendIp {destination, protocol, token, length}` takes a data object; `ipd` fills the source address from its configuration and returns **no reply** (`dispatch` returns `None`). `IpError`: `NotConfigured = 1`, `NoRoute = 2`, `Oversize = 3`, `Congested = 4`, `Protocol = 255` (`wire.rs:28-34`).
- **The `Ip` client** (`protocol/ip/src/client.rs`): `status`, `configure`, `neighbours`, `subscribe`, `send_ip` (writes the data object, sends the request, parks the object until the next received message), `receive_future` / `consume_receive` (the async pair), and `transact` (blocking: sends, posts a receive, waits). `consume_receive` decodes only `PushDatagram` and `PushUnreachable`; any other reply is `ClientError::Protocol`. `Status` carries the address, prefix, gateway, MAC and counters.
- **Waitsets and timers.** `TimerStart` is a waitable leaf (`plans/waitable-timer.md`, merged): expiry is a multiple of the 10 ms tick, rounded up. `ipd`'s loop keeps its accept and NE2K receive futures across iterations, arms one timer per earliest deadline and ignores stale firings. `WAITSET_CHILD_CAPACITY = 16`.
- **Data objects:** `MAX_DATA_BYTES = 64 KiB`, `DATA_BUDGET_BYTES = 256 KiB` outstanding per writer task, mailbox depth 32 (`kernel/src/ipc/{data_manager,mailbox}.rs`).
- **No teardown notice:** a closed IPC connection is visible only as a failed send (`docs/architecture/exit-status-and-ownership.md`).
- **Placement tables.** `system/src/boot_disk.rs` maps each app to a directory (`("ipd", Directory::Srv)`, `("ip", Directory::Bin)`) and pins the `/srv` set in `srv_taxonomy_is_pinned`; `xtask/src/arch.rs:9` has `USER_APPS: [&str; 43]`; `xtask/arch-rules.txt` lists each crate's allowed dependencies; `Cargo.toml` lists each app explicitly (`protocol/*` is a glob).
- **Harness:** `QemuSession::spawn_ne2k_pci()` attaches a `user` netdev (`tests-integration/src/qemu.rs:121`); `shared::start_service(session, program, ready)` starts a service with `&` and waits for its ready line (`shared.rs:16`); `ip_slirp.rs` is the template (`ip config 10.0.2.15/24 gw 10.0.2.2`).
- **PCG32:** a Python implementation of the published algorithm, seed 42 stream 54, prints `a15c02b7 7b47f409 ba1d3330 83d2f293 bfa4784b cbed606e`; upstream `pcg-c` `test-high/expected/check-pcg32.out` prints the same six values (compared 2026-12-18).
- `cargo test -p usrlib` runs host tests (47 passed on `main@d68d2c3`).

**Unverified:** (each settled at the named milestone)
1. Guest TCP to `10.0.2.2` reaches a listener bound to `127.0.0.1` on the host (slirp's host-loopback alias). Settled at M7; the fallback is a `guestfwd` rule on the netdev.
2. Slirp answers a guest SYN to a closed host port with a RST, so a refused-connection test is possible. Settled at M7; drop that test if not.
3. How much heap a user daemon can allocate on x86_32 (the plan budgets about 130 KiB worst case: 8 connections × 16 KiB buffers plus bookkeeping). Settled at M0.
4. That `ipd` forwards a TCP segment of exactly 1480 payload bytes both ways without refusal (`MAX_IP_PAYLOAD_BYTES`, `MAX_IP_DATAGRAM_BYTES = 1500`). Settled at M0 by a unit test over `Stack`.
5. That a timed-out client read can leave its `Recv` outstanding and resume it later without a second request (design in M6). Settled by M5's daemon tests and M6's wrapper tests.

## Design

### Layers

```
app / tcp CLI ──"TCP"──▶ tcpd ──"IP" (one connection)──▶ ipd ──▶ ne2kd
 TcpStream                core + daemon        claim protocol 6
```

Dependency arrows (`xtask/arch-rules.txt` gets one line per new crate; all point down):
`tcp-protocol: system usrlib`; `tcpd: ip-protocol net-protocol tcp-protocol system usrlib`; `tcp: tcp-protocol usrlib`. `net-protocol` and `ip-protocol` keep their lines.

### `usrlib::random`

```text
pub struct Pcg32 { state: u64, inc: u64 }
Pcg32::new(seed: u64, stream: u64) -> Pcg32     // pcg32_srandom_r: state=0; inc=(stream<<1)|1; step; state+=seed; step
Pcg32::next_u32(&mut self) -> u32               // XSH-RR output over the 64-bit LCG (multiplier 6364136223846793005)
Pcg32::next_below(&mut self, bound: u32) -> u32 // rejection sampling: threshold = bound.wrapping_neg() % bound; a bound of 0 returns 0
```

No global state: the 486 baseline allows atomics of at most 32 bits and forbids FP, and the generator needs only `u64` multiply, shift and rotate. The caller owns each generator.

### `net-protocol::tcp`

- `ipv4::PROTO_TCP = 6`.
- `Flags` (`FIN`, `SYN`, `RST`, `PSH`, `ACK`; the URG bit decodes but is ignored).
- `Segment<'a> { source_port, destination_port, sequence, acknowledgement, flags, window, mss: Option<u16>, payload }`.
- `decode(source: [u8;4], destination: [u8;4], bytes: &[u8]) -> Result<Segment, TcpError>`: verifies the pseudo-header checksum, the data offset (5 to 15 words) and the options (MSS parsed; end-of-list, no-op and unknown length-prefixed options skipped; a malformed option is an error). Total: no input panics.
- `encode(source, destination, &SegmentSpec, &mut Vec<u8>) -> Result<(), TcpError>`: header, an MSS option only on SYN, payload, checksum. The segment never exceeds 1480 bytes.
- Sequence arithmetic as free functions (`seq_lt`, `seq_le`, `seq_diff`) using wrapping subtraction, so wrap-around at 2^32 is pinned by tests.
- `TcpError { TooShort, BadOffset, BadChecksum, BadOption, Oversize }`.

### The TCP core (`apps/tcpd`, lib crate, bin has `test = false` like `ipd`)

Modules: `buffer` (fixed ring buffers, 8 KiB send, 8 KiB receive), `connection` (one TCP control block), `core` (table, demux, ports, ISN, timers). Everything takes `now_ms` as a parameter.

- **Shape.** `Core::new(rng: Pcg32)`; `set_local(Option<[u8;4]>)`; `connect(owner, remote, port, now_ms) -> Result<ConnId, ConnectError>`; `on_segment(source, bytes, now_ms) -> Vec<Notice>`; `on_unreachable(destination)`; `send(id, &[u8]) -> usize` (accepted); `recv(id, max) -> Recv` (`Data(Vec)`, `Empty`, `Eof`, `Failed(reason)`); `close(id)`; `abort(id)`; `abort_owner(owner)`; `tick(now_ms) -> Vec<Notice>`; `next_deadline() -> Option<u64>`; `output()` drains `(destination, segment bytes)` for the daemon to send. `Notice` is `Connected`, `Readable`, `Writable`, `Closed(reason)` per `ConnId`.
- **ConnId** is an opaque `u32` (slot index and generation); a stale id answers `BadConnection`.
- **States:** `SynSent`, `Established`, `FinWait1`, `FinWait2`, `Closing`, `TimeWait`, `CloseWait`, `LastAck`. No `Listen` or `SynReceived`; a SYN without ACK arriving in `SynSent` (simultaneous open) is dropped.
- **Receive.** In-order only: `seq == rcv_nxt` is accepted up to the free window; an overlap with already-acked data is trimmed; a segment ahead of `rcv_nxt` is dropped and answered with a duplicate ACK. The advertised window is the free receive buffer space. Every data segment is ACKed at once.
- **Send.** The send buffer holds unacked and unsent bytes. The window used is `min(peer window, 4 × MSS)`. Segments are `MSS` bytes; a short tail goes out immediately (no Nagle). A zero peer window is probed at the retransmit interval.
- **Retransmission.** One timer per connection: initial RTO 1000 ms, doubled on each expiry up to 8000 ms, the oldest unacked segment (or SYN or FIN) retransmitted, the connection aborted after 5 retransmissions (`Closed(Timeout)`). Connect uses the same schedule. The timer restarts on a new ACK.
- **Close.** `close` sends FIN after queued data and the client's id dies; the core finishes the handshake in the background and frees the slot. Received data after `close` is discarded. `TimeWait` lasts 30 s.
- **RST.** A RST in a plausible window aborts the connection (`Closed(Reset)`); a non-RST segment for an unknown four-tuple is answered with a RST per RFC 793.
- **Ports and ISN.** Ephemeral port starts at `49152 + rng.next_below(16384)` and then runs sequentially, skipping ports in use. Each ISN is `rng.next_u32()`.
- **Local address.** The core holds the address `ipd` reported. `set_local(new)` with a different value (including `None`) aborts every connection (`Closed(Reset)`); `connect` with no address answers `NotConfigured`.
- **Limits.** 8 connections (`TooManyConnections`), 8 KiB per buffer, 4096 bytes per `Send` request.
- **Deadlines.** `next_deadline` is the minimum of every connection's RTO, TIME_WAIT end and connect deadline (pure, no `now`), like `Stack::next_deadline`. Cost: O(connections), bounded by 8.
- **Idle reaping.** Each connection carries `attended` (the daemon marks it while a client request is outstanding) and `last_client_ms`; `tick` aborts an unattended connection idle for 300 s (`docs/decisions/tcpd-reaps-unattended-connections.md`).

### The `ipd` protocol claim

- `wire.rs`: `SUBSCRIBE_PROTOCOL = 0x06`, `Request::SubscribeProtocol { protocol }` (`frame[1] = protocol`, tail zero), `IpError::Claimed = 5` (and the `From<IpError> for UnreachableReason` arm, mapped to `Congested`).
- Daemon routing moves into a small library type (`apps/ipd/src/subscribers.rs`, generic over the connection identity so it is host-testable; `main.rs` is a `test = false` binary): `subscribe(conn, icmp_kind)`, `claim(conn, protocol) -> Result<(), Claimed>`, `recipients(protocol, icmp_kind) -> iterator`. Rules: a claimant receives only datagrams of its protocol and no ICMP; a second connection claiming a claimed protocol gets `Claimed`; the same connection claiming again is idempotent; `KIND_ALL` subscribers still receive every datagram, claimed protocols included; a claimant that fails a push with `ConnectionNotFound` is dropped, freeing the claim.
- `client.rs` (additive, no wire change): send-only `Ip::request_claim(protocol)` and `Ip::request_status()` (one `ipc_send`, no receive posted), and `IpEvent` gains `Ack`, `Status(Status)` and `Error(IpError)`, which `consume_receive` now returns for the corresponding replies instead of failing them as protocol errors. `apps/ip` and any other `IpEvent` match gets an arm for the new variants. The blocking calls stay for the `ip` CLI.
- The existing `Subscribe` frame and every existing client are unchanged: this is purely additive (size budget: the new frame uses 2 of 60 bytes).

### The `"TCP"` wire (`protocol/tcp`) and the daemon

Frames are 60 bytes, little-endian, tag in byte 0, trailing bytes zero and enforced on decode (the `ip-protocol` house style).

| Request | Tag | Fields |
|---|---|---|
| `Connect` | 0x01 | address[4], port u16 |
| `Send` | 0x02 | conn u32, token u32, length u16 (1 to 4096) |
| `Recv` | 0x03 | conn u32, max u16 (1 to 4096) |
| `Close` | 0x04 | conn u32 |
| `Abort` | 0x05 | conn u32 |

| Reply | Tag | Fields |
|---|---|---|
| `Connected` | 0x10 | conn u32 |
| `Sent` | 0x11 | conn u32, accepted u16 |
| `Data` | 0x12 | conn u32, token u32, length u16 (0 is EOF, token 0) |
| `Closed` | 0x13 | conn u32, reason u8 |
| `Ack` | 0x14 | conn u32 (answers `Close` and `Abort`) |
| `Err` | 0x15 | code u8, conn u32 |

`reason`: `Local`, `Reset`, `Timeout`, `Refused`, `Unreachable`. `code`: `NotConfigured`, `TooManyConnections`, `BadConnection`, `Busy`, `Oversize`, `Protocol`.

Flow control rules (the contract the daemon and `TcpStream` keep):
- Replies are only ever answers; there are no unsolicited pushes. A client has at most one outstanding request of each kind (`Connect`, `Send`, `Recv`) per connection; a second answers `Busy`. Replies carry their kind and connection id, so one IPC connection serves interleaved sends and receives.
- `Connect` is answered when the handshake completes (`Connected`) or fails (`Closed` with `Refused`, `Timeout` or `Unreachable`; `Err` for local refusals).
- `Send` copies as much of the data object as the send buffer holds. If the buffer has no room at all, the request stays pending (the daemon keeps the drained payload, at most 4096 bytes) and is answered when room opens; the answer is `Sent {accepted}`.
- `Recv` is answered as soon as the receive buffer has bytes (up to `max`) or the peer's FIN has been delivered (`Data` with length 0) or the connection failed (`Closed`). Draining the buffer reopens the window.
- `Close` and `Abort` answer `Ack` at once and complete any pending `Recv`/`Send`/`Connect` of that connection with `Closed {Local}`.
- A `Data` handle the daemon wrote stays parked until that client's next request, then is released (`release_neigh_for`'s pattern; `docs/architecture/network-and-ip.md` invariant).
- A request on a connection id the sender does not own answers `BadConnection`; ownership is the sender's task (`conn_owner`).

Daemon loop (`apps/tcpd/src/main.rs`): one waitset over the service accept future, the `ipd` receive future and the armed timers, with every pending future retained across iterations (the serve-loop rule). `tcpd` holds **one** `ipd` connection, the way `ipd` holds one NE2K connection: requests go out with `ipc_send`, and one receive arm decodes every incoming message by tag (`PushDatagram`, `PushUnreachable`, `Ack`, `Status`, `Error`). The blocking `Ip::status()` is not used, because its `transact` would post a second receive and the earlier-parked future would take the reply. Order of use: at start `tcpd` sends `request_claim(6)` and waits for its `Ack` before it binds `"TCP"` (no pushes can exist before the claim, so the mailbox is empty and the `Ack` cannot be flooded out), then `request_status()` for the first address. Afterwards `Status` is a loss-tolerant refresh: it is idempotent, sent once per timer wake and at each `Connect`, and applied when its reply arrives (`set_local`); `ipd` replies with `let _ = ipc_send(..)`, so a reply that meets a full 32-message mailbox is lost, and the next wake simply asks again; the daemon never waits on a `Status`. `Connect` uses the cached local address (at most one wake old). Right after an `ip config` the first SYN may carry a checksum computed on the old address and be dropped by the peer; the 1 s retransmit then carries the refreshed address, a rare one-second stall accepted for v1. After each wake: consume the fired timer, feed `Core::tick`, drain `Core::output()` through `send_ip`, and map `Notice`s to deferred replies. A failed reply send aborts that owner's connections (`abort_owner`) and forgets its pending requests. `tcpd` prints `[TCPD] bound TCP` after the claim `Ack` and the bind; an unbound `"TCP"` makes the `tcp` CLI answer `tcp no service` (consumers never launch daemons, `service-provisioning-and-consumer-launch.md`).

Seed: `Pcg32::new(now_ms << 32 | mac low 32 bits, mac as u48 xor a fixed constant)`; the exact mix is a detail of M5 and is pinned by a unit test that equal inputs give equal ISN sequences and different MACs give different ones (`docs/decisions/isn-source-is-a-non-cryptographic-prng.md`).

### `TcpStream` and the `tcp` CLI

`protocol/tcp/src/client.rs`: `Tcp::connect_service()`; `TcpStream::connect(address, port) -> Result<TcpStream, TcpClientError>`; `write(&[u8]) -> Result<usize, _>` (loops requests of at most 4096 bytes, returns when all are accepted); `read(&mut [u8]) -> Result<usize, _>` (0 is EOF); `read_timeout(&mut [u8], ms) -> Result<Option<usize>, _>` (waitset over the `Recv` reply future and a `TimerStart`; on timeout the `Recv` stays outstanding inside the stream and the next read resumes it); `close`, `abort`. Blocking calls are the only API in v1 (the telnet app's waitable use is a todo).

`apps/tcp` (`tcp <ip> <port> [text]`): connects, writes `text` plus `"\r\n"` if given, prints received bytes until EOF or 2 s with no data (`read_timeout`), closes, prints nothing else on success. Errors print one line: `tcp no service`, `tcp not configured`, `tcp refused`, `tcp timed out`, `tcp unreachable`. A bad argument prints the usage line. It is a one-shot client, not telnet.

### Invariants this plan keeps

- L4 semantics live in `tcpd` and nowhere else; `ipd` stays the single ARP/IPv4 authority and only gains a routing rule. The kernel is unchanged.
- Every clock reading enters the TCP core as `now_ms`; `next_deadline` reads stored timestamps only, like `ipd`'s.
- A pushed `UserDataHandle` stays parked until read; serve loops retain their accept futures across waitset iterations.
- `protocol/*` and `system` hold numbers and layouts only: the wire crates carry frames and codecs, no policy. The one `system` edit is the placement table.
- No test-only production surface: `Pcg32` is called by `tcpd`'s core; the `tcp` codec by the core; `TcpStream` by the `tcp` CLI; `request_claim` and `request_status` by `tcpd`; each arrives in a push whose later milestone is its caller.
- x86_32 cost: all arithmetic is `u32`/`u64` integer; no FP, no `cpuid`, no atomics over 32 bits; buffers are 8 KiB each, 128 KiB worst case across 8 connections.

## Milestones

M1 to M3 land in one push (three commits) so each new item has its caller from the core; M4 to M6 likewise land in one push so the claim, the wire and the wrapper have their callers; the gate for each group is judged on the group's head.

### M0 — pin the behaviour

Tests and measurements on the unchanged code; no production change.

1. A host test over `Stack` (`apps/ipd/src/stack.rs`) sending and receiving a protocol-6 datagram with a 1480-byte payload through `MockDevice` (Unverified 4).
2. A host test that today's `push_datagram`-equivalent routing gives a specific-kind subscriber no non-ICMP datagram and a `KIND_ALL` subscriber every datagram: pin it against the real routing function if it can be exercised, otherwise record why M4's extraction is the first point it can be (the routing sits in the `test = false` binary today).
3. Measure the largest single heap allocation and the total a user app can take on x86_32 and x86_64 (a throwaway probe, not committed) and record it; compare with the 128 KiB budget (Unverified 3). If x86_32 cannot hold 8 connections, lower the connection cap in M3 and say so in the evidence log before continuing.
4. Re-run `cargo test -p usrlib` and record the count.

Gate: `cargo test -p ipd` and `cargo test -p usrlib` pass; the evidence log holds the heap numbers and the routing finding.

### M1 — `usrlib::random`

1. `usrlib/src/random.rs` and `pub mod random;` in `usrlib/src/lib.rs`.
2. Unit tests: the six reference values for `Pcg32::new(42, 54)`; `next_below(1)` is 0 and `next_below(0)` is 0; 10 000 draws of `next_below(7)` stay below 7 and hit every value; two seeds give different first outputs; the same seed twice gives the same sequence.

Gate: `cargo test -p usrlib` passes with the vectors; `cargo xtask check` is judged at the M3 head.

### M2 — `net-protocol::tcp`

1. `protocol/net/src/tcp.rs`, `pub mod tcp;`, `ipv4::PROTO_TCP`.
2. Host tests: a SYN with MSS round trips; a data segment with an odd payload length checksums and decodes; a flipped payload byte, a flipped pseudo-header address byte and a bad offset each fail with the named error; truncated input at every length from 0 to 40 returns an error and never panics; unknown options are skipped; `seq_lt`/`seq_diff` agree across the 2^32 wrap; a 1480-byte segment encodes and a 1481-byte one is `Oversize`.

Gate: `cargo test -p net-protocol` passes.

### M3 — the TCP core

1. `apps/tcpd` crate (`Cargo.toml` with the `ipd` shape: lib plus a `test = false` bin; `Cargo.toml` workspace member; `xtask/arch-rules.txt` line), `buffer`, `connection`, `core`, and a `MockLink` in the core's `#[cfg(test)]` module.
2. Transcript tests over the mock, each asserting exact segments: three-way handshake and ISN from the generator; data both ways with ACKs; a lost data segment retransmitted at 1 s, 2 s, 4 s and the connection aborted after the fifth; a lost SYN retried on the same schedule and `Closed(Timeout)`; RST in `SynSent` is `Refused`; RST when established is `Reset`; peer FIN delivers EOF after the buffered data; local close sends FIN and the slot frees after the handshake; TIME_WAIT expires at 30 s; an out-of-order segment is dropped and duplicate-ACKed; an overlapping retransmission is trimmed; the receive window follows the buffer and a zero window is probed; a send larger than the buffer is partially accepted; a segment for an unknown four-tuple draws a RST; the ninth connect answers `TooManyConnections`; `set_local` to a new address aborts every connection; `abort_owner` aborts only that owner's; the idle reap fires at 300 s only for an unattended connection; port selection skips ports in use and wraps; sequence wrap during a transfer; `next_deadline` tracks the earliest timer.

Gate: `cargo test -p tcpd` passes; `cargo xtask check` green on the M1–M3 head.

### M4 — the `ipd` protocol claim

Run the `design-review` skill first (wire change).

1. Wire, client and the `subscribers` library type as designed; wire round-trip and zero-tail tests for the new request; `Claimed` encodes and decodes.
2. Host tests on `subscribers`: a claimant gets only its protocol and no ICMP; a second claimant is `Claimed`; the same connection re-claiming is idempotent; `KIND_ALL` still gets claimed traffic; dropping a connection frees its claim.
3. Daemon wiring in `apps/ipd/src/main.rs` (dispatch arm, `push_datagram` through `recipients`).
4. Client tests: `consume_receive` returns `Ack`, `Status` and `Error` replies as events, and still returns pushes; `request_claim` and `request_status` send one frame each and post no receive (over a fake transport where the client can be separated). The end-to-end claim has no guest consumer before `tcpd`, so it is proven at M7 (the SYN-ACK reaches `tcpd` only if the claim works, and `ip ping` still works beside it).

Gate: `cargo test -p ipd -p ip-protocol -p ip` pass; `ip_inject`, `ip_slirp` and `ip_arp_retry` still pass on both arches (`ROSX_ARCH=x86_32` for the second run, per the `qemu-integration-debugging` skill).

### M5 — the `"TCP"` wire and the daemon

Run the `design-review` skill first (new wire, new protocol crate).

1. `protocol/tcp` (`tcp-protocol`: `wire.rs` with encode/decode and round-trip, zero-tail and range tests for every frame; the dependency line in `xtask/arch-rules.txt`).
2. `apps/tcpd/src/main.rs`: the daemon as designed, with the request-handling logic factored into a library type so deferred replies are host-testable against the mock core: connect then `Connected`; `Recv` deferred then answered on data; `Recv` on EOF answers length 0; `Send` deferred on a full buffer then answered; a second request of the same kind answers `Busy`; a foreign connection id answers `BadConnection`; `Close` completes pending requests with `Closed {Local}`; a failed reply send aborts the owner's connections and forgets its pending requests; one `ipd` message stream carries a `Status` reply amid a burst of pushes and each is dispatched by tag; a lost `Status` reply is tolerated (the next wake asks again and the daemon never blocks on it); a `Status` that reports a new address aborts every connection; `Connect` uses the cached address; the claim `Ack` gates the bind.
3. Placement: `("tcpd", Directory::Srv)` and `("tcp", Directory::Bin)` in `system/src/boot_disk.rs`, and update `srv_taxonomy_is_pinned` (and the Bin taxonomy test if one exists); `tcpd` and `tcp` in `xtask/src/arch.rs` `USER_APPS` (the array length changes from 43 to 45); both apps in the workspace `members`.

Gate: `cargo test -p tcpd -p tcp-protocol -p system` pass; `cargo xtask check` green (including the 486 ISA audit, which builds both new apps for x86_32).

### M6 — `TcpStream` and the `tcp` CLI

1. `protocol/tcp/src/client.rs` and `apps/tcp` as designed. Host tests for argument parsing and the client's frame handling (the stream's logic over a fake transport where it can be separated; the real transport is proven at M7).

Gate: `cargo test -p tcp-protocol -p tcp` pass; `cargo xtask check` green on the M4–M6 head.

### M7 — the slirp proof

1. `shared::start_tcpd(session)` (`start_service(session, "/srv/tcpd", "[TCPD] bound TCP")`).
2. `tests-integration/tests/tcp_slirp.rs`: a host `TcpListener` on `127.0.0.1:0` whose thread accepts one connection, reads one line, writes `echo: <line>` and closes; the test boots with `spawn_ne2k_pci`, starts `ipd` and `tcpd`, configures `10.0.2.15/24 gw 10.0.2.2`, runs `tcp 10.0.2.2 <port> hello-tcpd`, and asserts the output contains `echo: hello-tcpd` and the host thread saw `hello-tcpd`; then `ip ping 10.0.2.2 2` still reports `2 received` while `tcpd` holds the protocol claim (the claim neither starves nor steals ICMP). Settles Unverified 1; if slirp's host alias fails, add a `guestfwd` rule to the harness netdev and record why.
3. A second case: `tcp 10.0.2.2 <closed port>` prints `tcp refused` (settles Unverified 2; drop the case and record it if slirp does not send a RST).
4. Both arches (`ROSX_ARCH=x86_32` for the second run).

Gate: `tcp_slirp` passes on x86_64 and x86_32; `ip_slirp` and `ip_arp_retry` still pass.

### M8 — documentation

1. `docs/architecture/network-and-ip.md`: replace the non-goal sentence for TCP (the invariants line and the IP paragraph), add a TCP section (layers, `tcpd`, the claim, the wire rules, the proof), keep UDP, fragmentation, multicast and IPv6 as non-goals.
2. `docs/architecture/ipc-and-futures.md` or `exit-status-and-ownership.md` only if a claim there changed (it should not).
3. Check every other doc that says `ipd` is the only IP-facing daemon or that TCP is unplanned (`grep -rn "TCP" docs AGENTS.md README.md`).

Gate: `cargo xtask check` green; the grep finds no stale claim.

### V — merge evidence

`cargo xtask verify` through the `xtask-verify` skill on the final head. Record verdict, head SHA, exit code and elapsed time in the evidence log. Run the `retro` step report.

## Out of scope

- Congestion control: `docs/todo/tcpd-slow-start-and-aimd.md`. RTT estimation: `docs/todo/tcpd-rfc6298-rtt-estimator.md`. Out-of-order buffering: `docs/todo/tcpd-out-of-order-segment-buffering.md`.
- Passive open: `docs/todo/tcp-listen-and-accept.md`.
- The telnet app and its waitable keyboard read: `docs/todo/telnet-app-over-tcpd.md`, `docs/todo/waitable-input-read-for-telnet.md`.
- A better entropy source or cryptographic ISNs: `docs/decisions/isn-source-is-a-non-cryptographic-prng.md` (open).
- `FutureCancel` (`plans/future-cancel.md`): not needed here. A timed-out client read leaves its `Recv` outstanding by design, and `Close` completes it.
- DNS, UDP, IPv6, TCP options beyond MSS, keep-alive, urgent data.
