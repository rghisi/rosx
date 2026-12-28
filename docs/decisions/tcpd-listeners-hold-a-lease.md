---
status: decided
date: 2026-12-27
revisit-when: the kernel gains an IPC teardown notice, or a listener must outlive a client that keeps renewing without serving
---

## Question

How does a TCP listener's port free when the program that listened dies while waiting in `accept`?

## Chosen

A listener holds its port on a 30-second lease, renewed by every `Listen` and `Accept` from its owner, and kept alive by `tcpd`'s tick while the owner holds a connection accepted from it that has not started closing: every accepted connection remembers the listener it came from, and a listener with any such live connection never expires. A program serving one accepted connection past the lease therefore keeps its listener and its queued peers. The `TcpListener` client resends `Accept` every 10 s while it waits, so a living waiter keeps the lease; a dead owner stops resending, and `tcpd`'s tick closes the expired listener, RSTs its pending and queued slots, and frees the port. `Close` or `Abort` with a listener id releases it at once.

## Alternatives

Free the port when the IPC peer dies — there is no teardown notice on the wire and a failed send is the only signal, and a parked `Accept` has nothing to send. Keep the listener forever — a dead owner holds its port for the machine's uptime. Probe the owner from `tcpd` — there is nothing local to probe; the owner is a user task whose liveness shows only in its requests.

## Consequences

A port held by a program killed in `accept` stays occupied for at most 30 s after its last renewal — `tcp_listen` proves it: the test sees the listening needle before it sends Ctrl+C, the port answers `PortInUse` at once after the kill, and a third run binds after a 32 s wait. A living waiter's 10 s resend cycle keeps its listener indefinitely, so the lease expires only for owners that stopped asking. A connection accepted from a listener holds its lease while it lives and is not closing, so an owner killed while serving keeps its port until that connection is cleaned up — by the peer's FIN or RST, by a failed reply send, or by the 300 s idle reap of a connection with no request parked — after which the lease expires on the next tick. Connections that were queued but never accepted hold nothing: they are still RST 30 s after the last renewal. The listener table is four entries, so four dead listeners cost four slots for at most 30 s each.
