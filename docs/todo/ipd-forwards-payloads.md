---
priority: low
date: 2026-12-30
trigger: network throughput is measured and the relay copies in ipd show in it
---

# ipd-forwards-payloads

`ipd` copies each TCP payload through itself. With a data pass-through operation (`docs/todo/ipc-data-pass-through.md`), on receive it could read the headers and hand on the rest, because an object keeps its read position. On send it could put its headers in the message and hand `tcpd`'s object to `ne2kd`, which is a `net-protocol` wire change. A segment is at most 1460 bytes, so measure syscall and switch cost first.

Noted in `plans/ipc-copy-reduction.md`.
