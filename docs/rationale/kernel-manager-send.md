# `MemoryManager` is `Send`

`ForGroupMemory` requires `Send + Sync`, and the port's production implementation is
`MemoryManager`, which `KernelServices` shares as `&'static`. The manager is built from
`KernelCell` fields (which claim `Sync` for the same reason) and raw-pointer state inside
`FreeListAllocator`, so it is not `Send` automatically and the claim is explicit.

The claim holds because there is no cross-thread race to have:

- The kernel runs one CPU in lockstep; nothing moves memory between threads.
- Every routed path (`GlobalAlloc`, `ForGroupMemory`, `release_held`) borrows Tier 0 and
  the policy inside `with_tiers`, whose `mask_interrupts` guard covers its whole critical
  section, so no borrow overlaps another. `stats` holds the same `mask_interrupts` guard
  for its whole body — the same discipline, so its borrow overlaps no other either.
- Boot state (`bootstrap`) runs before any task exists.

The `Send` bound therefore costs nothing in release and lets the `&'static dyn ForGroupMemory`
field in `TaskStack` and `TaskFactory` type-check.
