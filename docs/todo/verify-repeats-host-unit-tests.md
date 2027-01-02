---
priority: low
date: 2027-01-01
trigger: the next change to `run_tests` in `xtask`
---

# verify runs the host unit tests once for each port

`run_tests` uses `cargo test --workspace` for each port, after the gate ran the same unit tests. The cost is not measured.
