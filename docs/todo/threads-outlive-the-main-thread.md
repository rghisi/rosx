---
priority: normal
date: 2026-12-31
trigger: a threaded program that can end or panic while its workers still run
---

# Threads keep running after the main thread ends

The shell waits on the main task's completion. When it returns or panics, other threads of the program keep running and keep its memory, and no handle is left that the shell kills. `plans/futex-locks.md` changes only `Kill`.
