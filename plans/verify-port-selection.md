# Verify port selection — `verify` runs both x86_64 ports by default

> **Status:** planned (2027-01-01). Written against `main@784b367`. Nothing in this plan is built yet.
> **Origin:** `cargo xtask verify` grew from two ports to six and now takes too long for the development loop. Recorded runs went from 440 s to 660 s with two or three ports to 1796 s to 2654 s with six (`plans/tcpd-impl.md`, `plans/user-task-entry-impl.md`, `plans/tcp-event-loop-server-impl.md`).
> **Evidence base:** `xtask/src/main.rs`, `xtask/src/arch.rs`, `xtask/src/boot_test.rs`, `arch/runner-registry/src/lib.rs`, `.github/workflows/ci.yml`, `.claude/skills/xtask-verify/`, CI run 53056475577.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first.

## Goal

A. `cargo xtask verify` runs the gate plus integration on `x86_64` and `x86_64-mmu`.

B. The caller adds ports or the boot test on demand, and `verify all` runs everything that `verify` runs today.

C. The verdict names what ran and what was left to CI, and CI is the final gate.

No change to the ABI, `system/`, `protocol/*`, `kernel/`, `unsafe` counts or the 486 floor. No change to `.github/workflows/ci.yml`.

## Today

- `verify_command` (`xtask/src/main.rs`) runs `gate_stages()`, then for every entry of `arch::all_specs()` it builds the port and calls `run_tests(spec, false)`, then `boot_test::run_boot_test()`. It refuses any argument (`require_no_extras`) and a set `ROSX_KERNEL_ELF`.
- `all_specs()` follows `runner_registry::all()`: `x86_64`, `x86_64-mmu`, `x86_32`, `riscv64`, `riscv32`, `psx`.
- `run_tests` runs `cargo test --workspace`, so the host unit tests run again for each port.
- The boot test skips a real-kernel checkpoint when its boot disk is absent or stale (`built_boot_disk`), prints `SKIP` and still exits 0. Those checkpoints need the `x86_32` and `x86_64` disks. The gate builds the `x86_32` apps and kernel, not its boot disk.
- CI runs the gate (`Unit Tests`), one integration job for each of the six ports and the boot test (`Custom BIOS Bootloader`). It runs on pushes to `main` and on pull requests to `main`. It does not call `cargo xtask verify`.
- `main` has no branch protection and no required check (`gh api repos/rghisi/rosx/branches/main`, 2027-01-01).
- Integration suite time in CI run 53056475577: `x86_64` 489 s, `x86_64-mmu` 464 s, `x86_32` 459 s, `riscv64` 37 s, `riscv32` 38 s, `psx` 884 s. The default set is 953 s of 2371 s.
- `README.md`, `AGENTS.md` and the `xtask-verify` and `qemu-integration-debugging` skills say that `verify` covers both arches.

## Design

### Command

```
cargo xtask verify [all | <port>...] [--boot-test]
```

| Arguments | Ports after the gate | Boot test |
|---|---|---|
| none | `x86_64`, `x86_64-mmu` | no |
| `<port>...` | the two defaults plus the named ports | no |
| `--boot-test` | as the ports say | yes |
| `all` | every registered port | yes |

- Named ports add to the defaults. A caller cannot drop a default port. `ROSX_ARCH=<port> cargo xtask test` stays the way to run one port alone.
- Ports run in registry order, each once. `all` with other arguments means `all`.
- An unknown argument exits 2 with the usage line before any stage runs.
- A pure function parses the arguments into a selection (ports and a boot test flag). `verify_command` only executes the selection. The parser has unit tests; `all` comes from `all_specs()`, so a new port joins it with no edit.

### Boot test in `verify`

When the selection has the boot test, `verify` first builds the boot disk of `x86_32` and `x86_64`, whether or not those ports are selected, and fails if the boot test skips a checkpoint. `run_boot_test` returns its skipped count. `cargo xtask boot-test` and `cargo xtask test` keep today's behaviour.

### Verdict

`verify` prints one line after the last stage, also the source of truth for a partial run:

```
==> verify scope: ran gate, x86_64, x86_64-mmu; left to CI: x86_32, riscv64, riscv32, psx, boot-test
```

`verdict.sh` prints that line under its `PASS` line when the log has it. `xtask/skill-smoke.sh` pins this.

### When to add a port

This table goes into the `xtask-verify` skill. The agent can add more ports than the table asks for.

| Change touches | Add |
|---|---|
| `arch/x86/x86_32/`, the 486 rules, or code that depends on pointer width | `x86_32` |
| `arch/riscv/` | `riscv64 riscv32` |
| `arch/mips/`, the disc packing or the ISO9660 engine | `psx` |
| The bootloader or the boot disk layout | `x86_32 --boot-test` |
| A test or the harness | each port that runs it in a different way |

## Milestones

### M0 — pin the behaviour

Add a unit test in `xtask` that pins the port names and order of `arch::all_specs()`. It passes on the unchanged code.

Gate: `cargo test -p xtask` passes; `cargo xtask check` passes.

### M1 — port selection and boot test option

- `xtask/src/main.rs`: add the parser and the selection, use them in `verify_command`, build the two boot disks before the boot test, print the scope line, update `usage()`.
- `xtask/src/boot_test.rs`: return the skipped count from `run_boot_test`.
- Unit tests: one for each row of the command table, plus a repeated port, a named default port and an unknown argument.
- In the same commit, correct each statement that `verify` covers both arches: `AGENTS.md`, `README.md`, `SKILLS.md`, `.claude/skills/xtask-verify/SKILL.md`, `.claude/skills/qemu-integration-debugging/SKILL.md`. State that CI is the final gate.

Gate: `cargo test -p xtask` passes; `cargo xtask verify nonsense; echo $?` prints the usage and `2`; `cargo xtask check` passes.

### M2 — verdict and guidance

- `.claude/skills/xtask-verify/scripts/verdict.sh`: print the scope line. `xtask/skill-smoke.sh`: expect it.
- `.claude/skills/xtask-verify/SKILL.md`: add the table above.
- `.claude/skills/execute-plan/SKILL.md`, `.claude/skills/new-plan-step/references/plan-template.md`: V is the default `verify` run plus the ports the table asks for.
- `.github/pull_request_template.md`: `Verification` names the ports that ran and those left to CI.

Gate: `bash xtask/skill-smoke.sh` passes; `cargo xtask check` passes.

### V — merge evidence

One `cargo xtask verify` run with no arguments, through the `xtask-verify` skill, on the final head. By the maintainer's decision, V does not run `all`, a named port or `--boot-test`; record them as not verified in the PR. The host needs `qemu-system-x86_64` and `mtools`.

## Out of scope

- Running ports in parallel: `docs/todo/verify-run-ports-in-parallel.md`.
- Making the slow integration tests faster: `docs/todo/speed-up-the-slowest-integration-tests.md`.
- Resuming `verify` after a failure: `docs/todo/verify-resume-after-a-failure.md`.
- Running the host unit tests once: `docs/todo/verify-repeats-host-unit-tests.md`.
- Branch protection on `main` is a repository setting for the maintainer: `docs/todo/require-ci-checks-on-main.md`. Until it is on, CI is the final gate by convention only. Require the test, build and bootloader jobs, not `Create Release`.
