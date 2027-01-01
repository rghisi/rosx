# Verify port selection — implementation evidence log

Parent document: `plans/verify-port-selection.md`. Base: `main@784b367`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 kept document claims as contracts: it changed only a `#[cfg(test)]` characterization test and this evidence log, with no production behavior, ABI or wire format, `unsafe` count, or 486 floor change.
- The runner registry remains the source of port order. The new test pins the current six names and their sequence explicitly.
- No boot-media, ROM, accounting, or architecture behavior changed in M0. There is no create/release loop or new measurement; this log records the host gate, not a QEMU result.
- `all` still rejects an unknown token. With otherwise valid arguments it selects every port and the boot test. The scope line names `boot-test` as ran only when selected and uses `none` for an empty remainder.
- When the boot test is requested, missing x86_32 or x86_64 artifacts are built after the gate and before selected-port integrations. Selected ports keep their existing build path, so a boot disk is not built twice. Boot-media layout and ROM contents are unchanged; usage and documentation consumers are updated in the same commit.
- M2 prints the first scope line only for a passing verdict, immediately after the verdict line. Logs without a scope line keep their previous output.
- The generic V guidance is the default run plus the ports required by the guidance table. This PR's own V keeps its explicit default-only decision from the maintainer.

## Review questions

1. Document claims match the code: M1 updated usage and every stale verify statement in the same commit; M2 pins the scope line in the skill smoke fixture; V records the exact verdict block. `SKILLS.md` has no architecture owner by path and is checked by `check-skills`.
2. No new lower-layer type or dependency was introduced. `VerifySelection` references the existing xtask `ArchSpec`, and the build path reuses existing xtask functions.
3. No resource create/release route was added. Boot-disk creation reuses the existing owner functions, and no release path changed.
4. No guest create/release loop was added. Parsing is O(a·p) in the worst case and scope formatting is O(p²), where a is the argument count and p is the registered-port count, currently 6; all work is host-side.
5. Nothing was added to `system` or `protocol/*`, so no ABI or wire approval was needed.
6. The impl log records the xtask test-count change from 162 to 172 and the final V and gate timings. The plan's CI timings remain historical evidence in its Today section, not new measurements. No benchmark ran.
7. There is no x86_32 guest or runtime cost: this is host xtask orchestration only. Optional boot-test preparation may build the x86_32 disk without changing its layout, and the gate still audits x86_32.

## Milestones

### M0 — pin the behaviour

Added `arch::tests::all_specs_names_and_order_are_pinned` in `xtask/src/arch.rs`. It asserts `x86_64`, `x86_64-mmu`, `x86_32`, `riscv64`, `riscv32`, `psx` in that order. No production code changed.

Ran `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-unit cargo test -p xtask`: `PASS m0-unit exit=0 head=f16f150e04bd seconds=7 DIRTY-TREE`. The tree was dirty only because the milestone edits were uncommitted. All 162 tests passed, including the new test. This proves that the current registry produces the planned names and order and that the characterization test passes with unchanged production code.

Ran `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check`: `PASS m0-check exit=0 head=f16f150e04bd seconds=226 DIRTY-TREE`. This proves that the milestone edits pass the repository gate. No QEMU suite ran.

After the evidence-log edit, reran `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check-final cargo xtask check`: `PASS m0-check-final exit=0 head=f16f150e04bd seconds=51 DIRTY-TREE`.

Milestone commit: `553b0933708ee35ab60f3f1fac850aae5b2c8f74`, pushed to the PR branch.

### M1 — port selection and boot test option

Added the pure `parse_verify_args` selection parser, registry-ordered deduplication, the default and `all` selections, `--boot-test`, and the pure scope-line formatter. `verify_command` now executes only the parsed selection. When the boot test is selected, missing x86_32 or x86_64 artifacts are built before the selected-port integrations; selected ports reuse their existing build path. `run_boot_test` returns its skipped count, and `verify` fails when that count is nonzero while the standalone `test` and `boot-test` callers keep their previous behavior. Updated `usage()`, `AGENTS.md`, `README.md`, `SKILLS.md`, and both skill documents in the same commit.

Ran `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-unit cargo test -p xtask`: `PASS m1-unit exit=0 head=553b0933708e seconds=2 DIRTY-TREE`. All 172 tests passed, including ten new parser and scope tests. This proves every command-table row, repeated and named-default deduplication, registry order, `all` with other valid arguments, unknown-argument rejection, and both scope-line forms.

