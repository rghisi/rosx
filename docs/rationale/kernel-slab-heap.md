# Tier 1 kernel slab heap

## Layout

One arena is `ARENA_PAGES` (16) contiguous 4 KiB pages, page-aligned, fetched
from Tier 0 as one `BlockOwner::Kernel` block. The arena's page 0 holds the
arena header (`magic`, `next`, `pages_free`, `used_pages` bitmap); pages
1..16 are slabs. A slab page serves exactly one size class: slots start at
the page base and the `SlabHeader` (`magic`, `class`, `free_count`,
`free_head`, `prev`, `next`, `[u32; 12]` bitmap) sits at the page end, so
`slot_count = (4096 - size_of::<SlabHeader>()) / class` and the header
budget is ≤ 96 B (the class-16 bitmap alone is 32 B).

## Why header at the end

Slots starting at the page base means a slot's address masks straight to
its page (`ptr & !(4096 - 1)`), and the header is at a fixed offset inside
the page, so `deallocate` finds it with no lookup. A power-of-two class then
gets natural alignment at every slot (the page base is 4096-aligned), so
alignment up to the class's largest power-of-two divisor is free; a request
needing more takes a wider class or falls back to Tier 0 (`small_class`).

## Bad-free story

Tier 1 checks, in O(1) after an O(arenas) arena-membership walk (the arena
count is Tier 1's live footprint over ~64 KiB of class slots; one arena was
measured at the prompt and after the bench on both arches —
`docs/decisions/slab-free-walks-arenas.md`): header magic, header
class equal to the layout's class, slot offset a multiple of the class size,
slot index inside capacity, and the slot's bitmap bit set. A wild pointer
that happens to carry the magic into a same-class slab is not caught — the
old Tier 0 live list did not defend against aliasing either, but Tier 1
narrows the window by not consulting any per-allocation table. Failures log
`BAD-FREE slab <reason>` (first ten) and leak the slot. On the
`outside-arenas` path a `debug_assert!` asks the supplier `owns_pointer`: a
pointer that is a live Tier 0 alloc-list payload means the caller routed an
owner block through `dealloc` instead of the port's `free_owned` (the handle option
and its gap for the group sweep:
`docs/decisions/owner-block-routing-handle-deferred.md`). The membership
walk matches the plain payload offset and the backref payload offset — the
latter confirmed by the backref word itself, which covers the
alignment-fallback layout whose payload offset is not derivable from the
header — and reads no memory outside a matched live block.

## Invariants relied on

- Routing is the pure function `small_class(&Layout)` applied by the
  `KernelSlabAllocator` policy injected into `MemoryManager`; `alloc` and
  `dealloc` of the same layout always land on the same tier. Owner-tagged
  blocks (`Group`, `Stack`) are allocated and freed through the
  `ForGroupMemory` port (`allocate_image`, `allocate_stack`, `allocate_heap`,
  `free_owned`; the bulk sweep reaches Tier 0 `deallocate_by_owner`) and never see Tier 1. The
  `LoadElf`/`IpcConnect`/`IpcBind` handlers free their `kernel_box` argument
  cells through the port's `free_owned` for the same reason: user space allocated
  them with the `Alloc` syscall, so a `Box::from_raw` drop would free a
  Tier 0 block through the Tier 1 route.
- A slab page is on its class partial list from its first free slot
  through full capacity: `free_count` `0 → 1` links it, `→ 0` unlinks it.
  Reaching full capacity retires the page to its arena **unless it is the
  class's only page**: the class's last page stays linked, empty and valid
  — magic and bitmap intact — so an allocate/free loop on one object never
  rebuilds a free chain, which would make the pair O(capacity). A retired
  page gets its magic cleared, so a stale free into it lands on
  `bad-magic`. The cache costs at most one empty page per class, each able
  to pin its arena. An arena whose last slab page retires is given back to
  Tier 0 unless it is the single spare; `SPARE_ARENAS = 1` gives the
  hysteresis that stops a boundary workload from thrashing Tier 0 with
  fetch-and-return cycles.
- `realloc` returns the same pointer when the policy's `same_slot_resize`
  hook (the slab's `realloc_same_class`) says the new size fits the same
  slot; any other case runs an inline alloc-copy-free through the two tiers
  in the trait's default `reallocate`. The `GlobalAlloc` path still resolves
  through the manager's override, never a boxed default (see
  `docs/todo/allocator-realloc-tail-extension.md`).
- Single core, kernel runs allocator calls with IF=0 (`MemoryManager`
  guards), so no locking and no atomics in Tier 1.

## What breaks if changed

A `dealloc` routed by a different predicate than `alloc` frees a block the
other tier never gave out. Writing a slot's free-list link into an allocated
slot (a missed bitmap check) corrupts the class free chain. Growing arenas
while a cell is re-borrowed would alias the allocator; the
`KernelMemoryAllocator` and `SlabHeap` interfaces therefore take the lower
tier as `&mut impl BlockSupplier` (the allocate/free face of
`free_list_allocator::BlockSupplier`) instead of owning it.

## Evidence

The unit tests in `kernel/src/memory/slab_heap.rs` (model:
`kernel/src/scheduler/mlfq_strategy.rs`), including a randomized
alloc/free model over a plain buffer, and the boot logs of
`cargo xtask test` on both arches with `BAD-FREE` silent.

## Status

verified.
