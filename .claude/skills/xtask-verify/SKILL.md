---
name: xtask-verify
description: Run cargo xtask check, test or verify and trust the verdict. Use before you run any long suite, when you cite a suite result as evidence, and when a QEMU integration case fails or flakes.
---

# xtask-verify

A suite verdict comes from files. It never comes from piped, truncated or notification output. A verdict belongs to the head it ran on.

## Choose the command

- `cargo xtask check` is the gate. Run it before every commit. It needs no quiet host.
- `cargo xtask test` runs the unit tests and the QEMU integration suites.
- `cargo xtask verify` is the merge evidence: the gate, full integration on both arches and the boot test.
- Run one of `test` or `verify` at a time. The QEMU suites share `target/` and contend with a suite that is already running.

## Procedure

1. For `test` or `verify`, run `bash .claude/skills/xtask-verify/scripts/quiet-host.sh`. It exits 1 and names the cause when a qemu or xtask process is live or the load is high. To wait for a quiet host inside the same background command, run `quiet-host.sh --wait 1800 && bash .claude/skills/xtask-verify/scripts/run-suite.sh ...`.
2. Run the suite through the wrapper: `bash .claude/skills/xtask-verify/scripts/run-suite.sh <name> cargo xtask verify`. The wrapper writes the start stamp, the head SHA, the log, the `exit=` line and the end stamp under `target/suite-logs/`. If your harness times out foreground calls, start the wrapper in the background. The suite keeps running.
3. Read the verdict: `bash .claude/skills/xtask-verify/scripts/verdict.sh <name>`.
   - `PASS` or `FAIL` carries the exit code, the head and the elapsed seconds.
   - `INCOMPLETE` or `NEVER-RAN` means the suite did not finish. Treat it as not run. A truncated tail looks like a pass.
   - `STALE-HEAD` means HEAD moved after the run. `DIRTY-TREE` means the tree had uncommitted changes. Neither one is merge evidence.
4. Record the name, the head SHA, the exit code and the elapsed seconds in the plan's impl file and in the PR description.

## Rules

- Do not cite a verdict across a gate change. A commit that touches `xtask/` or the kernel invalidates an earlier `verify` run, because `verify` runs the gate itself.
- Do not pipe a suite through `tail`, `head` or `grep` to get its verdict. Read the log file.
- Do not use `pgrep -f` in an inline command. It matches the checking command's own command line and never reports idle. `quiet-host.sh` uses `pgrep -x` for this reason.
- Do not skip, loosen or quarantine a gate to get green. Fix the cause.

## When an integration case fails

1. The first session boot after a kernel rebuild can run several times slower than the steady state. A slow boot can overrun the harness window and fail with `RESET FAILURE ... never ended at a prompt`.
2. Run the failed suite once more against the same prebuilt kernel: `ROSX_KERNEL_ELF=<absolute path> cargo test -p tests-integration --test <suite> -- --test-threads=1`. Add `ROSX_ARCH=x86_32` for the 32-bit port. Run it through `run-suite.sh`.
3. Only a second failure is real. Do not rerun a whole `verify` for a first slow boot.
4. Known load-sensitive rows are in `plans/integration-flakiness-assessment-2026-11-20.md`. They fail only under contention.
5. By-hand QEMU boots need `-monitor none -serial none -parallel none`. The default monitor swallows the debug stream, and a healthy boot then looks like a hang. See `docs/architecture/boot-media-and-harness.md`.
