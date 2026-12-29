---
status: decided
date: 2026-12-29
revisit-when: tcpd talks over a path that delays or duplicates segments, or an eviction is seen to reset a live peer
---

## Question

A `TimeWait` connection holds a slot and 16 KiB for 30 s. How does `tcpd` accept a new connection when the table is full of them?

## Chosen

Evict the `TimeWait` slot closest to its end, only when no slot is free (`plans/tcp-server-groundwork.md`, M5).

## Alternatives

A separate table of four-tuples without buffers follows RFC 793 more closely and costs more code. A shorter TIME_WAIT only moves the cap. A larger table alone does too.

## Consequences

Under load a connection can leave `TimeWait` early. A retransmitted FIN from its peer then draws a RST, and an old duplicate segment on a reused four-tuple is no longer held off.
