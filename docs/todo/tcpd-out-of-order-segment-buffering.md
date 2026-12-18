---
priority: low
date: 2026-12-18
trigger: a lossy path makes tcpd drop in-window segments often enough to show in transfer time
---

# tcpd: buffer out-of-order segments

`plans/tcpd.md` drops segments that arrive ahead of `rcv_nxt` and answers a duplicate ACK; the peer retransmits. Keeping them in a small reassembly list saves those retransmissions.
