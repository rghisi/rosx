# The erased scheduler cell

## Why this is hard
The production scheduler is `Scheduler<MlfqStrategy, ProductionWiring<P>>` — its type names the
kernel's platform parameter. A `static` whose type names `P` is rejected (E0401) and would be
shared across every monomorphization of the generic code, so the cell lives in an erased
`*mut ()` slot and the caller's turbofish names the type. The cast's safety rests on invariants
the type system cannot check.

## Invariants relied on
- Exactly one live `ActiveScheduler<P>` monomorphization exists per boot: `kernel_services::init::<P>()`
  creates the cell and installs it into the slot through `install_active_scheduler`, and `init` runs
  once per boot (`Once::call_once`); the unit-test path installs the `DynPlatform` cell the same way.
- The cell object is never replaced after install: test rewiring (`wire_scheduler_for_tests`) swaps
  the cell's *contents* in place, so the typed references captured by `SchedulerWakerUseCase` and
  `SchedulerRetirer` at construction stay valid for the whole boot.
- Every accessor call happens after install: `Kernel<P>` methods run only on a constructed kernel
  (`new` calls `init` first), `main_thread_run` only after `setup`, and the wiring adapters only
  after the first context switch.

## What breaks if changed
Two live `ActiveScheduler<P>` monomorphizations would alias one slot while callers of the other
type reinterpret it — undefined behavior; landing a second production scheduler type requires an
ownership design decision first. Replacing the cell object (instead of its contents) would leave
the waker and the retirer holding a stale cell: wakes would enqueue into a queue nobody steps.
Reading the slot before `init` dereferences a null pointer.

## Evidence
The M0 spike of `plans/static-dispatch-platform-v2.md` measured the E0401 rejection that forces
the erasure (a static naming `P` is impossible; one static is shared across monomorphizations).
The kernel unit suite drives the accessor through the stub-kernel path (`DynPlatform`); the
integration suites on both arches drive the production path. The S4b bench chain in
`plans/static-dispatch-platform-v2-impl.md` prices the static-dispatch shape this slot restores.

## Status
verified.
