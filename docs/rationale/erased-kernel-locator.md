# The erased kernel locator

## Why this is hard
Interrupt and syscall handlers are plain `extern` functions and cannot receive a kernel
reference, so the locator must be a global. A `static` whose type names the kernel's platform
parameter `P` is rejected (E0401) and would be shared across every monomorphization of
`kernel<P>()`, so the slot erases the pointer to `*mut ()` and lets the caller's turbofish name
the type. The cast's safety rests on an invariant the type system cannot check.

## Invariants relied on
- Exactly one live `Kernel<P>` monomorphization exists per boot: the arch entry points build
  `Kernel<DynPlatform>` and `setup` writes the slot; the unit-test seams install a
  `Kernel<DynPlatform>` stub in the same slot. Production calls every `kernel<P>()` with
  `P = DynPlatform`.
- `setup` writes the slot before `Kernel::start` enables interrupts; handlers read the slot only
  after that point.
- Test teardown resets the slot to null, so a stale kernel is never reachable.

## What breaks if changed
Two live `Kernel<P>` monomorphizations at once would alias one object while callers of the other
type reinterpret it — undefined behavior. Landing a second production monomorphization (a real
per-arch `Platform` flip) requires an ownership design decision first; see S4 in
`plans/static-dispatch-platform-v2.md`.

## Evidence
The M0 spike of `plans/static-dispatch-platform-v2.md` measured the erased `*mut ()` locator alone
running at the speed of the step before it. The kernel unit suite and the integration suites
(exercised through every call site on both arches) run against this accessor.

## Status
verified.
