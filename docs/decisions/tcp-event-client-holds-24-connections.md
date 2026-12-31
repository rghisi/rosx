---
status: decided
date: 2026-12-30
revisit-when: the mailbox depth changes, a server needs more than 24 connections at once, or the backlog overflows under load
---

## Question

A client mailbox holds 32 messages, and `tcpd` aborts all connections of a client whose mailbox is full. How many connections may one event client hold?

## Chosen

24, with at most 32 requests in flight (`plans/tcp-event-loop-server.md`). One request per connection plus one `Accept` leaves seven places for closes that answer twice.

## Alternatives

A deeper mailbox is a kernel change. Several channels per program are the other server design. A `tcpd` that keeps replies until the mailbox drains needs a queue and a wake-up it does not have.

## Consequences

One event server serves at most 24 of the 32 connection slots; further peers wait in the backlog.
