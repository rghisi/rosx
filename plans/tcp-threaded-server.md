# TCP threaded server — a channel per connection and a worker pool

> **Status:** complete (2027-01-02). Written against `main@3219e64`. M0–M4 and the review fixes are complete; `cargo xtask verify` passed on clean head `50b6d199` in 996 s for the gate, x86_64 and x86_64-mmu. CI run `53223955275` on code head `87a458ec` passed after the authorized riscv64 retry, including the other ports and boot-test; this docs-only commit records the verdicts.
> **Origin:** the second server design, compared with the event-loop server of `plans/tcp-event-loop-server.md`.
> **Prerequisites, neither on `main` when this was written:** thread support (`plans/futex-locks.md`, PR #266, planned) and the event-loop server (PR #263, built, not merged). Stop and ask if either is missing.
> **Evidence base:** `apps/tcpd/src/{server,core,connection}.rs`, `protocol/tcp/src/{wire,client}.rs`, `kernel/src/ipc/ipc_manager.rs`, `apps/httpd/src/main.rs`, `docs/architecture/network-and-ip.md`, `docs/decisions/tcpd-listeners-hold-a-lease.md`; the plan, results and `apps/evhttpd` on the branch of #263.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/network-and-ip.md` and both prerequisite plans first.

## Goal

- A. A program can move an accepted TCP connection to another of its IPC channels.
- B. `poolhttp` serves connections from a fixed pool of worker threads, each with its own channel.
- C. The load test compares `httpd`, `evhttpd` and `poolhttp`.

The maintainer approved on 2026-12-31 this design and two new `tcpd` requests, a `protocol/tcp` wire change. No `system/` change except the `APP_DIRECTORIES` row, no kernel change, no new third-party dependency, no new `unsafe`, same 486 floor.

## Today

- The kernel routes a message by whether the sending task is the one that connected (`ipc_manager.rs`, `send_message`). A thread cannot use another thread's channel.
- `tcpd` ties a connection to the channel that accepted or opened it. Nothing moves it.
- After `Accepted`, `tcpd` ignores the next `Accept` of that listener until the program touches the new connection (the handed mark in `server.rs`).
- A listener lives on a 30 s lease. `Accept` renews it, and a held accepted connection keeps it (`docs/decisions/tcpd-listeners-hold-a-lease.md`).
- `TcpStream` has `read_timeout` and no timeout on `write`. An accepted stream borrows its listener's channel.
- Client replies are matched by order, not by connection id (`client.rs`).
- `tcpd` holds 32 connections and 4 listeners.
- Measured on #263's branch (TCG, x86_64, `plans/tcp-event-loop-server-results.md` there): with 16 silent connections `/` ran at 1.35 req/s on `httpd` and 35 on `evhttpd`; `/file` at `-c 8` was 28 to 47% slower on `evhttpd`. **Not re-run here.**

## Design

### Handoff

| Request | Sender | Effect | Reply |
|---|---|---|---|
| `Share{conn}` | the owner | records a ticket on the connection | `Shared{conn, ticket}` |
| `Adopt{conn, ticket}` | any channel | the sender becomes the owner | `Ack{conn}` |

- `Share` may leave a pending `send` or `recv` on the old channel. It clears the handed mark. A second `Share` replaces the ticket. A successful `Adopt` completes those old requests with `Closed(Local)` before the new owner's `Ack`; an idle shared connection is purged on the old channel.
- A ticket works once. A wrong conn or ticket answers `BadConnection` and changes nothing.
- Until `Adopt`, the connection is the sharer's: it can abort it, and its death or the 300 s idle reap ends it.
- After `Adopt`, the connection keeps its listener origin, so it still holds the lease.
- New frame tags are the next free ones; unused bytes stay zero. No new error code.
- The ticket stops a mistake or a casual guess. It is not a security boundary (`docs/decisions/tcp-connections-move-by-ticket.md`).

### Client (`protocol/tcp`)

- On an accepted stream, `share()` consumes it without closing and returns `(conn, ticket)`.
- `Tcp::adopt(conn, ticket)` returns a stream that borrows the caller's channel, so a worker keeps one channel for its life.
- `write_timeout(data, ms)` answers `None` when no chunk is taken within `ms`; the caller then aborts.
- After `close` or `abort` no reply of that connection is left on the channel.

### `poolhttp`

`poolhttp <port> <file> [workers]`, a disk app in `/bin`, x86 ports only. Workers default to 8 and are limited to 24, so that one request from each thread fits `tcpd`'s 32-message mailbox.

- The main thread accepts, shares, pushes `(conn, ticket)` on a queue (`Mutex` and `Condvar` from `usrlib::sync`) and accepts again. The queue needs no bound: every entry holds one of `tcpd`'s 32 connections. So the main thread never blocks on it and keeps renewing the lease.
- A worker pops an entry, adopts, serves and closes. A failed `Adopt` drops the entry.
- Each worker has its own `Tcp` and `Vfs` channel.
- Routes and statuses are `httpd`'s, through `http-protocol`. Deadlines are `evhttpd`'s: 5 s for the whole head, 30 s without write progress, then abort.
- `Spawn` passes no argument. Workers take what they need from statics.
- One line when it listens, none per request. Bare and `help` print the help.

Registration as for `httpd`: `Cargo.toml`, `USER_APPS`, `APP_DIRECTORIES` and its pinned tests, `xtask/arch-rules.txt` (`poolhttp: http-protocol tcp-protocol usrlib vfs-protocol`) and the `design-review` subsystem map.

## Milestones

### M0 — check the base and pin the behaviour
Confirm both prerequisites are on `main` and that `Mutex::new` and `Condvar::new` work in a `static`; record any difference from this plan. Host tests in `tcpd`: a request on another owner's connection answers `BadConnection`; an `Accept` right after `Accepted` is ignored; a held accepted connection keeps the lease.
Gate: `cargo xtask check`; `tcp_slirp`, `tcp_listen` and `tcp_http` pass on x86_64 and x86_32.

### M1 — `Share` and `Adopt` in `tcpd` and the wire
Wire first, in its own commit. Host tests: the rules above, ticket reuse, `Share` with a request pending, death of the sharer and of the adopter, the next `Accept` after `Share`, the lease after `Adopt`. Update `network-and-ip.md`.
Gate: `cargo test -p tcp-protocol`; `cargo xtask check`.

### M2 — the client
`share`, `adopt` and `write_timeout`, with host tests: two connections served one after the other on one channel leave no reply behind, including after a timed-out read and write. No caller yet: push M2 with M3.
Gate: `cargo test -p tcp-protocol`; `cargo xtask check`.

### M3 — `poolhttp`
The app, its registration and cases in `tcp_http.rs`: `/`, `/file` and a 404; with 2 workers, one silent connection does not delay a `GET /` beyond 1 s; eight concurrent clients get the whole body; a silent connection is closed after the head deadline; Ctrl-C while idle leaves no `poolhttp` thread in `ps`, and the port binds again after the lease. Delete `docs/todo/tcp-channel-per-connection.md`. Update `network-and-ip.md`.
Gate: `cargo xtask check`; `tcp_http`, `tcp_listen`, `rom_release` and the boot test pass on x86_64, x86_64-mmu and x86_32.

### M4 — compare
Add `poolhttp` to `ROSX_LOAD_SERVER` in `tcp_load.rs`, and a variable for its worker count. Measure `httpd`, `evhttpd` and `poolhttp` with 8 and with 24 workers on one commit and one host: the cases, request count and three runs of the #263 comparison. Write `plans/tcp-threaded-server-results.md` with commit, command, arch, host CPU and acceleration, median and spread, no thresholds. Include memory per server and the count of `segment ... not sent` and `Congested` lines.
Gate: `cargo xtask check`; the results are committed. Needs QEMU and `ab`.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head.

## Out of scope

- A pool that grows or shrinks, keep-alive (`docs/todo/httpd-keep-alive.md`), threads sharing one channel.
- A non-blocking VFS client (`docs/todo/non-blocking-vfs-client.md`). `vfsd` answers one request at a time, so `/file` is not expected to get faster.
- A port held by a program killed while a read is parked: `docs/todo/tcpd-dead-owner-holds-port.md`.
- A worker that panics is not replaced.
