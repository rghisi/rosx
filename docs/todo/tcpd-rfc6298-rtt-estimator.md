---
priority: low
date: 2026-12-18
trigger: tcpd talks to peers with very different round trip times, or the fixed 1 s initial RTO costs a visible stall
---

# tcpd: RTT estimation

`plans/tcpd.md` uses a fixed 1 s initial RTO doubling to 8 s. RFC 6298 (SRTT and RTTVAR) is integer arithmetic and fits the 486 floor; add it with Karn's rule when the fixed value hurts.
