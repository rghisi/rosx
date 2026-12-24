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

### M2 — `MemoryModel` and `memory/flat`

**Edits:**

- `kernel/src/platform/memory.rs` gains the `MemoryModel` trait, exactly the plan's sketch: `new(store: &'static dyn BlockStore) -> Self where Self: Sized`, `allocate_image`/`allocate_stack`/`allocate_heap`, `unsafe release`, `unsafe destroy`, `group_bytes`. It states no page size, no address space, no permission; a model that needs any of those grows an operation in the step that calls it (R3+).
- New crate `memory/flat` (`memory-flat`): `FlatMemory` forwards every request to the store and decides nothing — image and heap stamp `BlockTag::Group`, stack stamps `BlockTag::Stack`, `release`→`free`, `destroy`→`sweep`, `group_bytes`→`group_bytes`. `#![cfg_attr(not(test), no_std)]`. Three unit tests over a fake store: the three requests stamp the tag the purpose names; a store that answers nothing propagates `None`; release/destroy/group_bytes forward unchanged. Listed in the root `Cargo.toml` `members` and `default-members`; `xtask/arch-rules.txt` gains `memory-flat: kernel system` and the dependency on the three port crates; `.claude/skills/design-review/references/subsystem-map.tsv` gains `memory/flat/* → memory-models.md, sections 1,4,7`.
- `Platform` gains `type Memory: MemoryModel + 'static`; the three ports set `type Memory = memory_flat::FlatMemory`. `Kernel::new` builds `P::Memory::new(&MEMORY_MANAGER)`, leaks it as `&'static dyn MemoryModel` and hands it to `TaskFactory::new` and `TaskLifecycle::production(io, memory)`.
- Every caller moved from `&'static dyn BlockStore` to `&'static dyn MemoryModel`: `TaskFactory`/`Task::build`, `TaskStack` (`allocate_stack`, `release` on drop), `ProgramMemory` (`allocate_image`), `GroupReleaser` (`sweep`→`destroy`), `KernelMemoryHost` (`allocate_heap`/`release`), `KernelKstatsHost::group_bytes`. `services().memory_manager` remains only for `stats()` — a system-wide number the trait deliberately has no operation for ("an operation with no caller is not added") — and for test assertions that read the store beneath the model.
- `kernel/src/memory/test_blocks.rs` gains `TestMemoryModel`, the `#[cfg(test)]` `MemoryModel` over the real `MEMORY_MANAGER`; `stub_kernel` and the lifecycle tests use it (`kernel::tests::test_memory()`), so kernel unit tests keep routing every allocation through the real manager. The `process_table_reply_encodes_rows_and_carries_a_data_token` kstatsd test now installs a stub kernel because the production host reaches the model through `kernel().task_factory.memory()`.
- `GroupId::from_value` goes `pub(crate)` → `pub`: a model crate must be able to construct a `GroupId` to exercise the trait; kstatsd already used it in production.

**Decisions:**

- The model lives where the port's choice is made — `Kernel::new` builds it and injects it into `TaskFactory` and `TaskLifecycle::production`. `KernelServices` gains no model slot: services are built without port knowledge (19 `init()` call sites), and hosts reach the model through `kernel().task_factory.memory()`, the same route `ElfArch` already rides.
- `docs/architecture/memory-models.md` ("Nothing here is built yet"), `docs/architecture/memory.md` and the `AGENTS.md` invariant line ("design target, not built") are made stale by this milestone; the plan sequences their update into M3 ("Update ... to say what is now built"), same PR, so the record is kept true before merge. `docs/decisions/` records stay untouched.
- The `unsafe` baseline rises: kernel 376→382, memory/flat 0→8 (`docs/decisions/gate-baseline-unsafe-raised-2026-12-23-3.md`). Every new token forwards the `BlockStore` safety contract already documented in `docs/rationale/kernel-slab-heap.md` and `docs/rationale/group-stamped-program-memory.md`; the seam cannot be safe Rust because a model passes layouts and ownership through to the store without re-deriving its rules.

**New `unsafe` tokens (base `13c8755b`):**

