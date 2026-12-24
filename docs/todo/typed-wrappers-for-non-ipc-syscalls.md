---
priority: low
date: 2026-12-24
trigger: the first app needs an owning wrapper for a task, process, timer or device, or the raw-surface closure is revisited by decision
---

# Typed wrappers for the non-IPC syscalls

Parked in `plans/usrlib-ipc-api.md`'s out-of-scope list. Most non-IPC entries
already have typed results and handles (`irq_subscribe`, `waitset_create`,
`kill`, `spawn`); what is missing are the owning types that release the
resource on drop — the wrappers the plan lists for tasks, processes, time and
devices — the way `Connection` owns a connection and `DataObject` owns a data
object.
