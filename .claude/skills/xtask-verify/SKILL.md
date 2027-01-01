---
name: xtask-verify
description: Run cargo xtask check, test or verify and trust the verdict. Use before you run any long suite, when you cite a suite result as evidence, and when a QEMU integration case fails or flakes.
---

# xtask-verify

A suite verdict comes from files. It never comes from piped, truncated or notification output. A verdict belongs to the head it ran on.

## Choose the command

- `cargo xtask check` is the gate. Run it before every commit. It needs no quiet host.
- `cargo xtask test` runs the unit tests and the QEMU integration suites.
- `cargo xtask verify` is the default merge evidence: the gate and full integration on x86_64 and x86_64-mmu, with no boot test. Named ports and `--boot-test` add work; `verify all` runs everything. CI is the final gate.
- Run one host `test` or `verify` at a time. The QEMU suites share `target/` and contend with a suite that is already running. Container runs use `run.sh`, whose labelled limit and per-run networks replace that host serialization.
- `verdict.sh` prints the scope line under a passing `verify` verdict when the log contains it.

## When to add a port

The agent can add more ports than the table asks for.

| Change touches | Add |
|---|---|
| `arch/x86/x86_32/`, the 486 rules, or code that depends on pointer width | `x86_32` |
| `arch/riscv/` | `riscv64 riscv32` |
| `arch/mips/`, the disc packing or the ISO9660 engine | `psx` |
| The bootloader or the boot disk layout | `x86_32 --boot-test` |
| A test or the harness | each port that runs it in a different way |

## Procedure

1. Run `bash .claude/skills/xtask-verify/scripts/suite.sh <name> cargo xtask verify`. For `test` or `verify` the script waits up to 1800 seconds for a quiet host (`--wait N` changes this), then runs the suite through `run-suite.sh` and prints the verdict. The exit code is the verdict: 0 PASS, 1 FAIL, 3 INCOMPLETE or NEVER-RAN, 4 the host stayed busy. Add `--no-quiet` for `cargo xtask check`, which needs no quiet host. If your harness times out foreground calls, start the script in the background. The suite keeps running.
   For a container run, use `bash .claude/skills/xtask-verify/scripts/suite.sh <name> bash xtask/container/run.sh cargo xtask verify`. `suite.sh` detects the wrapper and skips the quiet-host wait itself; the wrapper applies its container limit and isolates the run's target, caches and network.
2. The files under `target/suite-logs/` hold the start stamp, the head SHA, the log, the `exit=` line and the end stamp. Read the verdict again at any time: `bash .claude/skills/xtask-verify/scripts/verdict.sh <name>`.
3. Read the verdict line:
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
2. Run `bash .claude/skills/xtask-verify/scripts/rerun-failed.sh <name> --arch <x86_64|x86_64-mmu|x86_32>`. It reads the failed test target from the log, takes the kernel path from `by-hand-env.sh` and reruns that one target through `run-suite.sh`. When the log names more than one target, add `--suite <target>`. For a failed container suite, add `--container`: it still reads the host `target/suite-logs`, but uses the absolute kernel and boot files under `target-container` and invokes `xtask/container/run.sh` for the rerun.
3. Only a second failure is real. Do not rerun a whole `verify` for a first slow boot.
4. Known load-sensitive rows are in `plans/integration-flakiness-assessment-2026-11-20.md`. They fail only under contention.
5. For by-hand runs, the kernel path and the QEMU flags, load `qemu-integration-debugging`.
