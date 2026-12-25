# Memory model seam (R0) — each port picks its memory model at compile time

> **Status:** planned (2026-12-22). Written against `main@1f6812f`. Nothing in this plan is built yet. **Execute only after `plans/memory-request-purpose.md` (PR #246) has been built and merged.**
> **Origin:** roadmap step R0 (`plans/mmu-roadmap.md`, PR #245). MMU ports are to be built beside the flat ports.
> **Evidence base:** `kernel/src/{lib,kernel,kernel_services,kstatsd,task,task_stack}.rs`, `kernel/src/ports/driven.rs`, `kernel/src/platform/platform.rs`, `kernel/src/memory/`, `kernel/src/syscall/hosts.rs`, `kernel/src/lifecycle/adapters.rs`, `Cargo.toml`, `xtask/arch-rules.txt`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/memory-models.md` and `docs/architecture/memory.md` first.

## Goal

- (A) `kernel/` defines a public `MemoryModel` trait, and `Platform` names one.
- (B) The crate `memory/flat` implements it with today's behaviour, and the three current ports use it.
- (C) The gate refuses conditional compilation in `kernel/src`.

Behaviour does not change. No ABI change, nothing in `system/` or `protocol/*`, no change to the 486 floor. New `unsafe` tokens appear and need a decision record.

## Today

- `ForGroupMemory` is `pub(crate)` in `kernel/src/ports/driven.rs`. After P3 it has `allocate_image`, `allocate_stack`, `allocate_heap`, `free_owned`, `sweep_group` and `group_bytes`.
- `MemoryManager` implements it over the Tier 0 free list, which also serves the kernel heap.
- `Kernel::new<P: Platform>()` builds the `ElfArch`, the `Cpu` and the port bus from `P` and holds them as `&'static dyn`.
- `TaskFactory`, `TaskStack`, `ProgramMemory`, the lifecycle adapters, `kstatsd` and `KernelMemoryHost` reach group memory through that port or through `services().memory_manager`.

**Unverified:** which crates `cargo xtask check` unit-tests and builds, and where a new crate must be listed (settle at M0 by reading `run_tests` and `gate_stages` in `xtask/src/main.rs`).
**Unverified:** whether PR #216 or #219 (static dispatch `Platform`) merged first. Both edit `platform.rs`, `kernel.rs` and `task.rs`. Settle at M0.

## Design

In `kernel/src/platform/memory.rs`:

```rust
pub enum BlockTag { Group(GroupId), Stack(GroupId) }

pub trait BlockStore: Send + Sync {
    fn allocate(&self, layout: Layout, tag: BlockTag) -> Option<NonNull<u8>>;
    unsafe fn free(&self, block: NonNull<u8>, layout: Layout);
    unsafe fn sweep(&self, group: GroupId);
    fn group_bytes(&self, group: GroupId) -> usize;
}

pub trait MemoryModel: Send + Sync {
    fn new(store: &'static dyn BlockStore) -> Self where Self: Sized;
    fn allocate_image(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>>;
    fn allocate_stack(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>>;
    fn allocate_heap(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>>;
    unsafe fn release(&self, block: NonNull<u8>, layout: Layout);
    unsafe fn destroy(&self, group: GroupId);
    fn group_bytes(&self, group: GroupId) -> usize;
}
```

- `MemoryManager` implements `BlockStore`. It stays the owner of the free list and of the kernel heap.
- `memory/flat` holds `FlatMemory`, which forwards to the store. It is thin on purpose: it is the place where the flat behaviour lives when a second model exists. This is the reason for a trait with one implementation (checklist section 1).
- `Platform` gains `type Memory: MemoryModel`. `Kernel::new` builds it and passes `&'static dyn MemoryModel` to every user of `ForGroupMemory`, which leaves the tree.
- Kernel unit tests cannot depend on `memory/flat`, which depends on `kernel`. The test double in `kernel/src/memory/test_blocks.rs` implements `MemoryModel`.
- No access check, address-space switch, grant or fault operation. Each arrives with the step that calls it (`docs/architecture/memory-models.md`).
- Dependency arrows: `memory-flat: kernel system`. The three port crates gain `memory-flat`. `kernel: system` does not change.

## Milestones

### M0 — pin the behaviour
Settle the **Unverified:** items in `plans/memory-model-seam-impl.md`. Record the kernel size of each port and the `mem` output after boot.
Gate: `cargo xtask check` and `cargo xtask test` pass on unchanged code.

### M1 — `BlockStore` replaces the internal port
Make the block operations public as `BlockStore` with `BlockTag`. `BlockOwner` stays internal to the allocator. No model yet.
Gate: `cargo test -p kernel -- --test-threads=1` and `cargo xtask check` pass.

### M2 — `MemoryModel` and `memory/flat`
The trait, the new crate with unit tests over a fake store, `Platform::Memory`, the three ports, every caller, `xtask/arch-rules.txt`, the workspace members, the `unsafe` record.
Gate: `cargo xtask check` passes; the integration suites of `x86_64`, `x86_32` and `riscv64` pass; `mem` shows the values of M0.

### M3 — the gate keeps `kernel/` free of modes
A check that fails on `cfg(feature` under `kernel/src`, with its own `xtask` test. Update `AGENTS.md`, `docs/architecture/memory-models.md` and `docs/architecture/memory.md` to say what is now built.
Gate: `cargo xtask check` passes, and fails when a `#[cfg(feature = "x")]` item is added to `kernel/src` for the proof and removed again.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head, plus the `riscv64` integration suite as in `.github/workflows/ci.yml`. Record the size of each kernel against M0.

## Out of scope

`memory/paged`, the `x86_64-mmu` port and everything from roadmap step R1 on (`plans/mmu-roadmap.md`).
