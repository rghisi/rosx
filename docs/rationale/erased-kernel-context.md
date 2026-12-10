# The erased kernel context

The static-dispatch kernel (`plans/static-dispatch-platform.md` P3) is built by
`Kernel::<P>::new` monomorphized in the arch crate, but interrupt and syscall
entry points are `extern "C"` and cannot carry `P`. The kernel context and the
scheduler cell therefore ride two `*mut ()` statics (`KERNEL_CTX`, `SCHED_CTX`)
that the entry code casts back with the same `P` it names at the call site.

## Why this is hard
An `extern "C"` handler reaches the kernel with no type parameter; keeping every
call statically dispatched requires recovering `Kernel<P>` (and the scheduler
`Scheduler<P::Algorithm, ProductionWiring<P>>`) from a type-erased pointer, and
the cast is only sound if the pointer really was stored for that exact `P`.

## Invariants relied on
- One kernel binary monomorphizes exactly one `Platform` (each arch crate names
  its own impl; the unit-test binary names only `TestPlatform`), so each erased
  slot ever holds a pointer of one concrete type.
- `KERNEL_CTX` is stored once in `Kernel::setup`, before `cpu.setup()` opens
  the interrupt window and before `start` switches to any task; the scheduler
  cell is created on first use under the same rule (first use is `setup`).
- The scheduler slot is deliberately independent of `KERNEL_CTX`: wakers reach
  it through the `ForWakingTasks` dyn port before a kernel context exists
  (the unit tests notify the shared registry with no stub kernel installed).
- Single boot CPU; nothing runs concurrently with the stores.

## What breaks if changed
A second `Platform` instantiated in one binary would make the slots carry two
concrete types and the cast would be wrong; casting with a `P` different from
the one stored reads a `Kernel<Q>` layout as `Kernel<P>`.

## Evidence
`plans/static-dispatch-platform.md` P3 and `plans/static-dispatch-platform-impl.md`;
`cargo xtask test` boots both arches through exactly this route (timer tail and
syscall tail consult `kernel::<X8664Platform>`/`kernel::<X8632Platform>`).

## Status
verified
