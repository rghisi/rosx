# Futex and locks — implementation evidence log

Parent document: `plans/futex-locks.md`. Base: `main@d37bf19`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 (at commit `76a276c81e5c7846279c5614e845ed1448e845ac`) strengthened the existing real-kernel test `kill_reclaims_the_group_only_when_the_last_member_dies` instead of adding a duplicate fake-only test. Production code was unchanged: after the first kill the named task was `Terminated`, its sibling was not, and the group's service remained bound; after the second kill the group had none. M1 later replaced that test with the approved same-group and whole-program cases. This was a test-placement deviation from the plan's wording, not a production behaviour change.
- The scheduling/interrupt invariants remain intact: `Kernel::kill_task` keeps its existing `without_preemption` window, and the task, future, scheduler and memory mutations keep their existing guards. The test adds no interrupt-mask call, lower-layer concrete type, dependency or wire surface.
- Checklist section 7 applies to the allocator baseline: measurements must name their tree and be repeated on both architectures. The clean-HEAD baseline below is the reference for later M3 comparisons; no production behaviour or release-code change is introduced by this test-only commit.
- Review questions for this commit: (1) the impl log and test names match the code; (2) the test names no new lower-layer concrete type; (3) the existing group release path is exercised by the IPC name, with no alternate release route added; (4) the create/release loop is unchanged and this test-only diff has no new hot-loop cost; (5) nothing in `system` or `protocol/*` changed, so no new approval is needed; (6) the baseline is `484f90f1564474850fca08118d73d9c1a2d465f8`, and later comparisons must name their own head; (7) x86_32 has no production code or footprint change in M0, and its allocator run passed in 143.50 s.
- M0 commit: `76a276c81e5c7846279c5614e845ed1448e845ac`.
- M1 invariants and choice: `TaskLifecycle::kill` must stamp each completion before teardown, retire each task through the scheduler, and release a group only after its last live member dies. A caller in the target's group keeps the decided single-task exception. Cross-group kill validates every live member before mutation; discovery scans the task arena (at most 1024 slots), and teardown is O(live group members). Handle-yielding arena iteration is needed because tasks do not store their own handles. No `system` or `protocol/*` layout, syscall number or error code changes.
- M1 review questions: (1) the ownership document now covers whole-program kill and distinguishes voluntary Exit from parked-member teardown; (2) the new port exposes task handles and a vector, while the arena's handle type stays internal; (3) every target uses the same `kill_one` release route and the existing last-live-member predicate; (4) one kill allocates one target vector, scans at most 1024 arena slots, and tears down O(live group members); (5) no `system` or `protocol/*` change needs approval; (6) syscall 42 and both kill error codes are unchanged, the M0 commit is `76a276c81e5c7846279c5614e845ed1448e845ac`, and the clean-HEAD benchmark baseline is `484f90f1564474850fca08118d73d9c1a2d465f8`; (7) x86_32 pays the bounded arena walk plus the existing per-member teardown, with no new user-space instruction or wire cost.
- M2 invariants: `handle_syscall` only routes, `decode` stays pure, and `UserMemory` remains the only user-word dereference adapter. `FutureRegistry` remains the sole owner of future slots and `FutureOwner` metadata; `kernel/src/future/futex.rs` is a pure FIFO index, not another ownership authority. Wake, cancellation, consumption, task discard and `reclaim_group` all remove table entries. No new `unsafe`, dependency or `protocol/*` change was added.
- M2 key choice: the table key stores `FutureOwner` plus the address rather than a bare `GroupId`. For user programs this is exactly `(group, address)`; `FutureOwner::Kernel` gives kernel-owned callers a singleton key without inventing a group ID. The future arena remains the authority for that owner.
- M2 review questions: (1) `futex-and-locks.md`, `syscall-edge.md`, `ipc-and-futures.md` and the ownership document describe the implemented numbers, key, cleanup and cancellation routes; (2) the syscall host is a trait and the production adapter is the only concrete kernel/services boundary; (3) futex release goes through future consumption or the lifecycle discard/reclaim routes, not an independent free; (4) registration and wake use bounded ordered indexes, with the 1024-slot registry and 1000-waiter drain tests; (5) `system` changes are only the plan-approved syscall numbers 52/53 and `FutexValueMismatch = 0x0B01`, with no protocol or shared-layout change; (6) M1's committed-head measurements remain historical and M2 has no benchmark claim yet; (7) x86_32 uses the same bounded algorithms with 32-bit addresses and no new user-space instruction or atomic requirement, and its release footprint must be measured on the M2 commit.

