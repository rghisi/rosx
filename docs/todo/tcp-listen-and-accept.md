---
priority: normal
date: 2026-12-18
trigger: a use case needs the OS to accept inbound TCP connections
---

# tcpd: passive open (listen and accept)

`plans/tcpd.md` is active open only. Passive open needs LISTEN and SYN_RECEIVED states, a backlog, an `Accept` request on the `TCP` wire and simultaneous-open handling.
