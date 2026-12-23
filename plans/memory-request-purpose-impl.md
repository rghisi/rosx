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

## Milestones

### M0 — pin the behaviour

Edits: one new test `the_group_sweep_frees_a_block_the_alloc_syscall_handed_out` in `kernel/src/syscall/mod.rs` — through the `Alloc` syscall edge it allocates for the caller's group, asserts `group_bytes` grew, sweeps the group, and asserts `group_bytes` returned to its pre-alloc value (the heap block freed, the caller's stack spared). Plus the unsafe-baseline record: `xtask/style-baseline.txt` (kernel 380 -> 381) and `docs/decisions/gate-baseline-unsafe-raised-2026-12-22.md`. No production code changed.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` — PASS, exit 0, head `43036d1`, 133 s, DIRTY-TREE (the M0 edits were uncommitted at run time; they are committed with this entry). Proves the full gate — style, arch, ISA, build surfaces and the workspace unit tests — holds on the new test and the raised baseline.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-kernel-unit cargo test -p kernel -- --test-threads=1` — PASS, exit 0, head `43036d1`, 1 s, 812 passed / 0 failed, including `syscall::tests::the_group_sweep_frees_a_block_the_alloc_syscall_handed_out ... ok`. Proves the pinned behaviour on the real `MemoryManager`: the block the heap caller stamped is reclaimed by `sweep_group`, and the group's stack survives the sweep.

Commit: `106dd8e`, pushed to the PR branch; the pre-commit hook re-ran the full gate green on the commit. Clean-head rerun after the commit: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-clean-check cargo xtask check` — PASS, exit 0, head `106dd8e`, 28 s, the log carries 2638 `ok` unit-test lines and `==> check: all stages green`. The DIRTY-TREE flag names only `plans/memory-request-purpose-impl.md` — the evidence log recording this verdict — so the gated code is exactly `106dd8e`.

Friction: three events recorded below (the unsafe-ratchet first run, the overnight INCOMPLETE read, the plan-status token misattribution).
Lesson: the plan-status token trap is at its fifth occurrence with no sink; the proposal (match step tokens in the commit subject only, `--format=%s` in `plan-table.sh`) is reported to the maintainer and lands only with approval, in its own commit.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | first cargo xtask check-style failed 'unsafe: kernel has 381, baseline allows 380' — the M0 pin's sweep_group call is a new unsafe token in test code and the ratchet counts test code; raised with the documented decision record, matching the elf-load-at-syscall M0 precedent | MISSING-FACT | 1 round + decision record
M0 | the background m0-check suite read INCOMPLETE (no end stamp) when the session resumed after a pause; a liveness check (process list plus log growth) showed the run alive and the verdict later arrived PASS — treated INCOMPLETE as not-run would have wasted a full gate rerun | ENV-TRAP | ~5 min of verification, no rework
M0 | plan-status.sh attributed the M0 commit 106dd8e to M1 as well (the commit body says 'the behaviour M1 relies on') and NEXT jumped to V while M1 was untouched; fifth occurrence of the plan-table token trap — manual correction: M1 is next | ENV-TRAP | one status read plus this note; M1 commit will name no other step
