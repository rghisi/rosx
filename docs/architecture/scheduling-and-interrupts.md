# Scheduling and interrupts

## Invariants

- Kernel code runs with IF=0 except idle `hlt` and the user-return boundaries; scheduler, future-registry and mailbox mutations are `IrqGuard` sections, and the `[IRQGUARD]` re-entry tripwire must stay silent.
- Level-triggered event IRQ lines stay masked after dispatch until the driver calls `IrqClear` after clearing its device's interrupt source; only edge registrations (timer, keyboard) auto-unmask.
- `Kernel::maybe_resched()`, consulted only at the timer-IRQ tail and the syscall-exit wrapper tail, is the sole forced-context-switch decision point; wakers only raise the resched request through the `ForRequestingResched` port.
- Task stacks are watermark-filled and verified at every switch-out; exhaustion panics with the task name.
- Every `LoadElf` request carries an argv blob whose argv0 names the task.

## Design

Interrupt discipline — kernel code runs with IF=0 except idle `hlt` and the user-return boundaries (`iretd`/`SFMASK`); the scheduler, future registry, and mailbox manager mutations are `IrqGuard` sections (`kernel/src/irq_guard.rs`) whose re-entry tripwire prints `[IRQGUARD]` and must stay silent. Event-subscribed IRQ lines are level-triggered-safe: dispatch masks and signals EOI, delivers the event frame, and **stays masked** — the driver re-arms via the `IrqClear` syscall only after clearing its device's interrupt source (unmasking while the device still asserts livelocks the CPU). Edge registrations (timer, keyboard) keep the dispatch-time auto-unmask. Forced context switches have a single site: wakers raise the resched request through the `ForRequestingResched` port and `Kernel::maybe_resched()`, consulted only at the timer-IRQ tail and the syscall-exit wrapper tail, is the sole decision point — intent survives non-preemptible windows uncleared (`plans/stack/deferred-reschedule-impl.md`).

The resched request is one `ReschedFlag` (`kernel/src/state.rs`, a `KernelCell<bool>` — no atomic, the flag is touched only with IF=0 on one core) created in `kernel_services::init`, held by `KernelServices` and by the scheduler waker, and cleared by `Kernel::setup` so a wake before the kernel exists cannot leak into the first `maybe_resched`. `maybe_resched` peeks, checks preemption, and only then clears: a pending request survives a non-preemptible window. The arch timer handlers raise the request through the `kernel::request_resched()` facade; nothing sets a flag through the `Kernel` singleton. The arch timer handlers call `request_resched` only after `Kernel::new` has initialized `KernelServices`: both arches register or load the timer path from `Cpu::setup`, which `Kernel::setup` runs after `Kernel::new` — the handler cannot fire against an uninitialized `services()`.

The scheduler is pluggable by trait at boot: `KConfig.scheduler_factory` is a `fn(SchedulerPorts) -> Box<Scheduler>` (`mfq_scheduler` in production), and `Kernel::new` builds the five ports — context switcher, timer handler, time source, timer expiry, task manager — from the kernel-side adapters in `kernel/src/kernel_ports.rs`. `scheduler/` names no kernel static. `Kernel::without_preemption` is the one place that switches preemption off and back on around a window (`schedule_with_task_handle`, `kill_task`); `start` and `terminate_with_status` keep an explicit one-way `forbid_preemption()` — `start` hands preemption to the first context edge, `terminate_with_status` never returns.

`elf/` — loads standalone user-space ELF binaries into tasks (`TaskFactory::elf`).

`task/` + `task_manager/` — task lifecycle, context switch, preemption. Task stacks are sentinel-watermark-filled and verified at every switch-out (deep-watermark scan + saved-SP-vs-guard check sized to one swap frame): exhaustion panics with the task name — a permanent tripwire, like `[IRQGUARD]`. Every `LoadElf` request carries an argv blob whose argv0 is the program's identity, and the kernel names the task from it (`TaskName`, a 32-byte inline buffer, truncated on a char boundary) — every task carries its program name.
