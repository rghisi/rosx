---
priority: normal
date: 2026-12-08
trigger: the next shuffle run of the kernel unit tests that fails memory::memory_manager::tests::kernel_small_blocks_are_invisible_to_group_accounting_and_sweep
---

# `kernel_small_blocks_are_invisible_to_group_accounting_and_sweep` depends on test order

`memory::memory_manager::tests::kernel_small_blocks_are_invisible_to_group_accounting_and_sweep`
failed under a shuffled run at head `f927801` (PR #213):

- Command: `cargo test -p kernel -- --test-threads=1 -Z unstable-options --shuffle-seed 15`
- Panic: `assertion failed: left: 104, right: 96` at `kernel/src/memory/memory_manager.rs:464`
  (`assert_eq!(manager.group_bytes(group), 64 + ALLOC_HDR)`).

Facts recorded so far:

- The test passes alone (run three times by the reviewer) and this PR changes no file in
  `kernel/src/memory/`. The `state.rs` test renames in `f927801` change the shuffle order, so
  a new order now reaches the latent problem.
- The same seed passed on `48e6391` and on `7b03295` in the reviewer's runs, and a full
  seed-15 run passes on a different host at the same head (`/tmp/opencode/pr213/r3-seed15.log`,
  exit 0) — the failure is not reproducible everywhere, which fits a host-dependent cause.
- The cause is not proved. The likely cause: the group byte count depends on the alignment of
  the test's heap buffer (`vec![0u8; 1024 * 1024]` in `make_manager`); the 8-byte difference
  looks like alignment padding that depends on the buffer's address, which depends on host
  heap state. `origin/main` was not checked with an equal test order, so whether this is a
  pre-existing latent failure there is unknown.

Fix direction (not done in PR #213): make `make_manager` align the start address of the test
memory (e.g. allocate the buffer with a fixed alignment instead of a plain `Vec<u8>`), or make
the assertion independent of the alignment.
