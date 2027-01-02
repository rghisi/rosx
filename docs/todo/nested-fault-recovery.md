---
priority: normal
date: 2027-01-01
trigger: an exception occurs while reporting or handling another exception
---

# Nested ordinary-fault recovery is not implemented

The twin's fault path reports and ends a program or halts; it does not claim recovery from a nested ordinary exception. Define and test the IST, stack and lifecycle behavior required for nested faults before attempting recovery.
