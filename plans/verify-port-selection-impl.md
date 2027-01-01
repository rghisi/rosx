# Verify port selection — implementation evidence log

Parent document: `plans/verify-port-selection.md`. Base: `main@784b367`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 kept document claims as contracts: it changed only a `#[cfg(test)]` characterization test and this evidence log, with no production behavior, ABI or wire format, `unsafe` count, or 486 floor change.
- The runner registry remains the source of port order. The new test pins the current six names and their sequence explicitly.
- No boot-media, ROM, accounting, or architecture behavior changed in M0. There is no create/release loop or new measurement; this log records the host gate, not a QEMU result.
- M1 interprets the plan's nonexistent `.claudeho-integration-debugging/SKILL.md` path as `.claude/skills/qemu-integration-debugging/SKILL.md`, which contains the stale claim.
- `all` still rejects an unknown token. With otherwise valid arguments it selects every port and the boot test. The scope line names `boot-test` as ran only when selected and uses `none` for an empty remainder.
- When the boot test is requested, missing x86_32 or x86_64 artifacts are built after the gate and before selected-port integrations. Selected ports keep their existing build path, so a boot disk is not built twice. Boot-media layout and ROM contents are unchanged; usage and documentation consumers are updated in the same commit.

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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
