---
priority: low
date: 2027-01-01
trigger: a full local run of every port is wanted often enough to matter
---

# Run the verify ports in parallel

Build the ports one after another, then run their integration suites side by side. `x86_64` and `x86_64-mmu` write one ROM file (`docs/todo/x86-64-ports-share-one-rom-path.md`). Check fixed multicast addresses in `tests-integration` and the load-sensitive cases in `plans/integration-flakiness-assessment-2026-11-20.md` first.
