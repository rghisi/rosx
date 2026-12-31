---
priority: low
date: 2026-12-27
trigger: a use case needs one program to serve several accepted TCP connections at once
---

# tcpd: serve several connections at once

`Server` now keys pending `send` and `recv` state per connection, while `connect` and `accept` remain per owner. The remaining barrier to one program serving several accepted connections at once is the blocking `TcpListener`/`TcpStream` client API: `TcpListener::accept` hands back a stream that borrows the listener, so the borrow checker enforces one connection at a time. The event client and `evhttpd` are the planned consumers of the per-connection daemon state.
