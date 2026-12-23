---
priority: normal
date: 2026-12-23
trigger: a program needs its spawned tasks' output to reach a piped stdout
---

# Spawned tasks cannot write the process's stdio pipe

`usrlib`'s stdio pipe path caches one kpiped connection per process
(`STDOUT_CONNECTION` in `usrlib/src/stdio.rs`). A connection records its
`client_task` at `ipc_connect`, and `IpcManager::send_message` routes a
message to the server mailbox only when the caller is that task; a message
from any other task routes into the client's own mailbox instead. So when a
spawned task prints to a piped stdout, its write request lands in the main
task's mailbox, and the printing task's own receive future consumes it as a
bogus reply — a `Protocol` error that `stdio::print` swallows. The bytes
never reach kpiped: under `threads | wc`, the workers' `S1 WORKER` and
`S2 spin ticks` lines vanish entirely while main's lines count normally
(observed 2026-12-23 while building the review-round pin for PR #245; the
same misrouting is the threads app's S3 scenario,
`worker_message_misrouted_not_rejected`). On a console stdout the workers'
prints work, because the console path needs no connection.

The fix needs a decision first: per-task stdio connections (each task
`ipc_connect`s, and the close protocol must track every end), a
group-scoped connection that `send_message` accepts from any member, or a
pipe-write path that needs no IPC connection at all. Pre-existing — not
introduced by the user-task-entry plan — and the no-detach decision and its
pin do not depend on it: the pin rides main's prints.
