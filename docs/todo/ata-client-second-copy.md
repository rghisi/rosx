---
priority: low
date: 2026-12-30
trigger: the next change to protocol/ata
---

# ata-client-second-copy

The `ata` client appends each `read_data` result to a second `Vec` (`protocol/ata/src/client.rs`). Only the `ata` CLI uses it, so `plans/ipc-copy-reduction.md` left it. It can use `read_data_into`.
