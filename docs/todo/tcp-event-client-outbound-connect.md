---
priority: low
date: 2026-12-30
trigger: an event-loop program needs to open a connection, such as a proxy
---

# tcp event client: outbound connect

The event client of `plans/tcp-event-loop-server.md` accepts connections only. `tcpd` keeps one pending `connect` per owner.
