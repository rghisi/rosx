# Guarded stack memory

## Why this is hard

A task stack grows below its returned base. Without an absent page there, a deep
call can overwrite allocator metadata or a neighboring allocation before the
kernel's watermark check runs. The twin also has two virtual aliases of the same
physical page, so changing one mapping without invalidating both aliases leaves
a stale translation.

## Invariants relied on

- `allocate_stack` reserves one additional 4 KiB page with 4 KiB alignment,
  unmaps its first page, and returns the following address. The current task
  stack layout is word-aligned; requests with greater alignment are refused.
- `release_stack` is the stack-specific route. The default kernel implementation
  forwards to `release`, so flat and test models retain their behavior. The
  guarded implementation restores the guard and frees the original larger block.
- Image and heap allocations and ordinary releases forward unchanged. Group
  sweep still leaves stack blocks to `TaskStack::drop`.
- The twin edits only validated 4 KiB leaf entries in its reserved tables. It
  invalidates both the identity and higher-half aliases after every change. At a
  page fault it reads the faulting leaf entry and reports an absent, nonzero page
  inside mapped RAM, so normal stack allocation and release stay quiet without a
  last-unmap registry.
- The boot stack has a separate page-aligned guard page, removed after CR3 and
  `CR0.WP` are verified and before any task stack is allocated.

## What breaks if changed

Routing stack release through an address-range or predecessor-page predicate can
misfree an ordinary block. Removing the typed route requires a registry or an
internal trait redesign. Failing to restore a guard before freeing the larger
allocation leaves the allocator with an unmapped free page; failing to invalidate
an alias can permit the overflow write to continue through that alias.

## Evidence

Host tests in `memory-guarded` cover allocation, typed release, ordinary release,
failed guard operations, and alignment refusal. Pure `x86_64-generic` tests cover
leaf-entry validation and guard restoration. The real-twin `review2-twin-probes-4`
run passed all nine fault-probe tests on clean head `dab49d0e`: it compared CR2
with the PTE-derived fault-time diagnostic, checked the recursive function RIP,
required no diagnostic before the probe, and passed `overflow-after-thread`.
The earlier `review-fix-twin-probes` and `review-fix-final-verify-2` runs are the
evidence for the preceding last-unmap implementation.

## Status

verified in QEMU; unverified on hardware