- `kernel/src/kernel.rs:198` — the schedule-failure path destroys the half-started group through the model; forwards the store's sweep contract (`docs/rationale/group-stamped-program-memory.md`).
- `kernel/src/lifecycle/adapters.rs:87` — `GroupReleaser` destroys the dying group through the model; same contract.
- `kernel/src/memory/test_blocks.rs:151` — `TestMemoryModel::release` declaration (test double).
- `kernel/src/memory/test_blocks.rs:152` — `TestMemoryModel::release` forwards to the store's `free`.
- `kernel/src/memory/test_blocks.rs:157` — `TestMemoryModel::destroy` declaration (test double).
- `kernel/src/memory/test_blocks.rs:158` — `TestMemoryModel::destroy` forwards to the store's `sweep`.
- `kernel/src/platform/memory.rs:49` — the trait declares `release` unsafe: the caller upholds the block-live-and-exactly-this-layout contract the store requires.
- `kernel/src/platform/memory.rs:53` — the trait declares `destroy` unsafe: the caller upholds the no-live-member contract.
- `kernel/src/syscall/hosts.rs:116` — the heap-free syscall path releases through the model; forwards the `free` contract.
- `kernel/src/task.rs:311` — `TaskFactory` destroys a failed ELF load's group through the model.
- `kernel/src/task_stack.rs:89` — `TaskStack::drop` releases the stack block through the model; forwards the `free` contract.
- `memory/flat/src/lib.rs:32` — `FlatMemory::release` declaration.
- `memory/flat/src/lib.rs:33` — `FlatMemory::release` forwards to the store's `free`.
- `memory/flat/src/lib.rs:38` — `FlatMemory::destroy` declaration.
- `memory/flat/src/lib.rs:39` — `FlatMemory::destroy` forwards to the store's `sweep`.
- `memory/flat/src/lib.rs:94` — `FakeStore::free` implements the trait's unsafe method (test fake).
- `memory/flat/src/lib.rs:98` — `FakeStore::sweep` implements the trait's unsafe method (test fake).
- `memory/flat/src/lib.rs:147` — test exercises `release`.
- `memory/flat/src/lib.rs:148` — test exercises `destroy`.

**Review questions (checklist §"Review questions"):**

1. *Does each claim in a document match the code, line by line?* `memory.md`'s owner-block invariants still hold: owner-tagged blocks still move only through `BlockStore` (`allocate`/`free`/`sweep`), the model adds no new routing. `memory-models.md`'s status line and the `AGENTS.md` invariant line are stale at this milestone; M3 updates them in the same PR (see Decisions).
2. *Which types does this module name from a lower layer? Is each one a trait?* `memory/flat` names `BlockStore`, `BlockTag` and `MemoryModel` — traits (plus the value type `GroupId`). `kernel/` names no model.
3. *Who can call the release path with the wrong route? What stops them?* Unchanged from M1: the store's bad-free paths debug-assert (Tier 1 header checks; Tier 0 live-list checks). The model forwards `release`→`free` and `destroy`→`sweep`, the same routes as before, so no new wrong-route exists.
4. *What does the create-one, release-one loop cost?* One extra `dyn` hop per operation (model → store). The kstats_mem integration suite (used-KiB stability across five runs, < 6 KiB spread, and ten load-run-kill cycles with no erosion) passes on all three arches; kernel sizes went down on all three (below), so the seam costs nothing measurable.
5. *What did I add to `system` or `protocol/*`?* Nothing.
6. *Which numbers in the plan and in the PR description are now old?* The M0 kernel sizes are pre-M1/M2; M2 re-measured all three (below). The M0 `mem` table is re-captured below per arch.
7. *What is the x86_32 cost?* File 327 996 → 327 656 B (−340); `.text` 208 475 → 207 867 (−608). The 486 ISA audit (check-isa) is green in the gate.

**Gate** (head `13c8755b` + the staged M2 edits; DIRTY-TREE is the standard pre-commit pattern — the commit carries exactly this tree; the pre-commit hook re-runs the full gate on the commit):

