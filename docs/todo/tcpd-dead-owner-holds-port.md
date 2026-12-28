---
priority: low
date: 2026-12-28
trigger: the kernel gains an IPC teardown notice, or a use case needs a dead owner's port reclaimed before its peer closes the connection
---

# tcpd: a dead owner can hold its port indefinitely

A program can die while a `read` is parked: the parked receive keeps the connection `attended`, so the 300 s idle reap skips it, and a connection accepted from a listener renews that listener's lease — a silent peer causes no failed send, and `tcpd` has no IPC teardown notice. The port stays `PortInUse` and the listener stays open to new peers for as long as the peer keeps the connection open. A dead owner waiting in `accept` is already covered (its lease expires 30 s after the last renewal, `tcp_listen` proves it); the gap is a dead owner *holding a connection*. A full fix needs a kernel-side teardown notice (or an owner-liveness probe at the IPC boundary), which is more than `plans/tcp-listen-and-accept.md` carries; the limit is stated in `docs/decisions/tcpd-listeners-hold-a-lease.md` and `docs/architecture/network-and-ip.md`.
