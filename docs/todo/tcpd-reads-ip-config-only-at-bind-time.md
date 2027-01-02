---
priority: low
date: 2026-12-23
trigger: a caller needs `ip config` after tcpd start to work without a retried first connection
---

# tcpd reads the IP configuration only at bind time

tcpd claims protocol 6 and reads the local address from the `Status` reply
its bind-time `request_status` gets. A later `ip config` is never pushed to
tcpd, so the first client connection after a late configuration answers
`NotConfigured` (the `on_connect` path then asks for a fresh status, and the
second connection succeeds). The B1b cases of `plans/ipc-bug-fixes.md` hit
this as a 240 s `run_command` retry burn per case and work around it by
configuring ipd before starting tcpd; `tcp_slirp` now does the same instead
of absorbing the failure with retries.

Possible directions: ipd pushes a status event on configuration change, or
tcpd re-requests status when a connection attempt finds the core
unconfigured and replays the request once the fresh status lands.
