---
status: decided
date: 2026-12-27
revisit-when: the kernel gains an IPC teardown notice, or a listener must outlive a client that keeps renewing without serving
---

## Question

How does a TCP listener's port free when the program that listened dies while waiting in `accept`?

## Chosen

A listener holds its port on a 30-second lease, renewed by every `Listen` and `Accept` from its owner. The `TcpListener` client resends `Accept` every 10 s while it waits, so a living waiter keeps the lease; a dead owner stops resending, and `tcpd`'s tick closes the expired listener, RSTs its pending and queued slots, and frees the port. `Close` or `Abort` with a listener id releases it at once.

## Alternatives

Free the port when the IPC peer dies — there is no teardown notice on the wire and a failed send is the only signal, and a parked `Accept` has nothing to send. Keep the listener forever — a dead owner holds its port for the machine's uptime. Probe the owner from `tcpd` — there is nothing local to probe; the owner is a user task whose liveness shows only in its requests.

## Consequences

A port held by a program killed in `accept` stays occupied for at most 30 s after its last renewal — `tcp_listen` proves it with an immediate `PortInUse` and a third run that binds after a 32 s wait. A living waiter's 10 s resend cycle keeps its listener indefinitely, so the lease expires only for owners that stopped asking. The listener table is four entries, so four dead listeners cost four slots for at most 30 s each.
