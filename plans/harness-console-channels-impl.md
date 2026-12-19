# Test console channels — implementation evidence log

Parent document: `plans/harness-console-channels.md`. Base: `main@d68d2c3`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.

## Milestones

### M0 — pin the behaviour

No production code changes; this entry records the three M0 results.

**1. Unit baseline (Today item 6).** `cargo test -p tests-integration --lib -- --test-threads=1`
on the base head `0bb8df5`: **68 passed, 0 failed** (finished in 0.26s), matching the plan's
baseline. Proves the lib target builds and passes with no QEMU and no `ROSX_KERNEL_ELF`, which
is what M1 pins into the gate.

**2. Monitor one-client claim (Today item 5) — settled.** Experiment 2026-12-19 on QEMU
(system default on this host), against a live `QemuSession::spawn()` on x86_64 with the base
kernel; a throwaway driver in `/tmp/opencode/monitor-experiment` (a path-dependency on
`tests-integration`, no repo file changed) ran, with the session's first monitor client
connected, this sequence:

- First client: `Monitor::connect` ok; `info status` served (`VM status: running`).
- Second client while the first is connected: the `connect()` **syscall blocks and does not
  return** (still blocked after 20 s; `Monitor::connect`'s 15 s retry cap is never reached
  because the cap is only checked between attempts and the blocking syscall never returns).
  The connection is **not refused** — it sits in the server backlog unserved.
- First client after the second attempt: still served (`info status` ok).
- A third client after the first disconnects: connect resolves in 464 µs and is served.

**Consequence for M2 (which assumed one client):** the claim holds, and the failure mode is
worse than assumed — a second client hangs rather than erroring, so no retry cap inside
`Monitor::connect` can rescue a two-owner design. `QemuControl` as the single owner of the
monitor connection is **required**, and a stray second connect would hang the test process,
not fail it. `QemuControl` must therefore also make a second connection unrepresentable in
the type system (the injector borrows, never connects).

**3. Integration baseline (oracle for M2/M3) — both arches green on the base head.**

- x86_64: `bash .claude/skills/xtask-verify/scripts/suite.sh m0-x86_64 cargo xtask test` →
  **PASS exit=0 head=0bb8df5 217 s** (log `target/suite-logs/m0-x86_64.log`). The log shows all
  43 test targets ran (38 test files plus the unit-test binaries): 2292 passed, 0 failed.
- x86_32: `ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh m0-x86_32 cargo xtask test` →
  **PASS exit=0 head=0bb8df5 242 s** (log `target/suite-logs/m0-x86_32.log`). The log shows the
  x86_32 build chain (stage2-32, `build x86_32 kernel`) and all 43 targets: 2292 passed, 0 failed.
- Both verdicts carry `DIRTY-TREE` because this impl log was being edited while they ran; the
  tree delta is confined to `plans/`, and no code path changed on the base head, so both runs are
  valid baselines for M2/M3. (They are characterisation evidence, not merge evidence; V runs on
  the final head.)

M0 gate: the three results above are recorded with their commands and outcomes; the only file
changed is this impl log (`plans/`). No production code changed.

### M1 — Put the crate's own unit tests in the gate

**Edit.** `xtask/src/main.rs`, `check_command`: one new stage after the unit-test stage —
`cargo test -p tests-integration --lib -- --test-threads=1`, no `ROSX_ARCH` set (exactly the
environment the M0 baseline pinned; the lib target needs no QEMU and no `ROSX_KERNEL_ELF`).
`verify` is untouched: its `run_tests(spec, false)` runs the whole workspace, which already
includes this crate's lib tests, so the new stage would only duplicate work there.

**Gate.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check`
→ **PASS exit=0 head=4014d83 17 s** (DIRTY-TREE: the stage edit itself); log
`target/suite-logs/m1-check.log` shows `==> check stage: tests-integration unit tests` and
**68 passed, 0 failed** — the M0-pinned baseline, unchanged after the stage landed.

**Deliberate-failure proof.** Broke one assertion in `tests-integration/src/sendkey.rs`
(`token_for('\n')` expected `"RET"`), ran `cargo xtask check`: **exit 101**, the log names the
stage (`==> check stage: tests-integration unit tests`, `failed: run the integration crate's own
unit tests (no QEMU needed)`) and the failing test with the assertion diff. Reverted;
`git diff` shows only the xtask edit.

**Risk 6 measured.** The stage adds ~2 s to a warm `cargo xtask check` (15 s → 17 s); the lib
test binary is already built by the preceding workspace stage on a warm target.

Commit: see the SHA recorded below in the M2 entry (the impl log carries it in the next commit).

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | plan-status.sh reported NEXT: M2 and showed commits for M0/M1/M4, but those commits only authored the plan docs and the impl log's milestone sections were empty template placeholders the script counted as entries; the executor had to verify by hand | ENV-TRAP | medium
