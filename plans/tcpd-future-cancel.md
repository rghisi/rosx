# FutureCancel in the TCP path and the serve loops — release the futures the caller no longer wants

> **Status:** planned (2026-12-19). Written against `claude/tcpd-future-cancel@c2c3c1b` — the head of the tcpd branch (PR #231) merged with `main@3d67548` (FutureCancel, PR #229). Nothing in this plan is built yet. This plan **depends on PR #231**: every file it edits except `apps/ipd` and `apps/ne2kd` is created or reshaped there, so it stacks on that PR and rebases after it merges.
> **Origin:** `plans/future-cancel.md` lists "TCP and `tcpd`, the largest later consumer" under Out of scope, and the tcpd plan (PR #231) declared FutureCancel "not required" before it landed. Two decisions recorded in `plans/tcpd-impl.md` are workarounds for the missing release: M5's per-connection `Send`/`Recv` pending shape and M6's "the timed-out `Recv` resume reuses the outstanding posted future" (whose companion reply "may stay in the mailbox"). The serve loops carry the same workaround in older code.
> **Evidence base:** `usrlib/src/syscall.rs:118` (`future_cancel`), `usrlib/src/error.rs:78,224,248` (`IpcReceiveError::Cancelled`, `TaskExitError::Cancelled`, `CancelError`), `protocol/tcp/src/client.rs` (the whole `TcpStream`), `apps/tcpd/src/main.rs:52-123` (`run_loop`), `apps/tcpd/src/server.rs:192-204,357-378` (`on_close`, `complete`), `apps/ipd/src/main.rs:389-416`, `apps/ne2kd/src/main.rs:207-252`, `docs/architecture/network-and-ip.md:9` (the retain convention, already updated by #229), `docs/todo/serve-loops-can-cancel-instead-of-retaining-accepts.md`, `plans/future-cancel.md`, `plans/tcpd-impl.md` (M5, M6, M7 decisions).
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/network-and-ip.md` first; run the `design-review` skill before M1 (it changes a subsystem's behaviour at a protocol edge, though not the wire).

## Goal

A. `TcpStream::close`/`abort` release a pending receive with `FutureCancel` instead of reusing it as the vehicle for the Close reply, then wait for the Close outcome on a fresh future, draining (and releasing) any message queued ahead of the `Ack`. The M6 "reuse the outstanding future" decision is superseded.

B. The three serve loops (`tcpd`, `ipd`, `ne2kd`) cancel an orphaned pending future wherever the loop drops one without firing it — the waitset-attach failure paths and the timer `retain` drops — instead of leaking it parked until task death.

C. Guest proof: `tcp_slirp` pins the close-with-timed-out-`Recv` sequence and a second stream working afterwards, on both arches; the `ipd`/`ne2kd` loop change rides the existing network suites.

Not changed: the `protocol/tcp` wire, `system`, `protocol/*`, new `unsafe`, the 486 floor, and the retain-accept-futures convention itself — the loops still retain across iterations; only orphans get cancelled.

## Today

- `TcpStream::finish` (`protocol/tcp/src/client.rs:302`): with `self.pending` set (a `read_timeout` that timed out), Close's reply is awaited **on the pending receive future**. The daemon answers a `Close` with `Ack` and, when a `Recv` was pending on the connection, a second `Closed { reason: Local }` (`apps/tcpd/src/server.rs:192` → `complete` at `:357`). If the deferred `Data` for that pending `Recv` landed first, the reused future completes with `Data`, `finish` maps it through `_ => Ok(())` — the app's unread bytes are consumed as the Close outcome — and the `Ack` stays parked, swallowed by the next future on that connection. This is the race `plans/tcpd-impl.md` M6 accepted and M7's `tcp_slirp` tolerates with retries.
- Serve loops drop pending futures without cancel on their error paths, and a future dropped without cancel swallows its next message (`docs/architecture/network-and-ip.md:9`): `apps/tcpd/src/main.rs:74` (accept), `:79` (ipd receive), `:81` (timer `retain`); `apps/ipd/src/main.rs:409`, `:414`, `:416`; `apps/ne2kd/src/main.rs:225` (accept), `:234` (IRQ event accept). The fired paths (`wait_for_message`/`wait_future` first) are not orphans and stay as they are.
- `Syscall::future_cancel(handle) -> Result<(), CancelError>` exists (`usrlib/src/syscall.rs:118`) with `CancelError { AlreadyCompleted, NotCancellable, Consumed }`; a cancelled-while-blocked future reports `IpcReceiveError::Cancelled` (`usrlib/src/error.rs:78`). #229's kernel tests pin the contract: `AlreadyCompleted` leaves the delivered message for `WaitFuture`, and a cancelled parked future takes no later message.
- **Unverified:** (each settled at M0)
  1. The exact reply sequence `Server` emits for a `Close` in each pending state — pending `Recv`, pending `Send`, nothing pending — as a host transcript test, since `finish`'s drain loop must know what it may skip.
  2. When `waitset_attach` can actually fail (capacity, generation), which bounds how real the orphan leak is; the answer is recorded, and the fix stays regardless.
  3. That `future_cancel` on a future whose message was already delivered answers `AlreadyCompleted` **and** the message is still retrievable once — the drain path depends on it; settle by citing #229's kernel test and one host-level check of the `usrlib` mapping.
  4. That no current guest test depends on `finish` consuming a `Data` as the Close outcome (the tcp commands print what `read` returns; a `Close` outcome of `Ok` is all they see). Settle by reading `apps/tcp/src` and `tests-integration/tests/tcp_slirp.rs`.

## Design

### `TcpStream::finish` (`protocol/tcp/src/client.rs`)

1. Encode and send the request, `release_outbound` — as today.
2. If `self.pending` is set: `Syscall::future_cancel(future)`.
   - `Ok(())` — the future is released; no message will ever complete it.
   - `Err(AlreadyCompleted)` — consume it with the existing `recv_reply`-shaped drain: a `Data` outcome drains and releases its data object, any other outcome is discarded; then continue. The bytes belonged to a read the app abandoned by closing; releasing the object is the polite teardown.
   - `Err(Consumed)` — `TcpClientError::Transport`.
   - `Err(NotCancellable)` — unreachable for a receive future; map to `TcpClientError::Transport` and let a guest test that ever hits it say so.
3. Post a fresh `ipc_receive_message` and wait in a loop: `Ack` → `Ok(())`; `Failed(BadConnection)` → `Ok(())` (close is idempotent at the edge, the M6 mapping); `Data`/`Eof`/`Failed(other)` → drain-release and keep waiting; a syscall error on the fresh future → `Transport`. The loop terminates because the daemon always answers a `Close` on a live connection, and a dead one fails the send or the receive.
4. `read_timeout`'s timeout path **keeps** stashing the pending future: there the receive is still meaningful and reuse across `read` calls is the feature. Only the terminal requests (`close`, `abort`) release it.

The M6 decision bullet ("the timed-out `Recv` resume reuses the outstanding posted future") is superseded for `finish` and stays for `read`; the impl log records the supersession.

### Serve loops (`apps/tcpd`, `apps/ipd`, `apps/ne2kd` `main.rs`)

One pattern, applied at every site listed in **Today**: before `X_future = None` on an attach-failure path, `Syscall::future_cancel(handle)`; the timer `retain` becomes an explicit drain that cancels every handle whose re-attach failed (a fired handle is already consumed and is never in that set). `Syscall::future_cancel` takes no receiver, so no borrow reshaping is needed; the result is deliberately ignored on these paths — `AlreadyCompleted` means the future fired and the waitset lost the race, which the loop already survives by sleeping and re-arming.

What does **not** change: the loops keep retaining their accept futures across iterations (the convention at `docs/architecture/network-and-ip.md:9` and its todo stand — rewriting a healthy loop to cancel-on-purpose is still not worth it).

### Tests

- `apps/tcpd` host tests: the M0 transcript pins (item 1 of **Unverified**) become permanent regression tests next to the existing `Server` tests — they need no production surface, they drive `Server` as today's tests do.
- `protocol/tcp` host tests: the existing outcome-mapping tests stay; `finish` itself is syscall-bound and not host-testable — its proof is the guest suite (M3).
- Guest: `tcp_slirp` gains, after the existing echo exchange, a deterministic sequence — `read_timeout` against silence answers the timeout, `close` completes `Ok`, and a **second** `TcpStream` to the same listener connects, echoes and closes `Ok`. The second stream proves the daemon survived the cancelled future and the drained messages; today's first-attempt `tcp not configured` retry tolerance is untouched.

## Milestones

### M0 — pin the behaviour

Host tests on unchanged production code; every **Unverified** item settled in the evidence log:

1. `Server` transcript tests for `Close` in each pending state (pending `Recv`, pending `Send`, clean) and for the deferred-`Data`-then-`Close` sequence, asserting the exact `Action` sequence.
2. The `waitset_attach` failure conditions read out of the kernel and recorded.
3. The `AlreadyCompleted`-leaves-the-message citation: the #229 kernel test name and the `usrlib` mapping check.
4. The read of `apps/tcp/src` and `tcp_slirp.rs` for item 4, recorded.

Gate: `cargo test -p tcpd` green with the new tests; `cargo xtask check` green.

### M1 — `TcpStream::finish` cancels and drains (`protocol/tcp`)

Run `design-review` first (behaviour change at a protocol edge; the wire itself is untouched). Edit `finish` per the Design; supersede the M6 bullet in `plans/tcpd-impl.md`'s successor log. Gate: `cargo xtask check` green; `cargo test -p tcp-protocol` green.

### M2 — the serve loops cancel their orphans (`tcpd`, `ipd`, `ne2kd`)

The one pattern at every site in **Today**, including the timer `retain` drains. Gate: `cargo xtask check` green (it builds all three for both arch surfaces); no behaviour change on the happy paths, so no new guest proof beyond M3's rides.

### M3 — guest proof (`tests-integration`)

Extend `tcp_slirp` with the timeout → close → second-stream sequence; run it plus `ip_slirp` and `ip_arp_retry` (the `ipd`/`ne2kd` loops sit under them) on x86_64 and x86_32, one arch at a time, through the `qemu-integration-debugging` and `xtask-verify` skills. Gate: those suites PASS on both arches; `cargo xtask check` green.

### M4 — documentation

`docs/architecture/network-and-ip.md`: one clause on the invariant line or the daemon paragraphs saying a serve loop cancels an orphan it drops on an error path — the kernel fact on line 9 stays as it is. Check whether the tcpd architecture paragraph's race sentence needs the supersession recorded; if it names the retry tolerance, update it. Gate: `cargo xtask check` green; the grep gate of M8-style doc changes is not needed (no non-goal list moves).

### V — merge evidence

`cargo xtask verify` through the `xtask-verify` skill on the final head; verdict, head SHA, exit code and elapsed seconds in the evidence log. Run the `retro` step report.

## Out of scope

- Rewriting the loops to cancel accept futures on purpose: `docs/todo/serve-loops-can-cancel-instead-of-retaining-accepts.md` stands (retained futures work and cost nothing).
- A `Drop` impl on `TcpStream` cancelling its pending future: the type has no `Drop` today, task death sweeps the future, and adding one is new production surface for a one-shot CLI's benefit.
- Dropping the `UNWATCH` ack: `docs/todo/inputd-unwatch-ack-can-go.md` (a `protocol/input` ABI change).
- Cancelling task-completion futures or waitsets: refused by design in #229 (`Kill`, `WaitsetDrop`).
- The `tcp` CLI's retry tolerance for `tcp not configured`: a start-up ordering property of `tcpd`, unrelated to futures.
