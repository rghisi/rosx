# Scheduling and interrupts

## Invariants

- Kernel code runs with IF=0. The exceptions are the idle `hlt` and the user-return boundaries.
- Scheduler, future-registry and mailbox changes are `IrqGuard` sections. The `[IRQGUARD]` re-entry tripwire must stay silent.
- A level-triggered line stays masked after dispatch. The driver calls `IrqClear` after it clears the interrupt source of its device.
- Only edge registrations (timer, keyboard) unmask automatically.
- `Kernel::maybe_resched()` is the only decision point for a forced context switch. Only the timer-IRQ tail and the syscall-exit wrapper tail call it.
- Wakers only raise `need_resched`. They never switch tasks.
- Every task stack is filled with a watermark. The kernel checks it at every switch-out. If a stack is exhausted, the kernel panics with the task name.
- Every `LoadElf` request carries an argv blob. Argv0 of the blob names the task.

## Design

### Interrupt discipline

Kernel code runs with IF=0. The exceptions are the idle `hlt` and the user-return boundaries (`iretd` and `SFMASK`).

Changes to the scheduler, the future registry and the mailbox manager are `IrqGuard` sections (`kernel/src/irq_guard.rs`). If a section is entered again, the tripwire prints `[IRQGUARD]`. This message must stay silent.

### Level-triggered lines

Dispatch of a level-triggered line masks the line and signals EOI. It then delivers the event frame. The line stays masked.

The driver re-arms the line with the `IrqClear` syscall. It does this only after it clears the interrupt source of its device. If the line is unmasked while the device still asserts it, the CPU livelocks.

Edge registrations (timer, keyboard) keep the automatic unmask at dispatch time.

### Forced context switches

A forced context switch has one decision point: `Kernel::maybe_resched()`. Only two places call it: the timer-IRQ tail and the syscall-exit wrapper tail.

A waker raises `need_resched`. It does not switch tasks. The intent stays set through a non-preemptible window until the decision point consumes it. See `plans/stack/deferred-reschedule-impl.md`.

### Modules

- `elf/` loads standalone user-space ELF binaries into tasks. The entry point is `new_elf_task_with_arguments`.
- `task/` and `task_manager/` own the task lifecycle, the context switch and preemption.

### Task stacks

The kernel fills a task stack with a sentinel watermark. At every switch-out it checks two things:

- a deep scan of the watermark.
- the saved stack pointer against the guard. This check is sized to one swap frame.

If a stack is exhausted, the kernel panics with the task name. Like `[IRQGUARD]`, this is a permanent tripwire.

### Task names

Every `LoadElf` request carries an argv blob. Argv0 is the identity of the program. The kernel names the task from argv0 (`TaskName`). `TaskName` is a 32-byte inline buffer. The kernel truncates it on a char boundary. Every task carries its program name.
