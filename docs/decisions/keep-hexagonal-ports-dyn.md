---
status: open
date: 2026-12-10
revisit-when: a benchmark shows a vtable call from `lifecycle/`, `mailbox_manager`, `ipc_manager` or `ForGroupMemory` on a hot path
---

# Hexagonal ports stay `dyn`

## Question
Should the `&'static dyn For*` ports of `lifecycle/`, `ipc/*` and `ForGroupMemory` become generics too?

## Chosen
No. They run on task exit and IPC setup, not per tick, and exist as test seams; making them generic costs type parameters, for example six on `Lifecycle`, for no measured gain.

## Alternatives
Bundle each group into one wiring trait with associated types, as P1 does for the scheduler.

## Consequences
A small residual `dyn` set remains by design. `Box<dyn Future>` and `KernelOutput` stay `dyn` because they are heterogeneous. The scheduler's set left this group with P1: the five scheduler ports ride the static `SchedulerWiring` (`ProductionWiring`), the former `KernelServices.timer_handler` is the `KERNEL_TIMER_COMPLETION` static, and `KernelServices.scheduler` holds the concrete `ActiveScheduler`.
