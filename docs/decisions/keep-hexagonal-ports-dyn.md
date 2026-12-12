---
status: open
date: 2026-12-12
revisit-when: a benchmark shows a vtable call from `lifecycle/`, `mailbox_manager`, `ipc_manager` or `ForGroupMemory` on a hot path
---

# Hexagonal ports stay `dyn`

## Question

Should the `&'static dyn For*` ports of `lifecycle/`, `ipc/*` and `ForGroupMemory` become generics too?

## Chosen

No. They run on task exit and IPC setup, not per tick, and exist as test seams; making them generic costs type parameters, for example six on `TaskLifecycle`, for no measured gain. `plans/static-dispatch-platform-v2.md` prices its budget on the kernel-entry rows; these ports are not on one.

## Alternatives

Bundle each group into one wiring trait with associated types, as S2 does for the scheduler ports.

## Consequences

A small residual `dyn` set remains by design. `Box<dyn Future>` and `KernelOutput` stay `dyn` because they are heterogeneous. The scheduler's five ports leave this group in S2: they ride the static `SchedulerWiring`, and the kernel-side adapters in `kernel_ports.rs` become the production wiring's ZST bundle. Re-created from the PR #216 text (`plans/static-dispatch-platform.md`, abandoned); that plan's implementation is not evidence for this record.