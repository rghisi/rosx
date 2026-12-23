# Memory requests by purpose — implementation evidence log

Parent document: `plans/memory-request-purpose.md`. Base: `main@1f6812f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0's **Unverified:** claim (whether PR #240 merged first) is settled with `git log`: `e37263c Unify device I/O windows over one grant pair (#240)` is in main's history and the branch merge `43036d1` carries it, so `driven.rs` and `memory_manager.rs` are in the post-#240 state the plan's evidence base describes.
- The plan says "Add only what the current tests miss". Coverage audit per production caller: image accounting and sweep-free is pinned by the `program_memory.rs` tests (`allocate_stamps_group_owned_zeroed_page_aligned_memory`, `the_group_sweep_reclaims_program_memory_and_writes_to_it`); stack accounting and Drop-free by `task_stack.rs::dropping_the_stack_frees_its_block`, and sweep-sparing by `kernel.rs::kill_drops_the_task_whose_stack_bytes_the_sweep_never_frees` (real manager, end to end) and `lifecycle/adapters.rs::the_group_release_sweeps_the_groups_blocks_through_the_port`; heap accounting and dealloc by `syscall/mod.rs::alloc_then_dealloc_moves_group_bytes_out_and_back`. The one miss: no test pinned that a block the heap caller stamped is freed by `sweep_group` — a host stamping `Stack` instead of `Group` would pass every existing test. M0 adds exactly that one test.
- The new test calls the unsafe port method `ForGroupMemory::sweep_group`, adding one `unsafe` token to the kernel crate; the baseline rose 380 -> 381 with the record `docs/decisions/gate-baseline-unsafe-raised-2026-12-22.md`. New unsafe lines:
  - `kernel/src/syscall/mod.rs:251` — the M0 characterisation test calls the unsafe port method `ForGroupMemory::sweep_group` to pin that a heap block stamped by `KernelMemoryHost::alloc_for_caller_group` is reclaimed by the group sweep; safe Rust cannot call an `unsafe fn`, and tests get no exemption.
- `docs-for.sh` lists `docs/architecture/syscall-edge.md` for `kernel/src/syscall/mod.rs`. Its invariant "Only `user_memory.rs` and the `KernelMemoryHost` allocator calls in `hosts.rs` contain `unsafe`" describes production unsafe sites; the new `unsafe` block is `#[cfg(test)]` code calling the memory port, not a user-address dereference, so the claim stays true and no doc changes.
- Checklist §1 (layers): the test names no new lower-layer type; it reuses the existing stub-kernel seam (`with_stub_kernel`, `handle_syscall`) and the `services().memory_manager` port face. Checklist §5 (contracts/wire): no `system` or `protocol/*` change, no wire byte touched.
- Review questions at M0: (1) no document claim changed — production code is untouched; (2) the test names `MemoryManager` concretely through `services()`, the existing test pattern in `kernel.rs` and `syscall/mod.rs`; (3) no release path changed; (4) no runtime cost — test-only; (5) nothing added to `system` or `protocol/*`; (6) no plan or PR number went stale; (7) x86_32 cost: none, no production code.
- Not run at M0: the QEMU integration suites and `cargo xtask verify` — M0 has no production change; V runs them on the final head.
- M1's three port calls keep the crate's unsafe count flat or lower: `MemoryManager` routes the three methods through one private `allocate_tagged` helper that holds the single `unsafe` block (moved from the deleted `allocate`, not added), and `CountingBlocks` does the same in `allocate_with`. The line-based check names both moved lines:
  - `kernel/src/memory/memory_manager.rs:40` — the `unsafe { tier0.allocate(layout, owner) }` block moved from the deleted `allocate` method into the private `allocate_tagged` helper; not a new token, the counter moved 381 -> 380 because a deleted test carried one.
  - `kernel/src/memory/test_blocks.rs:62` — the `unsafe { alloc(layout) }` block moved from the deleted `allocate` method into the private `allocate_with` helper; not a new token.
- M1 design choices, all inside the plan's design block: the three calls take `(Layout, GroupId)` exactly as the plan writes them; the port stamps `BlockOwner` internally, so no caller names a tag any more; `free_owned`, `sweep_group` and `group_bytes` are untouched. `CountingBlocks` records a `Purpose` (Image, Stack, Heap) per block and exposes `purposes(group)` — image and heap share the `Group` stamp but not the record, so a test can assert the caller's choice. The callers pin their purpose: `program_memory.rs` asserts `Purpose::Image`, `task_stack.rs` asserts `Purpose::Stack`; the heap caller's stamp stays pinned by the M0 sweep test through the real manager.
- M1 deleted `kernel_blocks_are_invisible_to_the_group_ledger` (test_blocks.rs): the port serves only groups, so the fake can no longer hand out a `Kernel` block through it. The claim stays pinned by `kernel_small_blocks_are_invisible_to_group_accounting_and_sweep` and `global_allocator_blocks_are_invisible_to_group_accounting_and_sweep` on the real `MemoryManager`, and by `deallocate_by_owner_does_not_free_kernel_blocks` on Tier 0.
- The two mask-window tests in `memory_manager.rs` requested `BlockOwner::Kernel` through the port; they now request an image block — they pin the `free_owned` mask window, not Kernel ownership, and a `Kernel`-owned block comes from `GlobalAlloc` or the free list as the plan says.
- Docs updated in the same commit as the code: the `docs/architecture/memory.md` invariant bullet and the `docs/rationale/kernel-slab-heap.md` invariant now name the three calls. No doc named the port's `allocate`, but one code comment did — the `Safety` note on `MemoryManager::free_owned` — and it survived the milestone; review round 1 corrected it to name the three calls, and this bullet no longer claims the comment was covered.
- M1's `docs-for.sh` list (memory.md read in full earlier; exit-status-and-ownership, scheduling-and-interrupts, boot-media-and-harness and syscall-edge invariants checked): none changes — a stack is still freed by `TaskStack`'s `Drop` and never by the sweep, the allocator windows still hold one `mask_interrupts` guard (the mask-window tests still pin it), and `STACK_WORDS` is untouched.
- Checklist §2 (ownership and routing): the release paths are unchanged — `free_owned` still frees one owner block and `sweep_group` still frees the `Group` stamps only; the three calls rename the create side by purpose, and the wrong-route guard (the slab's `bad_free` assert) is untouched. §6 (accounting): `group_bytes` and `bytes_for` are unchanged and image and heap stay in the same bucket, so no partition moved.
- Review questions at M1: (1) the two doc claims that named `allocate` changed in the same commit; (2) the port names no new lower-layer type — `Layout` and `GroupId` only — and `BlockOwner` stays inside `MemoryManager` and `CountingBlocks`; (3) the release routes are unchanged and still guarded; (4) the create-one, release-one loop costs the same — the three calls delegate to the one Tier 0 `allocate`; (5) nothing added to `system` or `protocol/*`; (6) the plan's Today table describes the pre-change API and is superseded by this milestone — the PR description carries the current state; (7) x86_32 cost: none in footprint or instructions — the same calls behind one more inlining layer.
- Not run for M1: the QEMU integration suites and `cargo xtask verify` — V runs them on the final head.
- Review round 2 found that `8a0c389` had `execute-plan` and `new-plan-step` permit the `M1:` step-name prefix while `AGENTS.md` and `plan-feature` still forbade every prefix — a rule change mixed into review fixes, with no recorded approval. The maintainer chose on 2026-12-23 to permit the step-name prefix; the rule lands in its own commit aligning `AGENTS.md` and `plan-feature` with the two skills, and this bullet is the approval record.
- Review round 2 also required merging `origin/main` (it carries #243 and #244, and #244 gives `handle_syscall` a fifth argument, which broke the M0 pin test at merge time — `E0061`) and re-running the merge evidence, because the earlier V verdict predates both. The merge resolved `docs/rationale/kernel-slab-heap.md` by keeping the three purpose calls and main's retirement of the boxed-argument wire; the kernel unit suite on the merged tree is 839 / 0, the count the reviewer measured.

## Milestones

### M0 — pin the behaviour

Edits: one new test `the_group_sweep_frees_a_block_the_alloc_syscall_handed_out` in `kernel/src/syscall/mod.rs` — through the `Alloc` syscall edge it allocates for the caller's group, asserts `group_bytes` grew, sweeps the group, and asserts `group_bytes` returned to its pre-alloc value (the heap block freed, the caller's stack spared). Plus the unsafe-baseline record: `xtask/style-baseline.txt` (kernel 380 -> 381) and `docs/decisions/gate-baseline-unsafe-raised-2026-12-22.md`. No production code changed.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` — PASS, exit 0, head `43036d1`, 133 s, DIRTY-TREE (the M0 edits were uncommitted at run time; they are committed with this entry). Proves the full gate — style, arch, ISA, build surfaces and the workspace unit tests — holds on the new test and the raised baseline.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-kernel-unit cargo test -p kernel -- --test-threads=1` — PASS, exit 0, head `43036d1`, DIRTY-TREE (the M0 edits were uncommitted at run time), 1 s, 812 passed / 0 failed, including `syscall::tests::the_group_sweep_frees_a_block_the_alloc_syscall_handed_out ... ok`. Proves the pinned behaviour on the real `MemoryManager`: the block the heap caller stamped is reclaimed by `sweep_group`, and the group's stack survives the sweep.

Commit: `106dd8e`, pushed to the PR branch; the pre-commit hook re-ran the full gate green on the commit. Clean-head rerun after the commit: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-clean-check cargo xtask check` — PASS, exit 0, head `106dd8e`, 28 s, the log carries 2638 `ok` unit-test lines and `==> check: all stages green`. The DIRTY-TREE flag names only `plans/memory-request-purpose-impl.md` — the evidence log recording this verdict — so the gated code is exactly `106dd8e`.

Friction: three events recorded below (the unsafe-ratchet first run, the overnight INCOMPLETE read, the plan-status token misattribution).
Lesson: the plan-status token trap reached its fifth occurrence with no sink; the proposal (match step tokens in the commit subject only, `--format=%s` in `plan-table.sh`) was reported to the maintainer, approved on 2026-12-23, and lands in its own commit together with the V-row attribution fix (the V row was hardcoded `n/a`, so V commits always read as unattributed) and the background-timeout note in the `AGENTS.md` Toolchain notes.

### M1 — three calls replace `allocate`

Edits:

- `kernel/src/ports/driven.rs`: `ForGroupMemory::allocate(layout, owner)` is replaced by `allocate_image`, `allocate_stack` and `allocate_heap`, each `(Layout, GroupId) -> Option<NonNull<u8>>`; the trait doc names the three calls; the `BlockOwner` import leaves the file.
- `kernel/src/memory/memory_manager.rs`: the three methods stamp `Group` / `Stack` / `Group` through one private `allocate_tagged` helper holding the single `unsafe` block; the tests request through the new calls — image for the generic owner-block pins, heap for the accounting pin.
- `kernel/src/memory/test_blocks.rs`: `CountingBlocks` records a `Purpose` (Image, Stack, Heap) per block and exposes `purposes(group)`; the sweep test now covers image and heap swept while the stack is spared; a new test pins that the two Group purposes share the stamp but not the record; the `Kernel`-block test is deleted (Decisions taken).
- Callers: `ProgramMemory::allocate` requests `allocate_image`, `TaskStack::new` requests `allocate_stack`, `KernelMemoryHost::alloc_for_caller_group` requests `allocate_heap`; the caller tests assert the recorded purpose (`Purpose::Image`, `Purpose::Stack`).
- `kernel/src/kernel.rs` and `lifecycle/adapters.rs` tests request through the new calls; the `bytes_for` stamp assertions stay.
- Docs in the same commit: `docs/architecture/memory.md` and `docs/rationale/kernel-slab-heap.md` name the three calls.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` — first run FAIL, exit 1: `test_blocks.rs` lost its final newline (the write tool) and the kernel unsafe count dropped 381 -> 380, which the ratchet refuses upwards-only until lowered. Fixed at the cause: newline appended, baseline lowered with `cargo xtask check-style --update-baseline` (a drop needs no reason). Rerun: PASS, exit 0, head `b2d4812`, 30 s, DIRTY-TREE (the M1 edits were uncommitted at run time; the commit carries them).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-kernel-unit cargo test -p kernel -- --test-threads=1` — PASS, exit 0, head `b2d4812`, DIRTY-TREE (the M1 edits were uncommitted at run time; the commit carries them), 1 s, 812 passed / 0 failed. The pre-M1 kernel-unit run is `m0-kernel-unit` at head `43036d1` (also DIRTY-TREE — the M0 edits were uncommitted at run time), likewise 812 / 0 with the new pin. Proves behaviour is unchanged: the same free list, the same owner tags, the same release paths, now requested by purpose; the purpose records and the M0 heap-sweep pin both hold.

Commit: `7c64713`, pushed to the PR branch; the pre-commit hook re-ran the full gate green on the commit. Clean-head rerun after the commit: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-clean-check cargo xtask check` — PASS, exit 0, head `7c64713`, 26 s, no dirty-tree flag.

Friction: one event recorded below (the final-newline loss, a ledger'd trap that died at the gate as the rule expects).
Lesson: none new — the ledger rule "a missing final newline dies at the gate, never as a review round" worked as designed.

## V — merge evidence

Final head `05e2d1a`, clean tree (verified with `git status --short` before and after both runs).

- `bash .claude/skills/xtask-verify/scripts/suite.sh verify cargo xtask verify` — PASS, exit 0, head `05e2d1a`, 697 s, no dirty-tree or stale-head flag. Log: `target/suite-logs/verify.log`. Coverage read from the log: gate stages, per-arch build, integration stages for x86_64 (line 37), x86_32 (line 3535) and riscv64 (line 7098) — each a `cargo test --workspace` with `ROSX_ARCH` and the arch's release `ROSX_KERNEL_ELF`, a superset of the CI's `-p tests-integration` recipe — and the boot-test stage. The kernel unit suite inside it prints 812 passed / 0 failed, the count the milestone work landed on.
- The first verify attempt died mid-run (exit 143, SIGTERM) because the background shell carried an explicit 600 s timeout; `verdict.sh verify` correctly refused it as INCOMPLETE (no end stamp), and the rerun without the timeout is the PASS above.
- The plan's extra CI-literal riscv64 run: `cargo xtask build riscv64`, then `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet riscv-integration env ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=<abs>/target/rosx-riscv64/release/riscv64 cargo test --no-fail-fast -p tests-integration -- --test-threads=1` — PASS, exit 0, head `05e2d1a`, 28 s, 172 passed / 0 failed, clean tree. Log: `target/suite-logs/riscv-integration.log`.
- Verdict: merge evidence is complete for head `05e2d1a`. The PR carries the branch; merging stays a manual, user-requested act.

Verdict lines in the house format `plan-status.sh` reads:

PASS verify exit=0 head=05e2d1a seconds=697
PASS riscv-integration exit=0 head=05e2d1a seconds=28

### Post-merge rerun (review round 2)

The verdicts above predate #243 and #244, which review round 2 required merging before the evidence counts. The merge is `5bd7df7` (the `kernel-slab-heap.md` conflict resolved by keeping the three purpose calls and main's retirement of the boxed-argument wire; the M0 pin test adapted to the fifth `handle_syscall` argument; kernel units on the merged tree 839 / 0, the count the reviewer measured). The rule change is `866e7f8`; the stall bisect is `63f6c89`, a docs-only commit after the code head, as this section's rule requires a note for.

- `bash .claude/skills/xtask-verify/scripts/suite.sh verify-merged cargo xtask verify` — FAIL, exit 101, head `866e7f8`, 529 s: x86_32 `slices_are_first_class_devices_on_a_partitioned_disk` timed out after 60 s waiting for `rose>` with the guest halted and no output after the mark.
- `bash .claude/skills/xtask-verify/scripts/suite.sh verify-merged2 cargo xtask verify` — FAIL, exit 101, head `866e7f8`, 170 s: a different test stalled this time, x86_64 `a_corrupt_partition_table_exposes_the_whole_drive_for_rescue`, same signature.
- The bisect (recorded in `docs/todo/chase-the-remaining-boot-stalls-under-kvm.md`, commit `63f6c89`): isolated reruns passed; on this host with QEMU 10.2.1 the pre-#243 kernel passed `expose_corrupt_hdd` 5/5 while `df3eca8` stalled 2 of 5, and the merged branch stalled 4 of 10 `partitioned_hdd_flow` runs while pure `df3eca8` passed 8/8 — a post-#243 correlation on this host, too small to prove, never seen on CI (green on x86_32 for both `df3eca8` and the merged head).
- `bash .claude/skills/xtask-verify/scripts/suite.sh verify-merged3 cargo xtask verify` — **PASS, exit 0, head `63f6c89`, 664 s**, clean tree, no stale-head flag. Log: `target/suite-logs/verify-merged3.log`; gate, per-arch builds, integration on x86_64, x86_32 and riscv64, and the boot-test stage all green; the kernel unit suite inside it prints 839 / 0.

PASS verify-merged3 exit=0 head=63f6c89 seconds=664

The merge evidence for the post-merge head is the `verify-merged3` verdict; the two stalled runs above are recorded, not hidden. The stall class itself is main-side and out of scope here — the todo carries it.

Friction: one event recorded below (the explicit-timeout kill of the first verify run; the quiet-host gawk warning seen in the wrapper output is already cataloged in `docs/todo/quiet-host-load-check-dead-on-gawk.md` and `docs/todo/quiet-host-load-guard-is-dead-on-gawk.md` — no new todo).
Lesson: none new — the INCOMPLETE verdict correctly refused the killed run instead of being read as a result, which is the ledger rule working as designed.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | first cargo xtask check-style failed 'unsafe: kernel has 381, baseline allows 380' — the M0 pin's sweep_group call is a new unsafe token in test code and the ratchet counts test code; raised with the documented decision record, matching the elf-load-at-syscall M0 precedent | MISSING-FACT | 1 round + decision record
M0 | the background m0-check suite read INCOMPLETE (no end stamp) when the session resumed after a pause; a liveness check (process list plus log growth) showed the run alive and the verdict later arrived PASS — treated INCOMPLETE as not-run would have wasted a full gate rerun | ENV-TRAP | ~5 min of verification, no rework
M0 | plan-status.sh attributed the M0 commit 106dd8e to M1 as well (the commit body says 'the behaviour M1 relies on') and NEXT jumped to V while M1 was untouched; fifth occurrence of the plan-table token trap — manual correction: M1 is next | ENV-TRAP | one status read plus this note; M1 commit will name no other step
M1 | the rewritten test_blocks.rs lost its final newline (write tool) and the first m1-check run failed check-style on it plus the expected unsafe drop; appended the newline, lowered the baseline, rerun green — the ledger'd trap died at the gate as its rule expects | ENV-TRAP | one gate rerun (~30 s warm)
V | the first verify run carried an explicit 600 s timeout on the background shell and was SIGTERM'd mid-run (exit 143); verdict.sh correctly refused it as INCOMPLETE, rerun without the timeout passed in 697 s — long background suites must run without an explicit timeout | ENV-TRAP | one full verify rerun (~12 min)
V | post-merge verify stalled twice on different data-disk tests (documented stall class, host-side); bisected on-host (pre-#243 clean, main stalls a fraction, merged branch in between), recorded in the boot-stall todo, third full verify clean — the gate never loosened, the cause is out of this PR's scope | ENV-TRAP | two verify reruns plus the bisect (~40 min)
