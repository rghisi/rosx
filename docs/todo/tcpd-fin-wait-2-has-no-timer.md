---
priority: low
date: 2026-12-29
trigger: connections stuck in FinWait2 show up in the slot table, or tcpd faces peers that never send a FIN
---

# tcpd: a closed connection in FinWait2 has no timer of its own

After `close`, a peer that acknowledges the FIN and never sends its own leaves the slot in `FinWait2`. Only the 300 s idle reap frees it, and that skips an owner with any request parked (`attended` is per owner, `apps/tcpd/src/core.rs`), so a busy server can keep such a slot without limit. Found by reading the code; no test shows it.