Ran `cargo xtask verify nonsense; echo $?`: it printed `unknown argument: nonsense`, the updated usage line containing `verify [all | <port>...] [--boot-test]`, and `2`, with no verify stage. This proves the command-line rejection happens before any gate or build stage.

Ran `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check`: `PASS m1-check exit=0 head=553b0933708e seconds=50 DIRTY-TREE`. The log ends `==> check: all stages green` and `exit=0`. This proves the M1 code, tests, usage, and documentation pass the repository gate. No QEMU suite ran.

After the evidence-log edit, reran `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check-final cargo xtask check`: `PASS m1-check-final exit=0 head=553b0933708e seconds=50 DIRTY-TREE`.

Milestone commit: `7bd115459fee8427f6978a7cbe8e9046b2f53ed7`, pushed to the PR branch.

### M2 — verdict and guidance

Updated `verdict.sh` to print the first scope line immediately after a passing verdict when present. Added a fixture to `xtask/skill-smoke.sh` that pins it as the second output line. Added the port-addition table and scope reporting to `xtask-verify`, made V the default run plus table-required ports in the generic plan and execute-plan guidance, and updated the PR template to name ports ran and left to CI.

Ran `bash xtask/skill-smoke.sh`: it printed `==> skill-smoke: skill scripts behave on a fixture repository` and exited 0. This proves the verdict scope-line fixture and the existing skill smoke cases pass.

Ran `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check cargo xtask check`: `PASS m2-check exit=0 head=7bd115459fee seconds=43 DIRTY-TREE`. This proves the M2 scripts and guidance pass the repository gate, including skill smoke. No QEMU suite ran.

After the evidence-log edit, reran `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check-final cargo xtask check`: `PASS m2-check-final exit=0 head=7bd115459fee seconds=46 DIRTY-TREE`.

Milestone commit: `94a4c513f68b9ec8eac038c87a55932bb2f32209`, pushed to the PR branch.

## V — merge evidence

The first V attempt on `94a4c513f68b9ec8eac038c87a55932bb2f32209` was `INCOMPLETE`: rustc aborted after `No space left on device`, and the suite could not write its exit stamp. It is treated as not run.

The second attempt on `9361676c796b36ff4adda4afaeddf29d9e6e15ca` failed with exit 101 after 610 seconds when the root filesystem filled while building x86_64-mmu, after the x86_64 integration had passed. Generated caches in this worktree and debug build output in two clean, inactive worktrees were cleared before the final attempt.

Final verdict on `9361676c796b36ff4adda4afaeddf29d9e6e15ca`, with no `STALE-HEAD` or `DIRTY-TREE`:

PASS verify exit=0 head=9361676c796b seconds=1114
==> verify scope: ran gate, x86_64, x86_64-mmu; left to CI: x86_32, riscv64, riscv32, psx, boot-test
cmd: cargo xtask verify
log: /home/ghisi/.local/share/opencode/worktree/854b47/happy-nebula/target/suite-logs/verify.log

The log ends with that scope line and `exit=0`. This proves the gate and integration on x86_64 and x86_64-mmu. This and the next commit are docs-only; the verdict belongs to the head above.

## Review round — PR #271 review 6583699912

- Comment `5116865208`: removed the unsupported `claudeho` deviation from Decisions taken. The plan names `.claude/skills/qemu-integration-debugging/SKILL.md`; the matching PR-body claim was removed separately.
- Comment `5116865211`: the PR-body Semantics section now names `docs/decisions/verify-runs-the-x86-64-ports-by-default.md`, which commit `f16f150e` added.
- Comment `5116865216`: the PR-body Not verified section now states that CI runs the standalone boot test but not `cargo xtask verify --boot-test`. No code change was made because this plan's V explicitly excludes that path.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
V | cargo xtask verify aborted when the root filesystem filled; cleared generated tests-integration dep-info and the incremental cache | ENV-TRAP | one incomplete V run; 1.3 GiB free after cleanup
V | the second verify attempt filled the root filesystem again while building x86_64-mmu; cleared regenerated caches and debug build output in two clean inactive worktrees | ENV-TRAP | one failed V run; 7.7 GiB free before the passing rerun
V | plan-status did not recognize the inline PASS verdict; added the exact verdict block at line start | ENV-TRAP | one docs-only follow-up commit
review round | review-fixes-check cargo xtask check failed in rxfat host_images after the root filesystem filled; cleared generated debug artifacts | ENV-TRAP | one failed gate; 3.6 GiB free before rerun
