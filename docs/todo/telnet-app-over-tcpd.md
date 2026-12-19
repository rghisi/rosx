---
priority: normal
date: 2026-12-18
trigger: plans/tcpd.md merged and executed
---

# telnet app on top of the tcp client

The `tcp` CLI from `plans/tcpd.md` is a one-shot client. A telnet-style app multiplexes keyboard and socket, handles IAC negotiation (or ignores it) and needs the waitable input read in `docs/todo/waitable-input-read-for-telnet.md`.
