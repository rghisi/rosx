---
priority: low
date: 2027-01-01
trigger: two suites must run at once on a host without containers
---

# Unique multicast addresses for host runs

The network tests in `tests-integration` use fixed multicast addresses, so two host runs can see each other's frames.
