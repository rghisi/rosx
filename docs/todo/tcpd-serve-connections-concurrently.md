---
priority: low
date: 2026-12-27
trigger: a use case needs one program to serve several accepted TCP connections at once
---

# tcpd: serve several connections at once

`Server` keeps one pending `connect`, `send`, `recv` and `accept` per owner, so a program serves one accepted connection at a time — and `TcpListener::accept` hands back a stream that borrows the listener, so the borrow checker enforces it. Serving several connections at once needs the pending state keyed per connection rather than per owner, or a multiplexed receive that answers whichever connection arrives first.
