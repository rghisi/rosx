# Test runtime — implementation evidence log

Parent document: `plans/test-runtime.md`. Base: `main@784b367`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

The plan PR #272 was merged before the work finished. The execution continues on branch `plan-test-runtime-2`.

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.

## Milestones

### M0 — pin the behaviour

Edits, then the gate: the exact command, the result and what it proves.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
