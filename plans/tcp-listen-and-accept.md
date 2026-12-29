# TCP listen and accept — `tcpd` serves inbound connections

> **Status:** planned (2026-12-26). Written against `main@b6f42f3`. Nothing in this plan is built yet.
> **Origin:** `docs/todo/tcp-listen-and-accept.md`. The maintainer approved the `protocol/tcp` additions and one-connection-at-a-time serving.
> **Evidence base:** `apps/tcpd/src/{core,server,main,connection}.rs`, `protocol/tcp/src/{wire,client}.rs`, `apps/tcp/src/`, `arch/runner-core/src/lib.rs`, `arch/x86/x86-runner/src/lib.rs`, `tests-integration/tests/tcp_slirp.rs`, `docs/architecture/network-and-ip.md`, `docs/decisions/tcpd-reaps-unattended-connections.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/network-and-ip.md` first.

## Goal

- A. A guest program can listen on a TCP port and accept inbound connections.
- B. `tcp listen <port>` accepts one connection, echoes what it receives and exits.
- C. A port held by a dead program frees itself.

Additions only to `protocol/tcp`. No change to `system/`, `kernel/`, `protocol/ip`, the 486 floor or any dependency. No new `unsafe`.

## Today

- `tcpd` opens connections only. A segment for an unknown four-tuple draws a RST (`Core::answer_unknown`; test `a_segment_for_an_unknown_four_tuple_draws_a_rst`).
- `State` has no `Listen` or `SynReceived`. `handle_syn` acts only in `SynSent`.
- `Core` holds 8 connection slots, each with two 8 KiB buffers.
- `Server` keeps one pending `connect`, `send` and `recv` per owner, across all of that owner's connections. An owner is one IPC peer.
- There is no teardown notice. `tcpd` learns that a client died only when a send to it fails.
- The local address is refreshed at bind, at each `Connect` and at each timer wake.
- `Nic` has no variant with a host port forward. Only the x86 ports support a NIC.

## Design

### Wire (`protocol/tcp/src/wire.rs`)

| Frame | Tag | Fields |
|---|---|---|
| `Request::Listen` | `0x06` | `port: u16` |
| `Request::Accept` | `0x07` | `listener: u32` |
| `Reply::Listening` | `0x16` | `listener: u32` |
| `Reply::Accepted` | `0x17` | `conn: u32`, `address: [u8; 4]`, `port: u16` |
| `ErrCode::PortInUse` | code `6` | |

`Close` and `Abort` with a listener id close the listener. A listener id sets a bit that no connection id sets. **Unverified:** which bit of `ConnId` is free; M2 settles it from `ConnId::from_parts` and pins it with a test.

### Core

- A listener table of at most 4 entries: port, owner, expiry.
- A SYN to a listened port takes a free slot in `SynReceived` and sends SYN-ACK. The SYN-ACK retransmits on the existing backoff; after the fifth the slot is freed.
- The final ACK moves the slot to `Established` and queues it on the listener. Data on that ACK is delivered.
- At most 4 slots per listener are `SynReceived` or queued. A SYN beyond that, or with no free slot, is ignored, so the peer retries.
- A RST in `SynReceived` frees the slot. A repeated SYN resends the SYN-ACK.
- Closing a listener, or `abort_owner`, sends RST on its pending and queued slots.

### Server

- `Accept` is tracked apart from `recv` and `send`. It is answered at once when a connection is queued, else when one arrives.
- `Listen` answers `NotConfigured` without a local address and asks for status, as `Connect` does.
- **Lease.** A listener expires 30 s after its owner's last `Listen` or `Accept`. A repeated `Accept` from the same owner for the same listener renews the lease and is not `Busy`. `next_deadline` includes the expiry. This covers a program killed while it waits in `accept`, which no failed send would reveal until a peer connected.
- One connection at a time: a program serves one accepted connection, closes it and accepts again. Queued peers wait in the backlog.

### Client

`TcpListener::bind(port)`, `accept() -> (TcpStream, address, port)` and `close()`. `accept` waits with `receive_timeout(10 s)` and resends `Accept` on each timeout. The accepted stream shares the listener's IPC channel, so it borrows the listener: the borrow checker enforces one connection at a time.

### Test harness

Add `Nic::Ne2kPciForward { host_port, guest_port }`. `x86-runner` adds `hostfwd=tcp:127.0.0.1:<host>-:<guest>` to the user netdev. The riscv runner refuses it as it refuses the other NICs.

## Milestones

### M0 — pin the behaviour
Host tests in `core.rs` for today's answer to a bare SYN (RST) and to a repeated SYN-ACK. Record the current `cargo test -p tcpd` and `tcp_slirp` results.
Gate: `cargo xtask check`; `tcp_slirp` passes on x86_64 and x86_32.

### M1 — listen and the handshake in the core
Listener table, `SynReceived`, backlog, lease expiry and their host tests, including: lost SYN-ACK, RST during the handshake, a fifth pending SYN, no free slot, `abort_owner` and data on the final ACK. No wire change yet.
Gate: `cargo xtask check`.

### M2 — wire and server
The frames above with round-trip, zero-tail and tag-disjointness tests. `Server` handles `Listen`, `Accept`, renewal and listener `Close`. `main.rs` dispatches them.
Gate: `cargo xtask check`.

### M3 — client library and `tcp listen`
`TcpListener`, the `tcp listen <port>` form, and the `help` spec (`docs/architecture/cli-help.md`).
Gate: `cargo xtask check`.

### M4 — QEMU proof
The `Nic` variant and a `tcp_listen` integration test: the host connects to the forwarded port, sends a line and reads it back; a second run of `tcp listen` on the same port succeeds; after Ctrl+C on a waiting `tcp listen`, a new one succeeds once the lease has expired.
Gate: the new test passes on x86_64, x86_64-mmu and x86_32; `tcp_slirp` still passes.

### M5 — docs and records
Update `docs/architecture/network-and-ip.md`. Add `docs/decisions/tcpd-listeners-hold-a-lease.md`. Add `docs/todo/tcpd-serve-connections-concurrently.md` and `docs/todo/tcpd-simultaneous-open.md`. Delete `docs/todo/tcp-listen-and-accept.md`.
Gate: `cargo xtask check`.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head.

## Out of scope

- Serving several connections at once: `Server` keeps one pending read per owner. Tracked in `docs/todo/tcpd-serve-connections-concurrently.md` (added at M5).
- Simultaneous open: `docs/todo/tcpd-simultaneous-open.md` (added at M5).
- Listening on the RISC-V ports: they have no NIC (`docs/todo/riscv-networking.md`).
- Congestion control, RTT estimation and out-of-order buffering: their existing `docs/todo/tcpd-*.md` files.