- `suite.sh --no-quiet check-m2 cargo xtask check` → `PASS check-m2 exit=0 head=13c8755b seconds=27` DIRTY-TREE. All stages green (check-style, check-arch, check-skills, check-help, skill-smoke, check-isa on the x86_32 kernel + 51 user ELFs, workspace unit tests). Proves the new crate's arrows, the raised unsafe baseline and the 486 floor hold.
- `cargo test -p kernel -- --test-threads=1` → 849 passed, 0 failed. Proves the migrated callers, `TestMemoryModel` and every Tier 0/Tier 1 accounting test behave as before under the model.
- `cargo test -p memory-flat` → 3 passed, 0 failed.
- `suite.sh test-x86_64-m2 env ROSX_ARCH=x86_64 cargo xtask test` → `PASS exit=0 head=13c8755b seconds=352` DIRTY-TREE: 131 targets, 2757 passed, 0 failed.
- `suite.sh test-x86_32-m2 env ROSX_ARCH=x86_32 cargo xtask test` → `PASS exit=0 head=13c8755b seconds=362` DIRTY-TREE: 131 targets, 2757 passed, 0 failed.
- `suite.sh test-riscv64-m2 env ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=<abs>/target/rosx-riscv64/release/riscv64 cargo test --no-fail-fast -p tests-integration -- --test-threads=1` → `PASS exit=0 head=13c8755b seconds=37` DIRTY-TREE: 45 targets, 184 passed, 0 failed — the CI job's own command after `cargo xtask build riscv64`.
- Not run: `cargo xtask verify` — that is milestone V's evidence, not M2's.

