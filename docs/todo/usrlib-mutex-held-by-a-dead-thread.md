---
priority: low
date: 2026-12-31
trigger: a threaded server where a worker can panic while it holds a lock
---

# A mutex held by a dead thread stays held

A thread that panics ends alone. A `usrlib::sync::Mutex` it holds is never released, so the other threads wait forever. Ctrl-C still ends the program.