## Milestones

### M0 — pin the behaviour

**M0 edit and characterisation (superseded by M1).** At M0, `kernel/src/kernel.rs` asserted all three requested consequences in `kill_reclaims_the_group_only_when_the_last_member_dies`: the first (named) task was terminated, the second sibling remained live, and a service bound to their shared group stayed bound until the second task was killed. The group-name assertion was deliberate: `group_bytes` also counts stack blocks, so it could not prove that a group sweep did not happen. `cargo test -p kernel kill_reclaims_the_group_only_when_the_last_member_dies -- --test-threads=1` → 1 passed, 0 failed (857 filtered out) on the unchanged M0 production path. M1 replaced this test with the whole-program semantics below.

**Gate.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check-commit cargo xtask check` → `PASS`, exit 0, head `484f90f1564474850fca08118d73d9c1a2d465f8`, 44 seconds; the log ends with `==> check: all stages green`, and the kernel unit suite reports 858 passed, 0 failed. The wrapper records `DIRTY-TREE` because this is the pre-commit working tree.

**Clean-HEAD integration baseline (`484f90f1564474850fca08118d73d9c1a2d465f8`).** The commands were `ROSX_ARCH=<arch> ROSX_KERNEL_ELF=<absolute kernel> cargo test -p tests-integration --test ctrl_c -- --test-threads=1` and the same with `--test bench_allocator -- --ignored --test-threads=1`, each through the `suite.sh` wrapper. `ctrl_c` passed on x86_64 (exit 0, 10 s wrapper / 6.42 s test) and x86_32 (exit 0, 7 s wrapper / 6.54 s test). The ignored `bench_allocator` workload also passed on both: x86_64 exit 0, 115.08 s test; x86_32 exit 0, 143.50 s test. Each test asserts that its transcript has no `BAD-FREE`. The recorded benchmark values are the test durations above; there is no earlier tree in this plan to compare against (baseline delta 0.0% by self-reference). A full `bench_baseline` sweep was not run.

### M1 — `Kill` ends the program

**Implementation.** `TaskLifecycle::kill` now distinguishes the decided same-group exception from a cross-group program kill. Cross-group kills collect live members through `ForReadingTaskRecords::group_members`, validate all of them before mutation, and call the existing `kill_one` teardown/retirement path for each. `TaskManager` gets the live-member walk through `GenerationalArena::visit_with_handles`; no task or group identity is duplicated outside the arena. The old M0 single-task group expectations were replaced by explicit same-group and whole-program tests. `docs/architecture/exit-status-and-ownership.md` now states the group semantics and the arena bound.

**Unit tests.** `cargo test -p kernel -- --test-threads=1` → 864 passed, 0 failed. The new cases cover same-group single-task kill, every live member of a cross-group program, a sibling blocked on the main completion, a sibling blocked on IPC, and a background pipeline stage in another group. `group_members_lists_only_live_members_of_one_group` and `visit_with_handles_yields_valid_handles_across_pages` pin the new iteration. No new `unsafe`, `system`/`protocol/*` change, syscall number or error code was added.

**Check.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` → `PASS`, exit 0, head `76a276c81e5c7846279c5614e845ed1448e845ac`, 52 seconds; `==> check: all stages green`, with 864 kernel tests passed. The wrapper records `DIRTY-TREE` because this is the pre-commit tree.

**QEMU gates.** Each command was `env ROSX_ARCH=<arch> ROSX_KERNEL_ELF=<absolute M1 kernel> cargo test -p tests-integration --test <suite> -- --test-threads=1`, wrapped as `suite.sh m1-<suite>-<arch>`. The x86_64 kernel was `target/rosx/release/rosx`; the x86_32 kernel was `target/rosx-i486/release/rosx-x86_32`. All six verdicts are `PASS`, exit 0, head `76a276c81e5c7846279c5614e845ed1448e845ac`, with `DIRTY-TREE` because they ran before the M1 commit:

| architecture | `ctrl_c` | `pipes` | `shell_background` |
|---|---:|---:|---:|
| x86_64 | 6 s | 22 s | 7 s |
| x86_32 | 6 s | 23 s | 6 s |

**Committed-head measurements.** M1 commit `6c357061a1c787e520338e8a8054e85ade1dbd40` was rebuilt cleanly with `cargo xtask build x86_64` and `cargo xtask build x86_32`; the M0 baseline worktree at `76a276c81e5c7846279c5614e845ed1448e845ac` was built with the same commands. `stat` and `size -A` produce these byte counts (M0 → M1, delta):

| architecture | file | `.text` | `.rodata` | `.data` | `.got` | `size -A` total |
|---|---:|---:|---:|---:|---:|---:|
| x86_64 | 1,442,808 → 1,449,552 (**+6,744**) | 263,902 → 269,278 (**+5,376**) | 11,134 → 11,086 (−48) | 8,784 → 8,792 (+8) | 1,616 → 1,664 (+48) | 355,788 → 361,172 (+5,384) |
| x86_32 | 332,020 → 333,100 (**+1,080**) | 212,139 → 212,875 (**+736**) | 8,418 → 8,082 (−336) | 4,872 → 4,860 (−12) | 104 → 104 (0) | 293,729 → 294,117 (+388) |

`.bss` is unchanged (70,352 bytes x86_64; 67,968 bytes x86_32). File size includes non-alloc sections such as symbols, so its delta differs from the `size -A` total. The x86_32 cost is therefore +1,080 file bytes and +736 `.text` bytes for the bounded group walk and per-member teardown.

**Committed gate.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-committed-check cargo xtask check` → `PASS`, exit 0, head `6c357061a1c787e520338e8a8054e85ade1dbd40`, 40 seconds, clean tree. This evidence commit is documentation-only after that verdict.

### M2 — the futex

**Implementation.** `kernel/src/future/futex.rs` contains `FutexFuture` and the pure ordered waiter table. `FutureRegistry` registers futex futures in the existing arena, wakes a bounded FIFO prefix, and removes table entries on consumption, cancellation, task discard and group reclamation. The futures syscall domain decodes numbers 52/53, validates the word through `UserMemory::read_u32`, and maps a differing value to `FutexValueMismatch`. `usrlib` has the opaque-handle wait wrapper, the wake-count wrapper and `FutexError`; their lack of an in-tree caller is deliberate until M3, as the plan specifies. The new architecture document is linked from `AGENTS.md` and the subsystem map.

**Unit tests.** `cargo test -p kernel -- --test-threads=1` → 880 passed, 0 failed. The cases cover a differing value, invalid addresses, capacity refusal, wake with no waiter, wake count and FIFO order, direct and waitset-child cancellation, a killed waiter before wake, group release, registry full without a table insertion, and a 1000-waiter bounded drain. `cargo test -p usrlib` → 132 unit tests plus 3 handle-guard and 11 thread-guard tests passed, including the futex error mapping.

**Check.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check cargo xtask check` → `PASS`, exit 0, head `158c5eaa830bd622cbfa53044045ddeb851cacbd`, 80 seconds, `DIRTY-TREE` because this is the pre-commit tree. After the documentation corrections, `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check-final cargo xtask check` → `PASS`, exit 0, same head, 42 seconds, `DIRTY-TREE`. Both logs end with `==> check: all stages green`. The design-review trigger for `system/` was checked against the real diff: only the two approved syscall numbers and the one approved error code changed; no `protocol/*` file or shared layout changed.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | by-hand-env.sh found the x86 kernels and boot-chain files absent; built both with cargo xtask build | ENV-TRAP | two cold builds
M0 | full bench_baseline wrapper waited for a pre-existing xtask verify in hidden-pixel and was cancelled after 600 s; full sweep not run | ENV-TRAP | 10 minutes
M0 | retro friction script left an extra blank line at EOF; removed it before the gate | UNGUARDED | negligible
M1 | initial kernel run failed the two old single-task group assertions after whole-program kill; updated those tests to the approved semantics | TASK | one test-update round
M2 | waitset-child cancellation initially unlinked the parents before notification, leaving the waiter blocked; added a futex-specific notify-without-unlink route and reran the suite | TASK | one targeted test and one full rerun
