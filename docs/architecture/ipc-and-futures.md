# IPC and futures

## Invariants

- Futures are notification-driven (time, task-completion, depth-one waitset aggregates); nothing polls on the preemption cycle.
- A waitset completes when any attached leaf future does, woken by the child-to-waitset cascade in `future/waitset_graph.rs`, which `FutureRegistry::notify_inner` runs after it wakes the waiters of the completed handle.
- Every future's owner, parent links, and group membership live in the one arena entry keyed by its slot — there are no parallel tables to disagree — and `reclaim_group` reads only that group's index, not the arena.
- The kernel never interprets message payloads; IPC messages signal and data rides the connection out-of-band through write/read/release tokens.
- `FutureRegistry::deliver` and `FutureRegistry::complete` stamp the future and wake it under one `FUTURE_SECTION` acquire; the handle's own waiters wake before the waitset cascade.

## Design

`future/` + `ipc/` — **notification-driven** futures (time, task-completion, depth-one waitset aggregates) and a mailbox IPC manager (bind/connect/send/receive); kernel-originated event delivery (`deliver_to_service`) wakes accepts on bound services; a waitset completes when any attached leaf future does, woken by a child-to-waitset cascade that lives in `future/waitset_graph.rs` over a narrow `FutureSlots` view of the arena and returns its effects (which parents to wake) to `FutureRegistry::notify_inner`; no polling on the preemption cycle. The task-completion future carries the terminated task's exit status — see the exit-status channel.

IPC consumers name only the future ports they use: `ForRegisteringFutures` (park a future) and `ForSettlingReceives` (deliver a message, abandon a parked receive, check liveness), bundled as `MailboxPorts`. `FutureRegistry::deliver` hands the message to the future through `Future::accept_message` and wakes its waiters in one registry operation under one `FUTURE_SECTION` acquire; the adapter names no concrete future type. `FutureRegistry::complete` is the same stamp-and-wake without a payload; it is the route `ForCompletingExpiredTimers` takes to expire a `TimeFuture`.

`ipc/` data family — messages signal; data rides the connection out-of-band via write/read/release tokens; the kernel never interprets message payloads.

The time future is a user-visible leaf: `TimerStart` (syscall number 1, `futures` domain) registers a `TimeFuture` owned by the calling task, arms it under `current_group_owner()` and answers with its packed handle. The handle is consumed by `WaitFuture` (a `TimeFuture` reports `Nothing`, so the out-pointer is ignored) or attached to a waitset like any other leaf; a timer cannot be cancelled, so a stale firing is a no-op the waiter ignores. Registry exhaustion answers `FutureCapacityExhausted` and registers nothing. The cost per call is one arena register plus one `BTreeMap` entry, O(log live timers); the timer queue and the expiry path in `Scheduler::step` are unchanged. The waitset attachment is what makes the timer a pacing tool rather than a sleep: `ipd` re-evaluates `Stack::next_deadline` after every wake, arms one timer per deadline and consumes the fired child under its own tag, so ARP retries and give-up run with no other traffic (`network-and-ip.md`, proof `ip_arp_retry`).
