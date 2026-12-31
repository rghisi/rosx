# TCP event-loop server — one task serves many connections

> **Status:** executed through V, including the PR review fixes and the `origin/main` roster merge (2026-12-31); merge evidence is recorded in the implementation log. Originally written against `main@d37bf19`.
> **Origin:** `docs/todo/tcpd-serve-connections-concurrently.md`, after the groundwork (`plans/tcp-server-groundwork.md`, #261). A second design, a channel per connection served by threads or workers, gets its own plan and is compared with this one.
> **Evidence base:** `apps/tcpd/src/{server,core,main,connection}.rs`, `protocol/tcp/src/{wire,client}.rs`, `apps/httpd/src/main.rs`, `tests-integration/tests/{tcp_load,tcp_http}.rs`, `usrlib/src/ipc/{channel,transport,service,mod}.rs`, `kernel/src/ipc/{mailbox,data_manager}.rs`, `plans/tcp-server-groundwork-results.md`, `docs/architecture/network-and-ip.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/network-and-ip.md` first.

## Goal

- A. One program holds requests on many TCP connections over one IPC channel.
- B. The client library offers an event API over that channel.
- C. `evhttpd` serves the routes of `httpd` from one task, many connections at a time.
- D. The load test compares `evhttpd` with `httpd`.

No frame layout changes, nothing under `system/` or `kernel/` changes except the `APP_DIRECTORIES` row for the new app, no new third-party dependency, no new `unsafe`, same 486 floor. The blocking `TcpStream` and `TcpListener` keep their behaviour. The maintainer approved the `protocol/tcp` behaviour changes below, the 24-connection cap and blocking file reads on 2026-12-30.

## Today

- `Server` (`apps/tcpd/src/server.rs`) keeps one pending `connect`, `send`, `recv`, `accept` and one `handed` mark per owner. A second `Recv` or `Send` on another connection answers `Busy`.
- `err_reply` sends `conn: 0`, so an error names no connection. The frame already has the field.
- `complete` and the `Notice::Closed` arm send one `Closed` per owner, even when two requests are pending, and clear the owner's pending requests.
- `attended` is per owner (`Core::set_attended`): one pending request keeps every connection of that owner from the 300 s idle reap, a detached `FinWait2` slot included (`docs/todo/tcpd-fin-wait-2-has-no-timer.md`).
- **The handed mark eats an `Accept`.** After `Accepted`, the next `Accept` for that listener draws no reply and leaves no pending accept, unless the program has touched the handed connection (`on_accept`). It exists so that a resent `Accept` that crossed the reply does not take a second connection. **Read in the code, unverified by test:** an event loop that asks for the next connection at once would stop accepting.
- A mailbox holds 32 messages (`MAILBOX_DEPTH`), for `tcpd`'s service and for each client. A full one answers `Congested`. When a reply send fails, `tcpd` aborts every connection of that client (`forget_owner`).
- Each side keeps at most 32 unread data objects (`push_holding`, `send_holding`) and evicts the oldest.
- `httpd` accepts, reads, answers and closes one connection at a time, with `vfs.read_whole` for `/file`.
- Baseline (`plans/tcp-server-groundwork-results.md`, TCG, x86_64): `/` 13.9 req/s at `-c 1`, 174 at `-c 8`, 8.6 at `-c 16`; `/file` 6 to 8 req/s. The failures at `-c 16` and above have no verified cause.

## Design

### `tcpd`

- `send` and `recv` are pending per connection. `accept` and `connect` stay per owner. `Busy` means this connection already has that request pending.
- Every `Err` that answers a request about a connection carries its id.
- **One request, one reply.** A connection that ends answers each pending request with its own `Closed`. The only unanswered request stays the swallowed resent `Accept`.
- `attended` is per connection. A connection with no request of its own is reaped after 300 s of no request. This closes the `FinWait2` todo and changes `docs/decisions/tcpd-reaps-unattended-connections.md`.
- The handed mark stays as it is.

### Client (`protocol/tcp`)

A new event client beside the blocking one. The state machine is pure and host-tested; a thin layer drives the `Channel`.

```
EventListener::bind(port)
wait(timeout) -> Option<Event>     Accepted{conn} | Data{conn, bytes} | Written{conn} | Failed{conn, error}
recv(conn)    send(conn, bytes)    close(conn)    abort(conn)
```

An empty `Data` is end of stream. Rules the state machine owns:

- **Order after `Accepted`:** it queues the connection's first `Recv` itself, then the next `Accept`. The `Recv` clears the handed mark. The channel is FIFO.
- **In flight at most 32 requests.** Further requests wait in a queue; a `Congested` send is retried. A reply to a connection the program closed still counts and is dropped.
- **At most 24 open connections** (`docs/decisions/tcp-event-client-holds-24-connections.md`). At the cap it sends no `Accept`, so peers wait in the backlog.
- A connection has at most one `recv` and one `send` outstanding. `send` loops over `Sent` until the whole buffer is taken, 4096 bytes at a time, then reports `Written`.
- While it waits for a connection it resends `Accept` every 10 s, which renews the lease.

`wait` uses `Channel::receive_timeout`; no `Selector` is needed for one channel.

### `evhttpd`

`evhttpd <port> <file>`, a disk app in `/bin`, x86 ports only. Routes, bodies and statuses are those of `httpd`, through `http-protocol`. Each connection is `ReadingHead → Writing → closed`. Deadlines: 5 s for the whole request head, 30 s without write progress, then `abort`. The program waits for the earliest deadline. `/file` is read with `vfs.read_whole` per request, as `httpd` does, so it blocks the loop (`docs/todo/non-blocking-vfs-client.md`). Up to 24 full response bodies are retained by the event state, with no separate per-connection copy. It prints one line when it listens and nothing per request. Bare `evhttpd` and `evhttpd help` print the help.

Registration as for `httpd`: `Cargo.toml`, `USER_APPS`, `APP_DIRECTORIES` and its pinned tests, `xtask/arch-rules.txt` (`evhttpd: http-protocol tcp-protocol usrlib vfs-protocol`), and the subsystem map that the `design-review` skill uses.

### Load test

`ROSX_LOAD_SERVER=httpd|evhttpd` (default `httpd`) selects the server in `tcp_load.rs`. One new case: `ab -n 40 -c 1` on `/` while a second client fetches `/file` in a loop; record p50, p99 and the rate.

## Milestones

### M0 — pin the behaviour
Host tests in `server.rs`: a `Recv` on a second connection is `Busy`; an `Err` carries `conn: 0`; a connection with `send` and `recv` pending answers one `Closed`; an `Accept` sent right after `Accepted` is swallowed. In `core.rs`: a detached `FinWait2` slot outlives 300 s while its owner has a request pending.
Gate: `cargo xtask check`; `tcp_slirp`, `tcp_listen`, `tcp_http` pass on x86_64 and x86_32.

### M1 — per-connection state in `tcpd`
The changes above; the M0 pins flip except the swallowed `Accept`. Add host tests: eight connections with a `Recv` each, data in any order; a close with both requests pending draws two `Closed`; `fail_owner` still clears all. Update `network-and-ip.md` and the reap decision; delete the `FinWait2` todo.
Gate: `cargo xtask check` (the server-size test included); the three integration tests pass.

### M2 — the event client
The state machine and its host tests: accept order, the 32 in-flight limit, the 24 cap, partial `Sent`, `Closed` for a closed connection, `Congested` retry, `Accept` renewal. It has no caller yet: push M2 with M3.
Gate: `cargo test -p tcp-protocol`; `cargo xtask check`.

### M3 — `evhttpd`
The app, its registration and an integration case in `tcp_http.rs`: `/`, `/file` and a 404; a held silent connection does not delay a `GET /`; eight concurrent clients all get the whole body; a silent connection is closed after the head deadline. Delete `docs/todo/tcpd-serve-connections-concurrently.md` and add a todo for the channel-per-connection design. Update `network-and-ip.md`.
Gate: `cargo xtask check`; `tcp_http`, `rom_release` and the boot test pass on x86_64, x86_64-mmu and x86_32.

### M4 — compare
Both servers on one host and one commit: limit probe, matrix (`ROSX_LOAD_REQUESTS=64`, x86_64), stall, memory, content and the new case, three runs each, median and spread. Write `plans/tcp-event-loop-server-results.md` with commit, command, arch, host CPU and acceleration. No pass or fail thresholds; all figures are QEMU claims. Count `segment ... not sent` and `Congested` lines. State whether the measured stall meets the trigger of `docs/todo/non-blocking-vfs-client.md`.
Gate: `cargo xtask check`; the results are committed. Needs QEMU and `ab`.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head.

## Out of scope

- Threads or workers, and moving a connection to another channel: its own plan.
- A non-blocking VFS client: `docs/todo/non-blocking-vfs-client.md`.
- Outbound `connect` in the event client: `docs/todo/tcp-event-client-outbound-connect.md`.
- Keep-alive: `docs/todo/httpd-keep-alive.md`.
- A total head limit in the serial `httpd`, which stays the unchanged baseline: `docs/todo/httpd-head-total-limit.md`.

PR #262 (`plans/ipc-copy-reduction.md`) changes `usrlib`'s data reading. Merge `main` before M2 if it has landed, and measure both servers on the same base.
