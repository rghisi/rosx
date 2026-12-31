---
priority: low
date: 2026-12-31
trigger: a workload needs connection isolation or backpressure beyond one event-loop task's 24-connection and 32-request bounds
---

# TCP: channel per connection

`evhttpd` serves many connections through one `EventListener` channel and one task. A second design gives each connection its own channel, with threads or workers owning the blocking client API. Compare that design when the single-channel bounds or a blocking VFS read become the limiting factor; do not move a connection between channels in the event-loop implementation.
