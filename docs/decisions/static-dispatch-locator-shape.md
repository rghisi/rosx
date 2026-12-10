---
status: open
date: 2026-12-10
revisit-when: P3 of plans/static-dispatch-platform.md starts (the design review of the erased context)
---

# Shape of the type-erased kernel context for arch handlers

## Question
Arch interrupt and syscall handlers cannot take a type parameter. What is the single registered context that replaces `kernel()` and `KERNEL_PTR`?

## Chosen
One struct of function pointers (`maybe_resched`, `request_resched`, syscall entry) plus one erased `*mut ()`, set once after `Kernel::new` by the arch entry, which is monomorphized per arch.

## Alternatives
- A `static` per arch defined in the arch crate and referenced through an `extern` symbol (needs `unsafe` and a link-time contract).
- Keep `kernel()` and make only the interior generic.

## Consequences
One erased cast is the only new `unsafe` and must be recorded under `record-unsafe-or-baseline-raise`. Retires `docs/todo/arch-timer-handlers-reach-the-kernel-through-two-globals.md`.
