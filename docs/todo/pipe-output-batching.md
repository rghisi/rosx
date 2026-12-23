---
priority: low
date: 2026-12-20
trigger: the pipe throughput benchmark shows per-line round trips dominating, or an app needs a flush
---

# Pipe output is one round trip per `println!`

`plans/kernel-pipes.md` sends each formatted write as its own request and waits for the reply, so no flush point exists. Batching in `usrlib::stdio` would buffer writes and flush at a size threshold, before blocking on stdin, at exit and on panic, and would need the flush edge cases specified. Measure first with the M5 window.
