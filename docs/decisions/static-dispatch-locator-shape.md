---
status: decided
date: 2026-12-10
revisit-when: a second `Platform` is ever instantiated in one binary, or P4 removes a dyn hop and its cast
---

# Shape of the type-erased kernel context for arch handlers

## Question
Arch interrupt and syscall handlers are `extern "C"` and cannot take a type parameter. What is
the single registered context that replaces `kernel()` and `KERNEL_PTR`?

## Chosen
Two `KernelCell<*mut ()>` statics, each cast back by a generic function that names the arch's
`Platform`:

- `KERNEL_CTX` (`kernel/src/kernel.rs`), stored once by `Kernel::<P>::setup`, read by
  `kernel::<P>() -> &'static mut Kernel<P>`.
- `SCHED_CTX` (`kernel/src/scheduler/mod.rs`), the per-`P` scheduler cell created on first use
  by `scheduler::<P>()`. It is separate from `KERNEL_CTX` because wakers reach the concrete
  engine through the `P`-free `ForWakingTasks` port before any kernel context exists (the unit
  tests notify the shared registry with no stub kernel installed), and because a generic
  function-local static is rejected by Rust (`E0401`) and shared across monomorphizations even
  when allowed.

The two erased casts are the only new `unsafe`; soundness and the changed-shape consequences
are in `docs/rationale/erased-kernel-context.md`.

## Alternatives
- One `struct KernelEntry` of function pointers (`maybe_resched`, `request_resched`, syscall
  entry) plus one erased `*mut ()`. Rejected: every kernel-internal consumer (hosts, ports, the
  waker, the retirer) already knows `P` statically, so a vtable of function pointers would
  re-introduce the indirection this plan removes; the arch handlers call the generic functions
  directly.
- A `static` per arch defined in the arch crate and referenced through an `extern` symbol.
  Rejected: needs `unsafe` and a link-time contract.
- Keep `kernel()` and make only the interior generic. Rejected: the arch handlers must name `P`
  to reach the now-generic `Kernel<P>`.

## Consequences
One erased cast per slot (two total) is the only new `unsafe`; the `kernel` ratchet is unchanged
against `main` (the two added token lines replace removed casts and a dip at `91f8c41`, so
`xtask/style-baseline.txt` diffs empty against `main` and no raise record exists).
Retires `docs/todo/arch-timer-handlers-reach-the-kernel-through-two-globals.md`, deleted in the
commit that lands this. A second `Platform` in one binary would make each slot hold two concrete
types and break the cast; nothing in the tree does that today.
