---
status: open
date: 2026-12-18
revisit-when: a client legitimately holds a connection without any request outstanding for longer than the reap interval, or the kernel gains a connection-teardown notice
---

## Question
How does `tcpd` learn that a client died while its connection sat idle?

## Chosen
There is no teardown notice on the wire; a closed IPC connection shows up only as a failed send (`docs/architecture/exit-status-and-ownership.md`). `tcpd` evicts a client's connections when a reply send fails. A connection that has no request outstanding of its own and has seen no client request for 300 s is aborted with a RST, because a client that is not asking is dead or not reading and `tcpd` cannot tell which. Pending sends and receives, and therefore attendance, are tracked per connection; a request on one connection does not keep another connection of the same owner alive.

## Alternatives
No reaping (a dead client's connection and its buffers live until the peer closes); a longer or shorter interval; a keep-alive probe to the peer (does not detect a dead local client).

## Consequences
A client that parks one connection for more than 300 s without a request of its own loses only that connection; the `tcp` CLI and a later `telnet` always keep a `Recv` outstanding, so they are not affected. The cost of a dead idle client is bounded to 300 s of one connection's 16 KiB of buffers.
