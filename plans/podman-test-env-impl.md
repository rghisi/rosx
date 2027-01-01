# Podman test environment — implementation evidence log

Parent document: `plans/podman-test-env.md`. Base: `main@2134318`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Plan amendment `d3cb22cb` (2027-01-01): replaced the proposed slot locks and `--cpus` cap with a labelled running-container limit. The default is CPUs minus 1 (3 on this 4-core host), with `--limit` or `ROSX_TEST_CONTAINERS` as overrides; a short shared `flock` protects only the count/check/start sequence. `suite.sh` must detect the wrapper and skip its quiet-host wait itself. M2 now requires three concurrent worktree verifies, a fourth run to wait, and the `xtask/skill-smoke.sh` pin. No slot, `--slots`, or `--cpus` implementation has been added; the scratch M0 runner has none of them.
- Maintainer-approved concurrency revision: M0 containers A and B shared `rosx-m0-cargo-registry` and A failed while both unpacked `libc v0.2.189` (`.cargo-ok`, `File exists`). The wrapper design now gives every container separate run-owned Cargo registry and Git cache volumes and removes them on exit. This prioritizes concurrent suites over a shared writable cache; the scratch M0 runner uses the same per-run cache choice.
- Maintainer-approved PSX clarification: the first scratch PSX run injected `ROSX_QEMU_ACCEL=tcg` and the harness rejected it as a QEMU-only knob. TCG is now specified only for QEMU ports; PSX leaves both QEMU knobs unset. The scratch runner was corrected before the PSX2 retry.

## Milestones

### M0 — pin the behaviour

Edits, then the gate: the exact command, the result and what it proves.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
