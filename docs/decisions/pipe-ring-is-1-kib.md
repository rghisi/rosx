---
status: decided
date: 2026-12-23
revisit-when: a bulk pipe is too slow in real use, or a program needs unsplit writes above 1024 bytes
---

## Question
How large is the ring of one pipe (`RING_BYTES`)?

## Chosen
1024 bytes (the maintainer, 2026-12-23). The ring is a buffer for speed: delivery does not depend on its size.

## Alternatives
4096 bytes, the value before: bulk transfers are 3.5 to 4 times faster, and 16 open pipes hold 64 KiB. 512 bytes: saves 8 KiB more and loses about 40% of the bulk speed.

The numbers come from one QEMU host, with a temporary probe: an 8 MB bulk transfer in 4096-byte calls, median of 4 runs.

| `RING_BYTES` | x86_64 | x86_32 | Ring memory with 16 pipes |
|---|---|---|---|
| 512 | 4.2 MB/s | 3.1 MB/s | 8 KiB |
| 1024 | 6.8 MB/s | 5.5 MB/s | 16 KiB |
| 4096 | 24 MB/s | 22 MB/s | 64 KiB |

500 short lines (about 27 bytes each) took the same time, within noise, from 32 bytes up.

## Consequences
Bulk pipe transfers are slower. A write above 1024 bytes goes in several pieces, and another writer of the same pipe can write between them.
