# Memory model seam — implementation evidence log

Parent document: `plans/memory-model-seam.md`. Base: `main@1f6812f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The takeover merged `origin/main` (`055c5d03`, PR #245) into the branch first (merge `91f8b7a8`): the plan's prerequisite reading — `plans/mmu-roadmap.md` and `docs/architecture/memory-models.md` — only exists there, and the branch's earlier merge of main predated it. No code change; the merge touched no file this plan edits.
- The `mem` capture per port used a disposable integration test (`tests-integration/tests/zz_m0_mem_capture.rs`, driven by `ROSX_ARCH` + `ROSX_KERNEL_ELF`, printing the report after boot). It was deleted before the M0 commit, after the pattern of `plans/memory-tiers-results.md` (disposable harness, never committed).

## Milestones

### M0 — pin the behaviour

**Unverified items, settled by reading on `91f8b7a8` (no code change):**

- What `cargo xtask check` builds and tests (`xtask/src/main.rs`): `gate_stages` (check-style, check-arch, check-skills, check-help, skill-smoke, then check-isa which builds the x86_32 user apps and kernel) → `cargo test --workspace --exclude tests-integration -- --test-threads=1` after `build_apps` + `pack_rom` for x86_64 → `cargo test -p tests-integration --lib`. A new crate is built and unit-tested only when it is a workspace member: the root `Cargo.toml` `members` list is explicit (only `protocol/*` is a glob), so `memory/flat` must be listed there. `check-arch` (`xtask/src/check_arch.rs`) fails in both directions — every workspace crate needs a rule in `xtask/arch-rules.txt` and every rule must name a workspace crate — so M2 adds `memory-flat: kernel system` there.
- PR #216 and #219 (static dispatch `Platform`): **both still open, neither merged** (`gh pr view`). `Platform` is today the associated-type trait (`type Cpu`, `type ElfArch`, `type PortIo`, `type Algorithm`, `const IO_POOL`), and `Kernel::new<P: Platform>` boxes each into a `&'static dyn` (`kernel/src/kernel.rs:63`). The plan's `type Memory: MemoryModel` rides this shape unchanged; if #216 or #219 lands first, it edits the same three files and this plan rebases on it.

**Baseline measurements at head `91f8b7a8`, unchanged code** (the tree the gates below ran on):

- Release kernel sizes (rebuilt with the xtask's own command — `cargo build --release -p <pkg> --target <spec> -Zbuild-std=core,alloc,compiler_builtins -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec`; file bytes from `stat`, sections from `size -A`, log `/home/ghisi/tmp/opencode/pr247/m0-sizes.txt`):
  - x86_64 `target/rosx/release/rosx`: 1 442 936 B; `.text` 265 934, `.rodata` 10 862, `.data` 8 776, `.bss` 70 344.
  - x86_32 `target/rosx-i486/release/rosx-x86_32`: 327 996 B; `.text` 208 475, `.rodata` 8 298, `.data` 4 868, `.bss` 67 964.
  - riscv64 `target/rosx-riscv64/release/riscv64`: 441 248 B; `.text` 168 942 (+ `.text.init` 156), `.rodata` 8 651, `.data` 8 776, `.bss` 216, `.stack` 65 536.
- `mem` after boot to the shell prompt, one `mem` at the prompt (disposable harness above):
  - x86_64: used 1 749 KiB (1%), free 127 794, total 129 544, largest free 126 683, free blocks 47.
  - x86_32: used 1 467 KiB (1%), free 128 160, total 129 628, largest free 127 062, free blocks 50.
  - riscv64: used 6 676 KiB (2%), free 253 172, total 259 849, largest free 252 931, free blocks 28.

**Gate on unchanged code** (both verdicts from `target/suite-logs/`, head `91f8b7a8`, clean tree):

- `suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=91f8b7a8 seconds=140`. Proves the gate is green before any edit, so every later failure is attributable to a milestone.
- `suite.sh test cargo xtask test` → `PASS test exit=0 head=91f8b7a8 seconds=405`. Proves the unit and QEMU integration suites (x86_64) pass on the merged base — the plan's base moved from `1f6812f` to this merge (#245, #246, #248 landed on top), and behaviour is unchanged across all of it.

M0 changes no code; the commit carries this log entry only.

### M1 — `BlockStore` replaces the internal port

**Edits:**

- New `kernel/src/platform/memory.rs`: the public `BlockTag` enum (`Group(GroupId)`, `Stack(GroupId)`) and the public `BlockStore` trait (`allocate`, `free`, `sweep`, `group_bytes`) — the plan's design, exactly. `platform/mod.rs` gains `pub mod memory;`.
- `kernel/src/ports/driven.rs`: the internal `ForGroupMemory` trait leaves the tree, with its `Layout`/`NonNull` imports.
- `MemoryManager` implements `BlockStore`; `allocate` maps the tag to the same `BlockOwner` stamp the three old methods applied (`Group` → `BlockOwner::Group`, `Stack` → `BlockOwner::Stack`; image and heap share `BlockTag::Group`, as `allocate_heap` already stamped `Group`). `BlockOwner` stays internal to the allocator, as the plan says. Bodies of `free`/`sweep`/`group_bytes` are the old `free_owned`/`sweep_group`/`group_bytes` unchanged.
- Every caller migrated: `TaskStack` (`allocate(layout, BlockTag::Stack(group))`, `free` on drop), `TaskFactory`/`Task::build` (`&'static dyn BlockStore`), `ProgramMemory` (`BlockTag::Group`), the lifecycle `GroupReleaser` (`sweep`), `KernelMemoryHost` (`allocate(BlockTag::Group)`, `free`), `kstatsd`, and the test doubles and tests in `task.rs`, `kernel.rs`, `syscall/mod.rs`, `memory_manager.rs`, `program_memory.rs`, `task_stack.rs`, `lifecycle/adapters.rs`.
- `kernel/src/memory/test_blocks.rs` (`#[cfg(test)]` double): records the `BlockTag` instead of a `Purpose`; `purposes()` became `tags()`. Image and heap are no longer distinguishable in the double — they never were in Tier 0 — so the two tests that asserted the `Purpose` split now assert the tag record; every byte-accounting and sweep-sparing assertion is unchanged.
- Documents made false by the rename, updated in the same commit: `docs/architecture/memory.md`, `docs/architecture/exit-status-and-ownership.md`, `docs/architecture/design-review-checklist.md`, `docs/rationale/kernel-slab-heap.md`, `docs/rationale/kernel-manager-send.md`, `docs/rationale/group-stamped-program-memory.md`. The `docs/decisions/` records that name `ForGroupMemory` are history and stay.

**Decisions:**

- The plan's `BlockStore::allocate` collapses `allocate_image`/`allocate_heap` into one call with `BlockTag::Group`. This keeps `BlockOwner` (the allocator's stamp) out of the public trait while preserving the exact stamping behaviour; the M0 `mem` baselines and the Tier 0 tests pin that behaviour.
- No `unsafe` baseline change: the removed trait's two `unsafe fn` tokens and the new trait's two are equal (the first `check-style` run reported a false −2 because `check-style` reads `git ls-files` and the new file was not yet staged; staging it made the count exact).

**Gate** (head `bdcf1f6b` + the staged edits):

- `cargo test -p kernel -- --test-threads=1` → 849 passed, 0 failed. Proves the migrated callers, the double and every Tier 0/Tier 1 accounting test behave as before under the new trait.
- `suite.sh --no-quiet check-m1 cargo xtask check` → `PASS check-m1 exit=0 seconds=31` (DIRTY-TREE: the milestone edits were uncommitted while it ran; the pre-commit hook re-runs the full gate on the commit itself).

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | session opened on a branch whose main-merge predated #245, so the plan's own reading list (plans/mmu-roadmap.md, docs/architecture/memory-models.md) did not exist until origin/main was merged in; resume.sh did not surface it | ENV-TRAP | ~10 min of git archaeology before the first edit
M0 | suite.sh check after the impl-log edit reported DIRTY-TREE; a docs-only milestone entry cannot pass a clean-tree verdict, so the clean-tree gate must run before the log edit | ENV-TRAP | one extra verdict line to explain
M0 | quiet-host.sh printed awk error "cannot use gawk builtin load as variable name" during the test-suite quiet check; harmless but noisy | ENV-TRAP | none, ignored
M1 | first check-style run after the trait move reported a false unsafe drop (376 to 374) because check-style reads git ls-files and the new platform/memory.rs was untracked; staging it first makes the count exact | ENV-TRAP | one misleading gate run, ~5 min
