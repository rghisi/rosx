# TCP server groundwork — short connections at volume, and a way to measure servers

> **Status:** planned (2026-12-29). Written against `main@c8d18a0`. Nothing in this plan is built yet.
> **Origin:** #256 added passive open with one accepted connection at a time. Two concurrent server designs will follow (an event loop, and a channel plus a thread or worker per connection). Both need the same limits fixed and the same yardstick.
> **Evidence base:** `apps/tcpd/src/{core,server,main,connection,buffer}.rs`, `protocol/tcp/src/client.rs`, `system/src/boot_disk.rs`, `xtask/src/arch.rs`, `xtask/arch-rules.txt`, `tests-integration/src/{qemu,shared}.rs`, `tests-integration/tests/tcp_listen.rs`, `docs/architecture/{network-and-ip,design-review-checklist}.md`, `plans/tcp-listen-and-accept.md`, one throwaway host test on `tcpd`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/network-and-ip.md` first.

## Goal

- A. `tcpd` sustains many short connections: a finished connection does not block a new one.
- B. A guest HTTP server, `httpd`, serves a memory response and a file, one connection at a time. It is the baseline for the two later designs.
- C. A host-side load test measures any HTTP server in the guest and its results are recorded.

No change to `kernel/`, the syscall ABI, the existing `protocol/*` wire formats, the 486 floor or any Rust third-party dependency. No new `unsafe`. The maintainer approved the new crate `protocol/http`, the limits below, TIME_WAIT eviction and ApacheBench (`ab`) as a host tool.

## Today

- `MAX_CONNECTIONS = 8`, `MAX_BACKLOG = 4`, `MAX_LISTENERS = 4`. Each connection holds two 8 KiB heap buffers for as long as it has a slot. The 8 slots are shared by every client, inbound and outbound.
- **A connection keeps its slot for 30 s whoever closes first.** The active closer reaches `TimeWait`, which is correct. The passive closer does not free its slot either: `send_fin` moves `CloseWait` to `Closing`, and the ACK of that FIN calls `enter_wait(.., State::LastAck)` (30 s). A throwaway host test (peer FIN, `close`, peer ACK) found `owner_of(id) == Some(1)` and `next_deadline() == Some(30_300)`.
- With no free slot, `connect` answers `TooManyConnections` and a SYN to a listener is dropped.
- So at most 8 new connections per 30 s. This is arithmetic from the constants. **Unverified** under load: M3 measures it.
- `State::Closing` serves two paths: simultaneous close (`FinWait1` got a FIN before the ACK of its own) and passive close.
- `Core.slots` is an inline array inside `Server`, and the test `the_server_state_stays_small_enough_for_the_task_stack` caps `Server` at 2048 bytes.
- `ConnId` packs the slot in 3 bits (`from_parts`, `generation()`, mask `0x0FFF_FFFF`).
- There is no HTTP code and no HTTP server.
- `QemuSession::spawn_ne2k_pci_forward(host_port, guest_port)` forwards one host port. Slirp accepts the host connection before the guest does (`plans/tcp-listen-and-accept-impl.md`).

## Design

### `protocol/http` (crate `http-protocol`)

Pure functions over bytes, no IPC, no dependencies, `no_std`, host-tested. It parses a request head (`GET <path> HTTP/1.x`, ending in an empty line) and builds a response head (`HTTP/1.0`, status, `Content-Length`, `Connection: close`). A head over 1 KiB, another method or a malformed line each map to a status (400, 405). No request body, no keep-alive, no chunking. The two later servers use this crate, so their HTTP behaviour is the same.

### `httpd`

`httpd <port> <file>`, a disk app in `/bin`, x86 ports only (as `tcpd` is). `GET /` answers a fixed body held in memory. `GET /file` answers the content of `<file>`, read through `vfsd` on every request. Anything else is 404. No path from the request reaches the file system. It serves one connection at a time: accept, read the head with a 2 s `read_timeout`, write, `close`. It prints one line when it listens and nothing per request. Bare `httpd` and `httpd help` print the help.

Registration: `Cargo.toml`, `xtask/src/arch.rs` (`USER_APPS`), `system/src/boot_disk.rs` (`APP_DIRECTORIES` and its pinned tests; a table row, not an ABI change), `xtask/arch-rules.txt` (`http-protocol:` and `httpd: http-protocol tcp-protocol usrlib vfs-protocol`).

### Load test

`tests-integration/tests/tcp_load.rs`, every case `#[ignore]`, so no gate runs it. It boots the guest with a forwarded port, starts `ipd`, `tcpd`, `ip config` and `/bin/httpd 8080 /bin/cat &`, then drives it and prints a report. The server command is one value in the test, so a later design swaps it. It fails with a clear message when `ab` is not installed (`docs/decisions/tcp-load-test-uses-apachebench.md`).

Run: `ROSX_KERNEL_ELF=<absolute path> cargo test -p tests-integration --test tcp_load -- --ignored --nocapture --test-threads=1`.

| Case | Driver | Measures |
|---|---|---|
| Limit probe: `ab -n 40 -c {1,8} -s 120` on `/` and `/file` | `ab` | the slot limit; run at M3 and after every later step |
| Matrix: `ab -n 1000 -c {1,4,8,16,32,64} -s 60` on `/` and `/file` | `ab` | requests per second, p50/p99, failed requests; from M5, when the cap is gone |
| Client closes first: 40 sequential requests that shut down their write side, then read | Rust client in the test | the passive close (M4). **Unverified:** that slirp forwards the half-close; M3 settles it |
| Content: `/file` bytes against the built `cat` ELF | Rust client | correctness. **Unverified:** that the disk copy is byte-identical; else compare with `wc` in the guest |
| Stall: open K silent connections (K = 1, 4, 16), then `ab -n 40 -c 1` | Rust client and `ab` | service while clients stall |
| Memory: `mem` in the guest idle and with K held connections | guest | bytes per connection |

Ignore `ab`'s "Connect" column: it measures slirp. Run each case at least 3 times and report the median and the spread. Record in `plans/tcp-server-groundwork-results.md`: commit SHA, exact command, arch, host CPU, acceleration mode. There are no pass or fail thresholds. All figures are QEMU claims.

### `tcpd` changes

- **Passive close.** `send_fin` moves `CloseWait` to `LastAck`. The ACK of the FIN in `LastAck` frees the slot at once (drop queued, bump the generation), with no notice. `handle_known` must return there, before `deliver` and `pump` touch the empty slot. The ACK of the FIN in `Closing` (simultaneous close) goes to `TimeWait`.
- **Eviction** (`docs/decisions/tcpd-evicts-time-wait-when-full.md`). When `connect` or a SYN finds no free slot, free the `TimeWait` slot with the earliest `time_wait_end` and use it. No other state is evicted. A bare SYN that matches the four-tuple of a `TimeWait` slot, with a sequence number past its `rcv_nxt`, frees that slot and goes to the listener (RFC 1122 4.2.2.13); today it is ignored.
- **Limits.** `MAX_CONNECTIONS = 32`, `MAX_BACKLOG = 16`. Slot bits and the generation mask derive from `MAX_CONNECTIONS` (5 bits, 26-bit generation; bit 31 stays the listener bit). The slot table moves to the heap. Worst case 512 KiB of buffers, only while connections live.

## Milestones

### M0 — pin the behaviour
Host tests in `core.rs`: the passive close keeps its slot 30 s; the active close keeps it 30 s; a ninth `connect` fails; a SYN with a full table draws nothing; a SYN on a `TimeWait` four-tuple draws nothing.
Gate: `cargo xtask check`; `tcp_slirp` and `tcp_listen` pass on x86_64 and x86_32.

### M1 — `http-protocol`
The crate, its host tests (partial head, oversize head, bad method, bad line, response head bytes) and its `arch-rules` line.
Gate: `cargo xtask check`.

### M2 — `httpd`
The app and its registration, plus a `httpd` integration case that fetches `/`, `/file` and a 404 through the forwarded port.
Gate: `cargo xtask check`; the new case, `rom_release` and the boot test pass on x86_64, x86_64-mmu and x86_32. **Unverified:** that one more disk app keeps every pinned capacity and free-memory floor.

### M3 — load test and baseline
`tcp_load.rs`, the results file, and the baseline on the unchanged `tcpd`: the limit probe, the client-closes-first case, stall and memory.
Gate: `cargo xtask check`; the load test runs to the end on x86_64 and x86_32 and the results are committed.

### M4 — free the slot after a passive close
The change above; the M0 passive-close test flips. Add a host test for simultaneous close reaching `TimeWait`.
Gate: `cargo xtask check`; `tcp_slirp`, `tcp_listen`, `httpd` pass; results recorded. Expect a gain only in the client-closes-first case: `ab` lets the server close first.

### M5 — evict TIME_WAIT when the table is full
Eviction and the four-tuple reuse, with host tests: oldest evicted first, no other state evicted, a stale `ConnId` fails closed after eviction. Update `network-and-ip.md`.
Gate: `cargo xtask check`; the three integration tests pass; limit probe and first matrix recorded.

### M6 — raise the limits
The constants, the id layout, the heap slot table, their tests and `network-and-ip.md`.
Gate: `cargo xtask check` (the server-size test included); the three integration tests pass; full matrix, stall with K = 16 and memory recorded. Report every `segment ... not sent` line of the run: 32 connections may overflow `ipd`'s 32-message mailbox (**Unverified**).

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head.

## Out of scope

- Serving several connections at once, and moving a connection to another channel: `docs/todo/tcpd-serve-connections-concurrently.md`; each gets its own plan.
- Keep-alive, chunked encoding, request bodies and methods other than `GET`: `docs/todo/httpd-keep-alive.md`.
- A detached `FinWait2` connection has no timer of its own: `docs/todo/tcpd-fin-wait-2-has-no-timer.md`.
- The load test on riscv and psx: they have no NIC (`docs/todo/riscv-networking.md`).
