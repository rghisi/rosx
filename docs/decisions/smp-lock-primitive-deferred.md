---
status: open
date: 2026-12-09
revisit-when: work on a second CPU starts
---

## Question
The kernel's cross-context exclusion today is IF=0: every critical section runs with
interrupts masked, so no other kernel context can interleave. On more than one CPU, IF=0
excludes nothing across cores. What replaces it as the cross-CPU exclusion primitive?

## Chosen
Nothing now. The IRQ-mask standardization (PR #214) routes every critical section through
one primitive — `mask_interrupts()` for the allocator windows and `IrqCell` sections for
the scheduler, future registry, mailbox manager and kstatsd process table — and a gate
rule keeps new mask calls out of other files. When SMP starts, the swap from "mask IF" to
the real exclusion mechanism is local to those few doors instead of scattered across call
sites; no early commitment is made here about what that mechanism is.

## Alternatives
- IRQ-saving spinlocks that own their data (each protected structure guards itself).
- A big kernel lock released at the user-return boundary.
- Per-CPU runqueues and state, with cross-CPU messages for scheduling decisions.
- Lock-free mailbox and future completion paths.
- A master-core kernel: one core runs the kernel, others run user tasks.
- A multikernel: each core runs its own kernel instance sharing memory explicitly.

## Consequences
The deferred preemption nesting counter and the `GUARD_CPU` static in `kernel/src/irq_guard.rs`
are revisited here: a counter replaces the IF check only if SMP needs per-CPU nesting
accounting, and the static must become a per-CPU lookup the moment more than one core
exists. The three-doors contract in `docs/architecture/scheduling-and-interrupts.md` is
the map of where the change lands.