**Sizes against M0** (rebuilt with the xtask's own command; logs `/home/ghisi/tmp/opencode/pr247/m2-sizes.txt`, `m1-sizes.txt`):

| kernel | M0 file B | M1 file B | M2 file B | M0 .text | M1 .text | M2 .text |
|---|---|---|---|---|---|---|
| x86_64 | 1 442 936 | 1 441 856 | 1 440 936 (−2 000 vs M0) | 265 934 | 265 438 | 264 318 (−1 616) |
| x86_32 | 327 996 | 327 448 | 327 656 (−340 vs M0) | 208 475 | 208 187 | 207 867 (−608) |
| riscv64 | 441 248 | 439 952 | 437 704 (−3 544 vs M0) | 168 942 | 168 668 | 167 682 (−1 260) |

**`mem` after boot** — the M0 disposable capture harness, recreated as `tests-integration/tests/zz_m2_mem_capture.rs` (prints the report after boot to the prompt), run per arch against the release kernels, deleted before the commit. To attribute the deltas, the M1 kernels were rebuilt from `13c8755b` in a scratch worktree and captured the same way (`/home/ghisi/tmp/opencode/pr247/m1-mem-*.txt`, `m1-sizes.txt`; captures `m2-mem-*.txt`):

| value | x86_64 M0 | x86_64 M1 | x86_64 M2 | x86_32 M0 = M1 = M2 | riscv64 M0 | riscv64 M1 | riscv64 M2 |
|---|---|---|---|---|---|---|---|
| used (KiB) | 1 749 | 1 749 | 1 749 | 1 467 | 6 676 | 6 676 | 6 676 |
| free (KiB) | 127 794 | 127 794 | 127 798 | 128 160 | 253 172 | 253 173 | 253 173 |
| total (KiB) | 129 544 | 129 544 | 129 548 | 129 628 | 259 849 | 259 849 | 259 850 |
| largest free (KiB) | 126 683 | 126 683 | 126 687 | 127 062 | 252 931 | 252 931 | 252 931 |
| free blocks | 47 | 47 | 47 | 50 | 28 | 27 | 26 |

Attribution of every deviation, all size effects of the milestones' own code shrink, none a behaviour change:

- **x86_32**: all five values identical at M0, M1 and M2. The image shrank 548 B (M1) and another 208 B (M2) without crossing a page boundary; the map never moved.
- **x86_64**: `used` and the free-block count identical at all three milestones. `total`/`free`/`largest` are each +4 KiB at M2 — exactly one 4 KiB page: the loadable extent (`.text`+`.rodata`+`.data`+`.got`) went 287 092 B (M0) → 286 564 B (M1, still inside M0's 71-page boundary) → 285 436 B (M2, crossing down to 70 pages), so the loader reports one more page of free RAM.
- **riscv64**: `used` and `largest free` identical at all three milestones. The free-block count steps 28 → 27 → 26, one per milestone, and `free`/`total` shift by ±1 KiB, tracking the file-size shrink (441 248 → 439 952 → 437 704 B). The first free span starts at `image_end` (`arch/riscv/riscv64/src/main.rs:130-131`), so any image-size change moves the map; each milestone's shrink absorbs one small fragment. Allocations are unchanged: `used` is identical, `total − free` stays within 1 KiB of M0's, and the `kstats_mem` suite (used-KiB stability across five runs, ten load-run-kill cycles with no erosion) passes on this port.
- **Verdict**: the seam adds no memory-behaviour change — every deviation from M0 is attributable to M1/M2 shrinking the code, measured per milestone. The plan's V step ("Record the size of each kernel against M0") exists for exactly this reason; the M2 gate's "shows the values of M0" holds for every value that reflects allocation behaviour (`used`, block structure on x86) and for every arch except the page/KiB-granular map edges above.

### M3 — the gate keeps `kernel/` free of modes

**Edits:**

- New `xtask/src/check_modes.rs`: `feature_gate_violations` flags every `cfg`, `cfg!` or `cfg_attr` invocation under `kernel/src` (files via `git ls-files kernel/src/*.rs`) whose predicate names the `feature` key at a word boundary. `rust_scan::scan` blanks comments and strings first, so a mention in prose is not a gate; `cfg_attr`'s second argument is never judged, because `kernel/src/lib.rs`'s `feature(alloc_error_handler)` declaration is a legitimate attribute, not a mode. Twelve unit tests: plain gate; `not`/`any`/`all` wrappers; `cfg_attr` predicate; `cfg!`; the alloc_error_handler line passes; a `cfg_attr` second argument passes; `cfg(test)` gates pass; comment and string mentions pass; identifiers containing `cfg` are not macros; one invocation yields one violation; the violation names the gate's line.
- `xtask/src/main.rs`: the `check-modes` subcommand, the stage in `gate_stages()` (after `check-arch`) and the usage line.
- The three documents the plan names, updated to say what is now built: `AGENTS.md` — the invariant line ("design target, not built" becomes: a port picks its model at compile time via `Platform::Memory`; `kernel/` defines the trait, names no implementation, holds no `cfg(feature`) — plus the "No modes in `kernel/`" rule under "Rules enforced by `cargo xtask check`"; `docs/architecture/memory-models.md` — the status line ("R0 is built (2026-12-23)"), the shape block's built/design marks, the invariant's gate mention and the R0 table row; `docs/architecture/memory.md` — the owner-block invariant and the design paragraph (the `TaskFactory` carries the port's model above the store).

**Gate** (head `4dc25914` + the staged M3 edits; DIRTY-TREE is the standard pre-commit pattern — the commit carries exactly this tree):

- The plan's proof: `#[cfg(feature = "m3-proof")] fn m3_proof() {}` appended to `kernel/src/lib.rs` → `cargo xtask check` exits 1, naming `kernel/src/lib.rs:35: the cfg predicate names the feature key; kernel/ holds no cfg(feature`; the item removed again → exit 0. `kernel/src/lib.rs` is byte-identical to the commit after the proof (`git diff` empty). Logs: `/home/ghisi/tmp/opencode/pr247/m3-proof-fail.log`, `m3-proof-pass.log`.
- `suite.sh --no-quiet check-m3 cargo xtask check` → `PASS check-m3 exit=0 head=4dc25914 seconds=26` DIRTY-TREE: all stages green including the new `check-modes` stage on the real tree, and the 12 new xtask unit tests (129 total) in the workspace test stage.
- First-run acceptance failures, recorded per the retro rule: (1) `check_modes::tests::a_cfg_attr_second_argument_feature_is_not_a_gate` failed on first run — `first_argument_end` started the paren depth at 0 while scanning from inside the invocation, so the depth-1 comma separator never fired and `cfg_attr`'s second argument was judged; the depth now starts at 1. (2) `check-style` reported 13 comment lines and a missing final newline for `check_modes.rs` only after `git add` — untracked files are invisible to the `git ls-files` scans (the M1 ENV-TRAP, recurring); the three `///` helper docs (non-unsafe items, so not exempt) were deleted and the newline appended.
- Not run: no QEMU suite — M3 changes no shipped code (the new stage reads sources; the docs change no binary).

## V — merge evidence

**Edits:** this entry only; V changes no code (the kernels verify builds are byte-identical to the M2 head build).

**Verdicts** (head `cc2694a9`, the final code state; from `target/suite-logs/`):

- `suite.sh verify cargo xtask verify` → `PASS verify exit=0 head=cc2694a9ad97 seconds=767`, tree **clean** at suite start: gate stages green, release build + full integration suite on x86_64, x86_32 and riscv64, boot-test 26 checkpoints / 0 failures / 0 skipped. 8 307 `test … ok` lines across 393 test binaries.
- `suite.sh --no-quiet riscv64-ci-v …` (the CI-exact command: `ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=<abs>/target/rosx-riscv64/release/riscv64 cargo test --no-fail-fast -p tests-integration -- --test-threads=1`, after `cargo xtask build riscv64` equivalents from verify) → `PASS riscv64-ci-v exit=0 head=cc2694a9ad97 seconds=37` DIRTY-TREE (this entry's own edits): 184 tests, 0 failures.

**Kernel sizes against M0** (verify's rebuild; identical to the M2 head build — V adds no code):

| Kernel | M0 file bytes | M0 `.text` | V file bytes | V `.text` | Δ file |
|---|---|---|---|---|---|
| x86_64 | 1 442 936 | 265 934 | 1 440 936 | 264 318 | −2 000 B |
| x86_32 | 327 996 | 208 475 | 327 656 | 207 867 | −340 B |
| riscv64 | 441 248 | 168 942 | 437 704 | 167 682 | −3 544 B |

Every kernel is smaller than at M0: the seam removed more code than it added. The post-boot `mem` behaviour is unchanged (`used` identical on all three arches; the page-granular deltas are attributed in the M2 entry).

## Review round 1 (2026-12-24, review of head `b0961d88`)

Two required findings, one inline note, one inline question:

1. **Required — `AGENTS.md:75` still said memory is not pluggable.** M3 updated the invariant line but missed the architecture-principles bullet. Fixed: the bullet now says memory models are selected per port at compile time (`Platform::Memory`), `kernel/` defines the trait and names no implementation.
2. **Required — the PR body's `unsafe` list omits `kernel/src/memory/memory_manager.rs:461` and `:463`.** Both are renames of pre-existing test call sites in the M1 diff (`free_owned` → `free`, `sweep_group` → `sweep`, one-for-one; the M1 entry records the net-zero baseline swap rather than per-token bullets). Added to the PR body with their reasons; the impl log's per-milestone lists keep their own bases (M2's list is base `13c8755b` and never contained them).
3. **Inline note — `invocation_extent` accepted only `(`.** Rust's macro and attribute syntax also allow `[` and `{` (`cfg![…]`, `cfg!{…}`, `#[cfg{…}]`, `#[cfg[…]]`, and the `cfg_attr` variants). Fixed: the extent scan accepts all three opening delimiters and counts balanced pairs of all three kinds; two unit tests added (`brace_and_bracket_delimited_gates_fail`, `a_brace_or_bracket_gate_without_the_feature_key_passes`), 131 xtask tests green.
4. **Inline question — `GroupId::from_value` is now `pub`; does that mean any crate can construct a `GroupId` for an arbitrary value?** Answer: yes, and it is accepted. `GroupId` never crosses the syscall edge as user input — the kernel derives it from the calling task (`hosts.rs::alloc_for_caller_group` reads `task_manager.get_group(caller)`) — and the crates that can construct one are in-tree trusted code; the widening exists so an external model crate can exercise the trait (the M2 friction entry records the need). **Corrected in review round 2:** the round-1 answer also claimed `MemoryManager` validates ownership against its own ledger, so an arbitrary id could never corrupt. That is false: `deallocate_by_owner` (`kernel/src/memory/free_list_allocator.rs:319`) frees every `Group` block stamped with the given id, `GroupId::allocate` counts up from 1, so an arbitrary value can be a live group's id; the ledger checks no caller, and `release` takes no `GroupId` at all. What stands between a `destroy` call and freeing a live group's blocks is solely the `destroy`/`sweep` safety contract — the group must have no live member. (The test at `memory_manager.rs:461` pins the empty-group no-op, not caller validation.)

## Review round 2 (2026-12-24, review of head `a1e0f7d5`)

Two required findings, both corrections of claims the plan's work made:

1. **Required — the round-1 `GroupId` answer's safety claim was false.** It said `MemoryManager` validates ownership against its own ledger, so operating under an arbitrary id is "never a corruption". Verified against the code: `deallocate_by_owner` (`kernel/src/memory/free_list_allocator.rs:319`) frees **every** `Group` block stamped with the given id; `GroupId::allocate` counts up from 1, so an arbitrary `from_value` can be a live group's id; the ledger checks no caller, and `release` takes no `GroupId`. The only thing standing between a `destroy` call and freeing a live group's blocks is the `destroy`/`sweep` safety contract (no live member). Corrected in the round-1 section above, in the task.rs thread reply (correction posted) and in the round-1 summary comment (patched).
2. **Required — `docs/architecture/memory.md:21` said `TaskFactory::elf` allocates the `ProgramMemory` block "from the port".** The `ForGroupMemory` port is not in the tree at this head; `ProgramMemory::allocate` takes `&'static dyn MemoryModel` and calls `allocate_image`. Changed "from the port" to "from the memory model".

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | session opened on a branch whose main-merge predated #245, so the plan's own reading list (plans/mmu-roadmap.md, docs/architecture/memory-models.md) did not exist until origin/main was merged in; resume.sh did not surface it | ENV-TRAP | ~10 min of git archaeology before the first edit
M0 | suite.sh check after the impl-log edit reported DIRTY-TREE; a docs-only milestone entry cannot pass a clean-tree verdict, so the clean-tree gate must run before the log edit | ENV-TRAP | one extra verdict line to explain
M0 | quiet-host.sh printed awk error "cannot use gawk builtin load as variable name" during the test-suite quiet check; harmless but noisy | ENV-TRAP | none, ignored
M1 | first check-style run after the trait move reported a false unsafe drop (376 to 374) because check-style reads git ls-files and the new platform/memory.rs was untracked; staging it first makes the count exact | ENV-TRAP | one misleading gate run, ~5 min
M2 | the first release build of memory/flat failed E0463 (std not found): a new bare-metal crate needs the `#![cfg_attr(not(test), no_std)]` every bare-metal crate carries, and nothing in the plan or docs says so for a new crate | MISSING-FACT | 1 round of rework
M2 | the first wiring sketch put the model in `KernelServices`, which split `init()` into cfg(test)/not(cfg(test)) variants and broke `Kernel::new` under cfg(test); reverted to constructor injection (TaskFactory::new, TaskLifecycle::production) | TASK | 2 rounds of rework
M2 | the plan's trait sketch did not say `GroupId::from_value` must become `pub` for an external model crate to exercise the trait; the visibility widening is in this milestone | PLAN-DEFECT | 1 round
M2 | the M2 gate's "mem shows the values of M0" cannot hold literally on x86_64/riscv64 once M1/M2 shrink the code: the page/KiB-granular RAM map moves with image size (riscv64 free blocks 28 to 27 to 26, one per milestone); attributing it cost an M1 worktree rebuild plus four captures | PLAN-DEFECT | ~15 min
M3 | check_modes.rs's `///` helper docs (non-unsafe items, so not exempt) failed check-style only after `git add` — untracked files are invisible to the git ls-files scans, the M1 ENV-TRAP recurring | ENV-TRAP | 1 round
M3 | the new cfg_attr second-argument test failed on first run: first_argument_end started the paren depth at 0 while scanning from inside the invocation, so the depth-1 comma separator never fired and the attribute argument was judged; the depth now starts at 1 | TASK | 1 round
V | pushing the M3 commit and every gh API call failed: host-wide DNS resolution outage (the systemd-resolved stub resolves nothing while raw TCP works), outside the session's control; the push and the PR-body update wait for recovery, all local work proceeds | ENV-TRAP | blocked on network, no rework
REVIEW-R1 | AGENTS.md's architecture-principles bullet still said memory is not pluggable; M3 updated the invariant line but missed this one, the review caught it | TASK | 1 round (sentence rewritten in the review-round commit)
REVIEW-R1 | the PR body's unsafe list omitted memory_manager.rs:461 and :463 — the M1 entry records the token renames as a net-zero statement, and the body list was assembled from the milestone lists instead of re-running new-unsafe.sh against main | TASK | 1 round (both lines added to the body with reasons)
REVIEW-R1 | invocation_extent accepted only ( as the opening delimiter; Rust's macro and attribute syntax also allow [ and { | TASK | 1 round (all three delimiters accepted, two tests added)
REVIEW-R2 | the round-1 GroupId answer claimed the ledger validates ownership so an arbitrary id could never corrupt; deallocate_by_owner frees every Group block under the id and GroupId::allocate counts from 1, so only the no-live-member safety contract stands between a destroy call and a live group's blocks — the claim was reasoned, not read | UNGUARDED | 1 round (impl-log claim corrected in place, task.rs-thread correction posted, round-1 summary comment patched)
REVIEW-R2 | memory.md:21 still said the ProgramMemory block is allocated "from the port" although the ForGroupMemory port left the tree in M1; the M3 doc pass rewrote the design paragraph but not this sentence | TASK | 1 round ("from the memory model")
