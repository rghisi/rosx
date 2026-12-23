---
priority: low
date: 2026-12-22
trigger: an `ip` send is seen to be lost when the client exits or disconnects at once
---

# ip-send-lost-on-early-disconnect

`SendIp` has no reply. A client that disconnects or exits before `ipd` reads the payload frees it with the connection. Unverified: found by reading `protocol/ip/src/client.rs` while planning `plans/ipc-bug-fixes.md`. A fix needs an acknowledgement on the wire.
