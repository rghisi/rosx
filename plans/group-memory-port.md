# Group memory port — task, stack and loader memory behind a trait

> **Status:** proposed. Written 2026-12-06 against `main@0b19db8` (PRs #207, #208 and #209 are merged).
> **Origin:** item 4 of the kernel coupling survey that followed PR #205 (`docs/architecture/design-review-checklist.md`). Items 1 to 3 are `plans/task-lifecycle-extraction.md`, `plans/syscall-host-seam.md` and `plans/future-registry-split.md`.
> **Evidence base:** a read of `kernel/src/task.rs`, `task_stack.rs`, `memory/program_memory.rs`, `memory/memory_manager.rs`, `memory/block_supplier.rs`, `kernel.rs`, `lifecycle/adapters.rs`, `syscall/hosts.rs`, `rom.rs`, `docs/architecture/memory.md`, `docs/rationale/group-stamped-program-memory.md` and `docs/decisions/owner-block-routing-handle-deferred.md`. Function names are cited instead of line numbers; re-verify every claim before editing. Nothing here was built or run by the author of this plan. Claims the author could not prove are marked **unverified** and routed to the milestone that must prove them.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/memory.md` first.

## Goal

Everything that builds a task, a task stack or a loaded program image obtains its memory through a small port, not through the global `MEMORY_MANAGER`. Unit tests for these modules run against a counting fake with no global heap. The ELF load splits into a pure layout step and a safe install step, so its offset arithmetic is tested on a plain byte buffer.

Behaviour on both architectures does not change. This is a refactor: no ABI change, no change in `system/` or `protocol/*`, no change in `usrlib`, and no change in the allocator.

## Today

### Four modules reach the global manager

`MemoryManager` lives in one `static MEMORY_MANAGER` that is also the `#[global_allocator]`. These modules name it directly:

| Module | What it does with it |
|---|---|
| `task_stack.rs` | `TaskStack::new` calls `MEMORY_MANAGER.alloc_with_owner(layout, BlockOwner::Stack(group))`; `Drop` calls `dealloc_owned`. |
| `memory/program_memory.rs` | `ProgramMemory::allocate` calls `alloc_with_owner(layout, BlockOwner::Group(group))` and zero-fills. |
| `task.rs` | `new_elf_task_with_arguments` calls `release_group_allocations(group)` when `load_into` fails; the tests read `MEMORY_MANAGER.stats()` and `group_bytes`. |
| `kernel.rs` | `load_elf_program` calls `release_group_allocations(group)` when scheduling fails. |

Other holders reach the same object through a second route, `services().memory_manager` (the concrete `&'static MemoryManager` in `KernelServices`): `lifecycle/adapters.rs` (group release), `syscall/hosts.rs` (`Alloc`/`Dealloc`, `take_boxed` in `syscall/user_memory.rs`), `kstatsd.rs` (`stats`, `group_bytes`). `rom.rs` uses the global again for `release_held`. So one object has two spellings and no trait.

### Production code carries test scaffolding

`TaskStack::new` and `ProgramMemory::allocate` each start with `#[cfg(test)] <MemoryManager>::ensure_test_memory();` (and `syscall/mod.rs` test setup does the same). Production constructors know that a test heap must be bootstrapped first. The `#[cfg(test)] use ...MemoryManager;` imports in those files exist only for it.

### Tests share one process-wide heap

`task.rs` tests measure leaks with `heap_used()` (`MEMORY_MANAGER.stats()`), and assert `group_bytes` on the shared manager. Any test that allocates concurrently with another, or leaks, disturbs those numbers. The suite already runs with `--test-threads=1` because of this class of sharing.

### `new_elf_task_with_arguments` does everything inline

About 70 lines in `task.rs` compute the block layout (`record_at`, `table_at`, `strings_at`, `total_len`), allocate, call `load_into`, then write the argument strings, the pointer table and the `ElfProgram` record through raw pointers in one `unsafe` block. The offset arithmetic cannot be tested without a real allocation, and the raw writes are the largest `unsafe` block in the file (12 `unsafe` items in `task.rs`, 6 in `task_stack.rs`, 3 in `program_memory.rs`).

## Design

### A. The port

Add to `kernel/src/ports/driven.rs`:

```rust
pub(crate) trait ForGroupMemory: Send + Sync {
    fn allocate(&self, layout: Layout, owner: BlockOwner) -> Option<NonNull<u8>>;
    unsafe fn free_owned(&self, block: NonNull<u8>, layout: Layout);
    unsafe fn sweep_group(&self, group: GroupId);
    fn group_bytes(&self, group: GroupId) -> usize;
}
```

- The four methods are the owner-block API that `MemoryManager` has today as `alloc_with_owner`, `dealloc_owned`, `release_group_allocations` and `group_bytes`. `MemoryManager<A>` implements the trait; the bodies are the current ones (same `with_tiers`, same interrupt guard). The inherent methods are removed, so there is one spelling. Callers that hold the concrete `MemoryManager` call through the trait by static dispatch.
- `allocate` returns `Option<NonNull<u8>>` where today `alloc_with_owner` returns a possibly null pointer. The adapter maps null to `None`. Callers drop their own null checks.
- `free_owned` and `sweep_group` stay `unsafe fn`: their precondition (the pointer came from `allocate` with this layout; no live reference into a swept block) is a promise the caller makes, not one the type can check. **No typed `OwnedBlock` handle.** `docs/decisions/owner-block-routing-handle-deferred.md` decided that the handle cannot be complete because the group sweep frees blocks no handle exists for; this plan respects that decision and does not reopen it. If it ever should be reopened, that is its own PR with its own decision record.
- `BlockOwner` is the existing enum in `memory/free_list_allocator.rs`. Naming it in the port signature is accepted: it is the owner vocabulary of the allocating subsystem (architecture principle: domain knowledge is owned by the allocating subsystem), not an allocator internal.
- **Not in the port:** `stats`, `release_held`, `setup`, `bootstrap`, `print_config`. They are composition-root or reporting operations with their own callers (`kstatsd.rs`, `rom.rs`, `kernel.rs` boot). Giving them a port now would be a trait with one consumer each. They are a follow-up if the survey's locator item (1C) needs them.

The reason for a trait with one production implementation (checklist, section 1): it makes task, stack and loader code testable without a global heap, and it is the seam on which the survey's later "memory is pluggable" goal would hang. Write that reason in the PR description.

### B. Production constructors take the port

A new `TaskFactory` in `kernel/src/task.rs` (or `kernel/src/task_factory.rs` if `task.rs` would grow) holds `blocks: &'static dyn ForGroupMemory` and `elf_arch: &'static dyn ElfArch`:

```rust
pub(crate) struct TaskFactory { blocks: &'static dyn ForGroupMemory, elf_arch: &'static dyn ElfArch }

impl TaskFactory {
    pub(crate) fn task(&self, name: &str, entry_point: usize, entry_param: usize) -> SharedTask;
    pub(crate) fn in_group(&self, name: &str, entry_point: usize, entry_param: usize, group: GroupId) -> SharedTask;
    pub(crate) fn entrypoint(&self, entrypoint: usize, group: GroupId) -> SharedTask;
    pub(crate) fn function(&self, name: &'static str, job: fn()) -> SharedTask;
    pub(crate) fn idle(&self, cpu: &'static dyn Cpu) -> Box<Task>;
    pub(crate) fn elf(&self, name: &str, elf: &[u8], arguments_blob: Vec<u8>) -> Result<SharedTask, ElfError>;
}
```

- `TaskStack::new(group, blocks)` stores `blocks: &'static dyn ForGroupMemory` in the stack (one fat pointer: 8 bytes on x86_32, 16 on x86_64, per task). `Drop` frees through it. `ProgramMemory::allocate(blocks, group, len, align)` takes the port and no longer starts with `ensure_test_memory`.
- `Kernel` owns a `TaskFactory` value, built in `Kernel::new` from `services().memory_manager` and `kconfig.elf_arch`. `elf_arch` leaves the public `Kernel` field set if no one else reads it (`rg 'elf_arch' kernel arch`).
- `Kernel::new` (main-thread task), `Kernel::setup` (idle task), `Kernel::load_elf_program` and the `Spawn` host (`syscall/hosts.rs`, `new_entrypoint_task`) use the factory. `Kernel::schedule_function(name, job, owner)` replaces `FunctionTask::new` for the two architecture entry points (`arch/x86_64/src/main.rs`, `arch/x86_32/src/main.rs`). **This is the only change outside `kernel/`**; it touches one line in each. `FunctionTask` is deleted if it has no other caller.
- **Test shim.** `Task::new`, `FunctionTask::new`-style helpers used by about 60 existing tests in `task_manager.rs`, `future/mod.rs`, `kernel.rs`, `scheduler/mod.rs`, `ipc/*` and `kernel_services.rs` stay available as `#[cfg(test)] impl Task { pub(crate) fn new(...) }` in `task.rs`. It builds a `TaskFactory` over the real test heap (it calls `ensure_test_memory` once, in test code). This keeps the diff small and the other modules' tests unchanged. The tests of `task.rs`, `task_stack.rs` and `program_memory.rs` themselves move to the fake (section D).
- The lifecycle adapter (`lifecycle/adapters.rs`), `syscall/hosts.rs` `KernelMemoryHost` and `syscall/user_memory.rs` call the port methods on `services().memory_manager`. The lifecycle adapter's field type changes from `&'static MemoryManager` to `&'static dyn ForGroupMemory`, so its unit test can use the fake. Hosts keep static dispatch.

### C. The ELF install becomes a pure plan plus safe writes

Split `new_elf_task_with_arguments`:

```rust
pub(crate) struct ProgramPlan {
    pub(crate) record_at: usize,
    pub(crate) table_at: usize,
    pub(crate) strings_at: usize,
    pub(crate) total_len: usize,
    pub(crate) argc: usize,
}

impl ProgramPlan {
    pub(crate) fn new(image_span: usize, arguments_blob: &[u8]) -> ProgramPlan;
}

pub(crate) fn write_program(bytes: &mut [u8], base: usize, plan: &ProgramPlan, entry: usize, arguments_blob: &[u8]);
```

- `ProgramPlan::new` reproduces today's arithmetic exactly: `record_at` is `image_span` rounded up to `align_of::<usize>()`, `table_at = record_at + size_of::<ElfProgram>()`, `strings_at = table_at + (argc + 1) * size_of::<usize>()`, `total_len = strings_at + blob.len()`, `argc` is the number of NUL bytes in the blob.
- `write_program` writes with **safe slice operations**: the argument bytes by `copy_from_slice`; each table entry as `(base + strings_at + start).to_ne_bytes()`; the terminating null entry; the `ElfProgram` fields at `core::mem::offset_of!(ElfProgram, entry)`, `argv` and `argc` offsets as native-endian bytes. The record stays `#[repr(C)]` and `elf_task_wrapper` still reads it with `read_unaligned`. No raw pointer arithmetic is left in the install, so the `unsafe` block disappears. Only `base` (the real address of the block) is needed to compute the stored pointers, so tests can pass any `base` and a `Vec<u8>`.
- **Unverified:** whether byte-wise writes produce an identical block to today's typed writes on both architectures (padding bytes inside `ElfProgram` on x86_64: `entry: usize`, `argv: *const`, `argc: i32` leaves 4 trailing padding bytes). The block is zero-filled at allocation (`ProgramMemory::allocate`), so the padding stays zero either way. M0 must pin the exact bytes with a test before M1 changes the writer.
- `elf_task_wrapper` is unchanged.

The failure path becomes one place. `TaskFactory::elf` returns the task or sweeps the group it allocated (`blocks.sweep_group(group)`) before returning the `ElfError`; `Kernel::load_elf_program` sweeps only for `CannotBeScheduled`, through the same port. The two direct `release_group_allocations` calls on the global are gone.

### D. Tests after the change

- A `CountingBlocks` fake in `#[cfg(test)]`, in `kernel/src/memory/test_blocks.rs` (declared `#[cfg(test)] pub(crate) mod test_blocks;` in `memory/mod.rs`). It implements `ForGroupMemory` over `std::alloc`, keeps a table of live blocks (pointer, layout, owner), implements `sweep_group` as "free every live `BlockOwner::Group(g)` block", `group_bytes` as the sum, and exposes `live_blocks()` and `bytes_for(owner)` for assertions. It is a shared test fixture, so it lives in the `memory` module rather than in one unit; this is the one place where the "scaffolding in the unit under test" rule needs a shared home. Record that in the PR.
- `task_stack.rs`, `program_memory.rs` and the `new_elf_task_*` tests in `task.rs` use a leaked `CountingBlocks` (`Box::leak`) instead of the global heap. Leak checks become `assert_eq!(blocks.live_blocks(), 0)`, exact and independent of any other test. `heap_used()` is deleted.
- `lifecycle/adapters.rs` tests of the group-release adapter use the fake for the memory half.
- Tests that need the real manager as an adapter test (`MemoryManager`'s own tests, `syscall/mod.rs`, the `kernel.rs` group tests) stay on the real manager.

## Decisions taken

- **D1 — One four-method port, not three.** Allocation, free, group sweep and group accounting all act on owner-tagged blocks and the fake implements all four honestly. Splitting would give each consumer a smaller trait but multiply fakes. Revisit if a consumer needs only one method (the lifecycle adapter needs `sweep_group` only; if its fake becomes noisy, split then).
- **D2 — No `OwnedBlock` handle.** Honour `docs/decisions/owner-block-routing-handle-deferred.md`. The port keeps raw `NonNull` plus layout.
- **D3 — `unsafe fn` on `free_owned` and `sweep_group`.** The contract is real and the adapter keeps the `unsafe` in one documented place; implementers keep the short `///` linking `docs/rationale/kernel-slab-heap.md` or `group-stamped-program-memory.md`.
- **D4 — `TaskFactory` owned by `Kernel`, not added to `KernelServices`.** Same reasoning as the lifecycle plan: do not grow the locator.
- **D5 — Trait object in `TaskStack`.** Stack allocation and drop are cold (once per task). The 8-byte (x86_32) cost per task is accepted and recorded.
- **D6 — Test shim `Task::new` stays.** About 60 call sites in other modules' tests would otherwise churn for no gain. The shim is `#[cfg(test)]` and lives in `task.rs`.
- **D7 — The install writes bytes.** It removes an `unsafe` block and makes the layout testable; the record's in-memory format is unchanged and pinned by M0.
- **D8 — `stats`, `release_held` and boot operations stay concrete.** They belong to the composition root and to reporting.

## Verification principles

- Each commit passes `cargo xtask check`, run per commit with the output captured to a file and the exit code recorded (`cargo xtask check > out.log 2>&1; echo $?`). Never read a verdict from a truncated tail.
- The final head also passes `cargo xtask verify` on a quiet host, with the head SHA recorded next to the verdict (`AGENTS.md`, Toolchain notes): run it alone, confirm no `qemu-system-x86` process and a low load average first, capture the log to a file, read the verdict from the stage list.
- Memory is on every path: boot, `LoadElf`, `Spawn`, `Exit`, `Kill`. The integration suites on both architectures are the behavioural proof, with these watched especially: `kstats_mem`, `rom_release`, `ps_listing`, `elf_launch_failure`, `ctrl_c`, `boot_and_exit_status`, `bench_allocator` (compare the numbers it prints before and after; an unexplained shift is a failure).
- **Unsafe baseline.** The `unsafe` count must not rise. The ELF install rewrite removes a block; the trait adapter adds some. Run `cargo xtask check-style` and, if it reports a decrease, `cargo xtask check-style --update-baseline` in the same commit; never `--allow-increase` without a decision record. New files count only after `git add`.
- **Comment baseline.** Comments are frozen per file and only ratchet down. Do not move a comment into a new file (it counts as new); delete it, or keep the short `unsafe` doc comment the rules allow.
- **486 baseline.** No `AtomicU64`, no floating point, no `cpuid`. Report the release kernel size before and after on both arches.

## Milestones

One commit each, bare imperative subjects, no prefix. After each commit run the retro step-end mode (`.opencode/skills/retro/SKILL.md`) and append friction events to `plans/group-memory-port-impl.md`.

### M0 — Pin the behaviour and settle the unverified claims

1. List the existing tests that pin: argv layout and addresses (`new_elf_task_writes_argv_into_the_program_record`, `the_record_argv_addresses_the_groups_copy_not_the_callers_blob`, the empty-argument cases), group ownership of the image, load-failure release, "the group holds the image, not a copy of the ELF file", distinct groups, stack watermark, stack drop. Record the list in the impl log.
2. Add a test that pins the **bytes** of the program block for a fixed ELF fixture and argument blob: read `[record_at, total_len)` back as a slice and assert the whole region (record fields, table entries relative to `base`, strings, the zero padding), on the host's pointer width. This is the proof that M1's byte writer is identical to today's typed writer. Run it on both pointer widths if the test host cannot (record `x86_32` evidence from the QEMU suites instead and say so).
3. Add tests for the two failure paths that have no test today, if missing: scheduling failure after a successful load releases the group (`load_elf_program`), and a stack drop frees its block.
4. Run `rg 'elf_arch' kernel arch` and `rg 'FunctionTask' .` to size M3.
5. Check how `check-style` counts `unsafe` (keyword occurrences, `unsafe fn` declarations, `unsafe impl`): grep `xtask/src` for the survey. The answer decides whether the two `unsafe fn` trait methods raise the count.

Gate: `cargo xtask check`. These tests pass unchanged after the last commit.

### M1 — Pure program plan and safe install (change C)

1. Add `ProgramPlan` and `write_program`; rewire `new_elf_task_with_arguments` to them. Delete the raw-pointer block.
2. Unit tests on a `Vec<u8>` and a made-up `base`: plan arithmetic (zero arguments, one, many, empty-string argument, a blob that ends exactly on an alignment boundary); `write_program` against the expected byte layout; `argc` is the NUL count.
3. The M0 byte-pin test passes unchanged.

Gate: `cargo xtask check`; `unsafe` count falls.

### M2 — The port and the fake

1. Add `ForGroupMemory`. Implement it for `MemoryManager<A>` by moving the bodies of `alloc_with_owner`, `dealloc_owned`, `release_group_allocations` and `group_bytes`; delete the inherent methods and update every caller in the same commit (they compile only through the trait). Callers: `task_stack.rs`, `memory/program_memory.rs`, `task.rs`, `kernel.rs`, `lifecycle/adapters.rs`, `syscall/hosts.rs`, `syscall/user_memory.rs`, `kstatsd.rs`, `syscall/mod.rs` tests, `kernel.rs` tests.
2. Add `memory/test_blocks.rs` with `CountingBlocks` and its own unit tests (allocate and free adjust the counters; sweep frees only `Group` blocks and spares `Stack` blocks, matching `deallocate_by_owner`; `group_bytes` sums both).
3. Because the fake has no production caller yet and the port has the real manager as its production implementation, this commit is valid on its own: the trait has callers (the migrated modules), the fake is `#[cfg(test)]`.

Gate: `cargo xtask check`; `bench_allocator` numbers unchanged (record them).

### M3 — Thread the port through tasks, stacks and images

1. `TaskStack` and `ProgramMemory` take the port; delete their `ensure_test_memory` lines and the `#[cfg(test)]` imports.
2. Add `TaskFactory`; give `Kernel` the field; move `Kernel::new`, `setup`, `load_elf_program` and the `Spawn` host onto it. Add `Kernel::schedule_function`; update the two `arch/*/src/main.rs` call sites; delete `FunctionTask` and the free constructors that have no caller left (`new_entrypoint_task`, `idle_task_factory`, `new_elf_task_with_arguments`).
3. Add the `#[cfg(test)]` `Task::new` shim so the other modules' tests compile unchanged.
4. Move the tests of `task.rs`, `task_stack.rs` and `program_memory.rs` to the `CountingBlocks` fake. Delete `heap_used()`.
5. Change the lifecycle adapter's memory field to `&'static dyn ForGroupMemory`; its test uses the fake for the memory half.
6. Both load-failure sweeps go through `blocks.sweep_group`.

Gate: `cargo xtask check`; every M0 test passes unchanged.

### M4 — Documentation

1. `docs/architecture/memory.md`: state that owner-block allocation, free, sweep and accounting are the `ForGroupMemory` port, implemented by `MemoryManager`; that tasks, stacks and images obtain memory through a `TaskFactory` built at boot; and that the ELF install is the pure `ProgramPlan` plus a safe writer. Keep every existing invariant word for word.
2. `docs/rationale/group-stamped-program-memory.md`: update the `ProgramMemory` description if it names the global manager.
3. Grep `docs/`, `AGENTS.md` and `docs/rationale/` for `alloc_with_owner`, `dealloc_owned`, `release_group_allocations`, `FunctionTask`, `new_entrypoint_task`, `new_elf_task_with_arguments`; update each hit. Files under `plans/` are history.
4. Answer the seven review questions of the design checklist in the PR description.

Gate: `cargo xtask check`.

### V — Merge evidence

1. Confirm a quiet host. Record the head SHA.
2. `cargo xtask verify > <scratch>/verify.log 2>&1; echo $?`. Read the stage list in the log; a truncated log means the suite never ran.
3. Quote per-arch results for the watched suites above, with exact commands, and the `bench_allocator` before/after numbers.
4. `[IRQGUARD]` must stay silent.
5. Record the release kernel size before and after on both arches.

## Risks

- **A block freed twice or never.** The four paths that free are: `TaskStack::drop` (`Stack` owner), the group sweep (`Group` owner, last member), `Dealloc`/`take_boxed` (user `Alloc` blocks, `Group` owner) and the load-failure sweep. Do not add or remove one. M0 and the fake's counters check each.
- **Stack memory outlives the sweep.** `deallocate_by_owner` matches `Group` only; stacks are freed by their owner's `Drop`. The fake must mirror this exactly, or tests prove the wrong thing.
- **IF=0.** `with_tiers` keeps its interrupt guard; the trait impl calls it as today. Do not move the guard.
- **The shim hides real-heap coupling.** Tests that go through `Task::new` still use the global test heap. That is accepted for other modules; do not claim those tests are hermetic.
- **Layout drift.** The byte-writer must reproduce padding exactly. The M0 byte-pin test exists for this; do not weaken it to make M1 pass.
- **Test-only surface.** `CountingBlocks`, the `Task::new` shim and `ensure_test_memory` are `#[cfg(test)]`. No production item may exist only for them.
- **A `dyn` field in `Task`.** `Task` is `Send + Sync`-sensitive through `SharedTask`/`KernelCell`; the port trait is `Send + Sync`, so `&'static dyn ForGroupMemory` is too. Confirm at the first compile.

## Out of scope

- A typed `OwnedBlock` handle (decided against; see D2).
- Ports for `stats`, `release_held`, `bootstrap`, `setup` and `print_config`, and moving `rom.rs` and `kstatsd.rs` off the concrete manager.
- Making the kernel heap policy pluggable beyond today's `KernelMemoryAllocator`.
- Retiring the `services()` locator, the owned port-grant table, the resched port (survey items 1C, 5, 6, 7).
- Changing group id allocation (`GroupId::allocate` stays a static counter).

If the work finds a related issue, write a `docs/todo/` file; do not widen this PR (checklist, section 8).

## Definition of done

- No module outside `memory/` and the composition root names `MEMORY_MANAGER`; task, stack and loader code takes `&'static dyn ForGroupMemory`.
- No production function contains `ensure_test_memory`.
- `new_elf_task_with_arguments` is replaced by `TaskFactory::elf`, a pure `ProgramPlan` and a safe `write_program`; the raw-pointer install block is gone.
- Both load-failure sweeps use the port.
- `task.rs`, `task_stack.rs` and `program_memory.rs` tests run on `CountingBlocks` with exact leak assertions.
- Every M0 test, including the byte-pin test, passes unchanged on the last commit.
- `cargo xtask check` is green on every commit; `cargo xtask verify` is green on the final head, with the head SHA and evidence in the PR.
- The `unsafe` and comment counts do not rise; release kernel size on both arches is recorded.
- `docs/architecture/memory.md` names the port and the factory.
- `plans/group-memory-port-impl.md` holds the evidence and friction logs, and the PR description follows `.github/pull_request_template.md`.
