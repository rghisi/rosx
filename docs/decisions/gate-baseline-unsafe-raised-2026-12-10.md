---
status: decided
date: 2026-12-10
revisit-when: P4 of plans/static-dispatch-platform.md (the interrupt-mask todo) removes a dyn hop and its cast, or the erased-context slots collapse into one
---

## Question
Why does the `unsafe` baseline of the `kernel` crate rise from 381 to 382?

## Chosen
The static-dispatch locator (P3 of `plans/static-dispatch-platform.md`) replaces the
non-generic `kernel()` cast with two erased slots: `kernel::<P>()` casts `KERNEL_CTX`
back to `&mut Kernel<P>`, and the new `scheduler::<P>()` casts `SCHED_CTX` back to the
per-`P` scheduler cell (the cell cannot live in `KernelServices`, which is `P`-free, and
cannot be a generic function-local static, which Rust rejects with `E0401`). One net new
cast token: the scheduler slot; the kernel-context and idle casts replace existing ones.
Soundness: one `Platform` per binary, store-before-interrupts — see
`docs/rationale/erased-kernel-context.md`.

- kernel: 381 -> 382

## Alternatives
Keeping the scheduler in `KernelServices` (impossible: it is non-generic, and the wake
path needs the concrete engine); storing the cell as a `Kernel<P>` field (breaks the
unit tests that wake tasks with no stub kernel installed).

## Consequences
The `unsafe` ratchet allows 382 for `kernel`. Both slots are documented at their cast
sites and share the erased-kernel-context rationale.
