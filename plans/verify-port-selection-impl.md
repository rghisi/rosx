# Verify port selection — implementation evidence log

Parent document: `plans/verify-port-selection.md`. Base: `main@784b367`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Document claims remain contracts. This milestone changes only a `#[cfg(test)]` characterization test and this evidence log; it changes no production behavior, ABI or wire format, `unsafe` count, or 486 floor.
- The runner registry remains the source of port order. The new test pins the current six names and their sequence explicitly.
- No boot-media, ROM, accounting, or architecture behavior changed. There is no create/release loop or new measurement; this log records the host gate, not a QEMU result.

## Milestones

### M0 — pin the behaviour

Added `arch::tests::all_specs_names_and_order_are_pinned` in `xtask/src/arch.rs`. It asserts `x86_64`, `x86_64-mmu`, `x86_32`, `riscv64`, `riscv32`, `psx` in that order. No production code changed.

Ran `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-unit cargo test -p xtask`: `PASS m0-unit exit=0 head=f16f150e04bd seconds=7 DIRTY-TREE`. The tree was dirty only because the milestone edits were uncommitted. All 162 tests passed, including the new test. This proves that the current registry produces the planned names and order and that the characterization test passes with unchanged production code.

Ran `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check`: `PASS m0-check exit=0 head=f16f150e04bd seconds=226 DIRTY-TREE`. This proves that the milestone edits pass the repository gate. No QEMU suite ran.

After the evidence-log edit, reran `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check-final cargo xtask check`: `PASS m0-check-final exit=0 head=f16f150e04bd seconds=51 DIRTY-TREE`.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
