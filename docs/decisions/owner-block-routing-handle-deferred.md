---
status: decided
date: 2026-11-29
revisit-when: a misrouted owner free is suspected in release builds, or owner-block call sites grow past task stacks, user-memory syscall paths and kernel_box
---

## Question
PR #198 review suggested making owner routing type-enforced: `alloc_with_owner` returns an
`OwnedBlock` handle and `dealloc_owned` takes it, so a `Group`/`Stack` block can never reach the
policy's `dealloc`. Land the handle now, or the debug guard (in `SlabHeap::deallocate` the
outside-arenas path `debug_assert!`s the pointer is not a live Tier 0 block, release builds keep
the `bad_free` report) plus the unit test?

## Chosen
The debug guard. The handle cannot be complete anyway: `release_group_allocations` sweeps the
owner list and frees blocks no handle exists for, so the typed API would cover some owner frees
and not others while every holder (`task_stack.rs`, the user-memory paths in `syscall.rs`,
`kernel_box`) carries a token whose only purpose is free-time routing. The guard catches the
exact mistake the review described (a small-layout owner block freed through `dealloc`) in every
debug run at zero release cost, and `is_live_payload` answers it exactly: the plain payload
offset, and the backref payload offset confirmed by the backref word itself, which covers the
alignment-fallback layout too.

## Alternatives
`OwnedBlock` handle returned by `alloc_with_owner` and consumed by `dealloc_owned`, threading the
token through every owner-block holder while leaving the group sweep untyped.

## Consequences
Misroutes panic in debug and report `BAD-FREE outside-arenas` in release; the handle stays open
here if release-build misroutes ever show up. This slab guard does not cover a large Tier 0
`BlockOwner::Kernel` block reached through the syscall `Dealloc` exception; M0 tracks that separate
boundary gap in `docs/todo/dealloc-syscall-kernel-address.md`.
