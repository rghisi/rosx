---
priority: low
date: 2026-12-18
trigger: tcpd carries bulk transfers, or a peer on a lossy path shows retransmission storms
---

# tcpd: congestion control

`plans/tcpd.md` caps the send window at 4 × MSS and has no slow start or AIMD. That is fine on a LAN or slirp and wrong on a long path. Replace the fixed cap with slow start, congestion avoidance and fast retransmit when bulk transfer matters.
