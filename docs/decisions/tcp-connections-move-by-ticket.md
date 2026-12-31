---
status: decided
date: 2026-12-31
revisit-when: mutually untrusted programs share a machine, or the kernel tells a service which program a channel belongs to
---

## Question

How does a `tcpd` connection move to another channel of the same program?

## Chosen

The owner asks for a ticket, and the new channel presents it (`plans/tcp-threaded-server.md`). `tcpd` cannot tell which channels belong to one program.

## Alternatives

The owner names the target channel, which puts a kernel handle in the public API and needs the target known to `tcpd` first; each worker accepts on a shared listener, which needs a way to share the listener instead.

## Consequences

A ticket is a small number: it stops mistakes, not an attacker. A handoff costs one request and one reply on each side.
