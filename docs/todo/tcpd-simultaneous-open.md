---
priority: low
date: 2026-12-27
trigger: a use case needs two peers opening to each other at the same moment
---

# tcpd: simultaneous open

A SYN-ACK for a listened port is not a connection request and keeps drawing today's RST; only a bare SYN (SYN without ACK) takes the listen path. Simultaneous open — both peers sending a bare SYN at the same moment — needs a `SynReceived` slot to accept the peer's SYN-ACK as the opening segment and complete without a SYN-ACK of its own. Out of scope for `plans/tcp-listen-and-accept.md`, which pins the today-answer with `a_syn_ack_to_a_listening_port_still_draws_a_rst`.
