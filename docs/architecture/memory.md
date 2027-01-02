# Memory ownership

## Invariants

- User blocks are stamped `BlockOwner::Group`; `LoadElf` and boot loads start a fresh group and `Spawn` siblings join the caller's group.
- The ELF image and its argv live in the group's single `ProgramMemory` block, loaded eagerly at the load call; the kernel retains no ELF bytes after a successful load and a task's first slice parses or loads nothing.
- A group's memory is reclaimed when its last live member terminates.
- Task stacks carry `BlockOwner::Stack(group)`: accounted to the group but freed by the owning task's `Drop`; `deallocate_by_owner` matches `Group` only, never `Stack`.
- The initrd is a `BlockUse::Held` block: threaded onto no free list, counted in `total_bytes` but never in `free_bytes`, and never allocatable, until `MemoryManager::release_held()` (`rom::release` is its only caller) coalesces it into the heap after bootstrap.
- `GenerationalArena` grows on demand in 32-slot pages and never shrinks; the cap passed to `new` is the owning subsystem's quota and `add` surfaces `OutOfMemory` rather than aborting.
- The kernel heap is two tiers: the slab heap (Tier 1) serves every `GlobalAlloc` request that `small_class` covers (size ≤ 512 B, alignment at most the class's largest power-of-two divisor) and draws its arenas from Tier 0 as `BlockOwner::Kernel` blocks; `FreeListAllocator` (Tier 0) stays the byte-granular supplier of everything else. Routing is the pure function `small_class(&Layout)`, identical on `alloc` and `dealloc`.
- Which policy serves a `GlobalAlloc` request lives in the `KernelMemoryAllocator` injected into `MemoryManager::new` at construction; the kernel runs `KernelSlabAllocator`, which owns the `SlabHeap`. `MemoryManager` holds only the Tier 0 borrow and owner-block accounting, and passes Tier 0 to the policy per call as `&mut impl BlockSupplier` (the two-method lower-tier face `FreeListAllocator` implements); a different kernel policy implements the trait and changes nothing else, and a test policy can run without any slab. The `kstatsd` snapshot carries no slab numbers, so held arenas read as plain used memory in `mem` (`docs/decisions/kstats-slab-wire-reverted.md`). One private `with_tiers` helper takes a `mask_interrupts` guard and the two borrows that every routed path needs.
- Owner-tagged blocks never reach Tier 1: `Group` and `Stack` blocks are allocated and freed only through the `BlockStore` trait (`allocate` with a `BlockTag` stamping the owner, `free`), and bulk-freed only by its `sweep`; the kernel's uses reach the store only through the port's chosen `MemoryModel` (`memory_flat::FlatMemory` on the other ports and `memory_guarded::GuardedMemory` on x86_64-mmu); Tier 1 owns no user memory and the trait's `group_bytes` and `sweep` read Tier 0 alone. The slab's outside-arenas `bad_free` path debug-asserts the pointer is not a live Tier 0 owner block, so a wrong-route free panics in debug and reports `BAD-FREE slab outside-arenas` in release (`docs/decisions/owner-block-routing-handle-deferred.md`). `MemoryModel::release_stack` is the typed stack route: its default forwards to `release`, and the guarded model restores the absent page before freeing the larger block; ordinary image and heap releases never inspect a predecessor page.
- Tier 1 detects a bad free with O(1) checks (header magic, header class equals the layout's class, slot offset a multiple of the class size, slot index inside capacity, bitmap bit set) after the O(arenas) `arena_of` walk, and then leaks the slot; a wild pointer that happens to carry the magic into a same-class slab is not caught. A fully-free slab page is retired to its arena with its magic cleared unless it is the class's only page: each class keeps one empty, fully valid page on its list (at most one per class), so a single-object alloc/free loop never rebuilds a free chain. A fully-free arena returns to Tier 0 unless it is the single spare. Tier 0's live-list checks are unchanged.
- `Dealloc` is not yet an ownership-checked release route: its register pointer can reach a live Tier 0 `BlockOwner::Kernel` block without a `UserMemory` permission check. M0 records the safe outside-region characterization and the remaining risk in `docs/todo/dealloc-syscall-kernel-address.md`; R3 must check the pointer before release.

## Design

**Memory ownership = loaded-image groups** — user blocks are stamped `BlockOwner::Group`: `LoadElf` (and boot loads) starts a fresh group, `Spawn` siblings join the caller's group (they share that image's statics), and the kernel reclaims a group's memory when its last live member terminates. Task stacks carry `BlockOwner::Stack(group)` — accounted to the group but freed by the owning task's `Drop`, never by the bulk reclaim: reclaim runs while the last member's `Task` still lives, so stacks must stay out of its sweep (`deallocate_by_owner` matches `Group` only, never `Stack`). Owner-block allocation, free, sweep and accounting are the public `BlockStore` trait (`kernel/src/platform/memory.rs`) with its `BlockTag` stamp, implemented by `MemoryManager`; above it sits the public `MemoryModel` trait — the port's compile-time choice (`Platform::Memory`, `memory_flat::FlatMemory` on the other ports and `memory_guarded::GuardedMemory` over the real manager on x86_64-mmu) — and tasks, stacks and loaded images obtain their memory through a `TaskFactory` built at boot (`Kernel::new`) that carries the model and the arch's `ElfArch`, and no module reaches the global manager directly. The guarded model reserves one extra 4 KiB page for each stack, unmaps the first page, and returns the following address; the boot stack has a separate guard page. Stack allocation and release each change one page-table entry and flush both twin aliases, with no registry allocation; image and heap behavior is unchanged.

Loading is eager and fallible at the syscall: `TaskFactory::elf` inspects the image, computes a pure `ProgramPlan` — the layout `[image | program record | argv table |
argument strings]` as offsets alone — allocates one group-stamped `ProgramMemory` block from the memory model, and writes every byte through the safe `write_program` writer; `elf_task_wrapper` only reads the record and
jumps, so no ELF bytes are kept anywhere after the load and the first slice validates nothing. A
malformed ELF fails `LoadElf` — kernel diagnostic, `u64::MAX` to the caller, group swept — and can
never panic the kernel; only the boot-time init load panics, where there is no one left to report
to.

**Two-tier kernel heap** — small objects must not pay a general allocator's cost (a 32 B header on
x86_64, a first-fit walk to allocate, a live-list plus two free-list walks to free). Which policy
serves a request is its own object: `MemoryManager` is built around an injected
`KernelMemoryAllocator`, today `KernelSlabAllocator` (`kernel/src/memory/kernel_allocator.rs`),
which owns the slab and routes by `small_class`; the manager holds a `mask_interrupts` guard for
the whole body of each routed path, and it keeps the Tier 0 borrow and the owner accounting.
Tier 1 (`kernel/src/memory/slab_heap.rs`)
is a size-class slab heap: the class table and `SMALL_MAX = 512`
are fixed by the K0 histogram in `plans/memory-tiers-results.md`; arenas are 16 page-aligned pages
drawn from Tier 0 as one `Kernel` block; each slab page carries its header at the page end so a slot
address masks straight to it, slots start at the page base (so a class's largest power-of-two
divisor is free alignment), and a page sits on its class partial list exactly while it has free
slots. Allocate is O(1) — the first fill of a page writes its free chain once per page lifetime;
free is O(arenas), the `arena_of` walk (`docs/decisions/slab-free-walks-arenas.md`), measured at
one arena on both arches by K3. Tier 0 failure to supply an arena returns null,
never a panic. Fully-free pages return to their arena — the class's last page stays cached empty —
and fully-free arenas return to Tier 0, keeping one spare arena so a boundary workload does not
thrash; the arenas stay in `free_bytes` as used memory — `mem` counts held arenas as plain
used (`docs/decisions/kstats-slab-wire-reverted.md`). A same-class `realloc` keeps the
pointer (the trait's `same_slot_resize` hook); any other size change routes an
inline alloc-copy-free across the tiers. Layout, alignment rule, trim/hysteresis and the weaker
bad-free story: `docs/rationale/kernel-slab-heap.md`.
