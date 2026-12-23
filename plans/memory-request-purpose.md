# Memory requests by purpose — image, stack and heap are separate calls

> **Status:** planned (2026-12-22). Written against `main@1f6812f`. Nothing in this plan is built yet.
> **Origin:** MMU preparation step P3 (`plans/mmu-roadmap.md`, PR #245). A memory model gives each kind of memory different rights, so the request must say which kind it is.
> **Evidence base:** `kernel/src/ports/driven.rs`, `kernel/src/memory/{memory_manager,program_memory,test_blocks}.rs`, `kernel/src/task_stack.rs`, `kernel/src/syscall/hosts.rs`, `docs/architecture/memory.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/memory.md` first.

## Goal

- (A) A caller of `ForGroupMemory` states the purpose of the memory: program image, task stack or heap.
- (B) The general `allocate(layout, owner)` leaves the port.

Behaviour does not change: the same free list, the same owner tags, the same release paths. No ABI change, nothing in `system/` or `protocol/*`, no new `unsafe`, no change to the 486 floor.

## Today

`ForGroupMemory` (`kernel/src/ports/driven.rs`) has `allocate(layout, owner)`, `free_owned`, `sweep_group` and `group_bytes`. `MemoryManager` implements it over the Tier 0 free list; `CountingBlocks` (`kernel/src/memory/test_blocks.rs`) is the test double.

| Production caller | Purpose | Owner tag |
|---|---|---|
| `ProgramMemory::allocate` (`memory/program_memory.rs`) | image, argv and program record | `Group` |
| `TaskStack::new` (`task_stack.rs`), for user and kernel tasks | stack | `Stack` |
| `KernelMemoryHost::alloc_for_caller_group` (`syscall/hosts.rs`) | user heap | `Group` |

Stacks are already tagged apart. Image and heap look the same. Tests in `kernel.rs`, `lifecycle/adapters.rs` and `memory_manager.rs` also call `allocate`, some of them with `BlockOwner::Kernel`.

**Unverified:** whether PR #240 (unified device I/O windows) merged first; it edits `driven.rs` and `memory_manager.rs`. Settle at M0 with `git log`.

## Design

```rust
fn allocate_image(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>>;
fn allocate_stack(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>>;
fn allocate_heap(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>>;
```

They replace `allocate`. Each maps to the owner tag of the table above. `free_owned`, `sweep_group` and `group_bytes` do not change.

- The stack call must not assume a user task: the idle task and `kstatsd` use it.
- The image block also holds argv and the program record. Splitting them by rights belongs to roadmap step R4.
- No permissions, no page size and no new trait. Those come with `plans/memory-model-seam.md`.
- A test that needs a `Kernel`-owned block takes it through `GlobalAlloc` or from the free list directly. The port serves only groups.

## Milestones

### M0 — pin the behaviour
Unit tests that pin, for each production caller, the group accounting and what `sweep_group` frees: image and heap go with the sweep, a stack does not. Add only what the current tests miss.
Gate: `cargo test -p kernel -- --test-threads=1` and `cargo xtask check` pass on unchanged production code.

### M1 — three calls replace `allocate`
The port, `MemoryManager`, `CountingBlocks` (which also records the purpose, so a test can assert it), the three callers, the tests, and `docs/architecture/memory.md`.
Gate: `cargo test -p kernel -- --test-threads=1` and `cargo xtask check` pass.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head, plus the `riscv64` integration suite as in `.github/workflows/ci.yml`.

## Out of scope

The `MemoryModel` trait (`plans/memory-model-seam.md`), page-aligned memory and allocator changes (`plans/mmu-roadmap.md`).
