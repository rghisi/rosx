# Futex and locks — implementation evidence log

Parent document: `plans/futex-locks.md`. Base: `main@d37bf19`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 strengthens the existing real-kernel test `kill_reclaims_the_group_only_when_the_last_member_dies` instead of adding a duplicate fake-only test. Production code is unchanged: after the first kill the named task is `Terminated`, its sibling is not, and the group's service remains bound; after the second kill the group has none. This is a test-placement deviation from the plan's wording, not a behaviour change.
- The scheduling/interrupt invariants remain intact: `Kernel::kill_task` keeps its existing `without_preemption` window, and the task, future, scheduler and memory mutations keep their existing guards. The test adds no interrupt-mask call, lower-layer concrete type, dependency or wire surface.
- Checklist section 7 applies to the allocator baseline: measurements must name their tree and be repeated on both architectures. The clean-HEAD baseline below is the reference for later M3 comparisons; no production behaviour or release-code change is introduced by this test-only commit.
- Review questions for this commit: (1) the impl log and test names match the code; (2) the test names no new lower-layer concrete type; (3) the existing group release path is exercised by the IPC name, with no alternate release route added; (4) the create/release loop is unchanged and this test-only diff has no new hot-loop cost; (5) nothing in `system` or `protocol/*` changed, so no new approval is needed; (6) the baseline is `484f90f1564474850fca08118d73d9c1a2d465f8`, and later comparisons must name their own head; (7) x86_32 has no production code or footprint change in M0, and its allocator run passed in 143.50 s.

## Milestones

### M0 — pin the behaviour

**Edit and characterisation.** `kernel/src/kernel.rs` now asserts all three requested consequences in `kill_reclaims_the_group_only_when_the_last_member_dies`: the first (named) task is terminated, the second sibling remains live, and a service bound to their shared group stays bound until the second task is killed. The group-name assertion is deliberate: `group_bytes` also counts stack blocks, so it cannot prove that a group sweep did not happen. `cargo test -p kernel kill_reclaims_the_group_only_when_the_last_member_dies -- --test-threads=1` → 1 passed, 0 failed (857 filtered out). The unchanged production path therefore satisfies the new assertions.

**Gate.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check-commit cargo xtask check` → `PASS`, exit 0, head `484f90f1564474850fca08118d73d9c1a2d465f8`, 44 seconds; the log ends with `==> check: all stages green`, and the kernel unit suite reports 858 passed, 0 failed. The wrapper records `DIRTY-TREE` because this is the pre-commit working tree.

**Clean-HEAD integration baseline (`484f90f1564474850fca08118d73d9c1a2d465f8`).** The commands were `ROSX_ARCH=<arch> ROSX_KERNEL_ELF=<absolute kernel> cargo test -p tests-integration --test ctrl_c -- --test-threads=1` and the same with `--test bench_allocator -- --ignored --test-threads=1`, each through the `suite.sh` wrapper. `ctrl_c` passed on x86_64 (exit 0, 10 s wrapper / 6.42 s test) and x86_32 (exit 0, 7 s wrapper / 6.54 s test). The ignored `bench_allocator` workload also passed on both: x86_64 exit 0, 115.08 s test; x86_32 exit 0, 143.50 s test. Each test asserts that its transcript has no `BAD-FREE`. The recorded benchmark values are the test durations above; there is no earlier tree in this plan to compare against (baseline delta 0.0% by self-reference). A full `bench_baseline` sweep was not run.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | by-hand-env.sh found the x86 kernels and boot-chain files absent; built both with cargo xtask build | ENV-TRAP | two cold builds
M0 | full bench_baseline wrapper waited for a pre-existing xtask verify in hidden-pixel and was cancelled after 600 s; full sweep not run | ENV-TRAP | 10 minutes
M0 | retro friction script left an extra blank line at EOF; removed it before the gate | UNGUARDED | negligible
