# The x86_64-mmu port — implementation evidence log

Parent document: `plans/x86-64-mmu-port.md`. Base: `main@2f3b246`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.

## Milestones

### M0 — pin the behaviour

No code edits: M0 characterises the base. Both gates ran on unchanged code at head `a29c76939b4f` (clean tree; the only delta over base `2f3b246` is the plan file itself).

**Unverified settled** — "that no other place chooses by port name": settled with the plan's command `grep -rn '"x86_64"' --include=*.rs xtask tests-integration arch` plus two sweeps for the names the first grep could not catch: `grep -rn '"x86_32"' ...` and `grep -rn 'X86_64\|X86_32' ...` over the same roots. The five places the plan names are confirmed. Every additional hit is triaged:

- Chooses by port name; the twin must follow it (all inside the scope M2 already lists): `Arch` and the facts statics in `arch/x86/x86-runner/src/lib.rs`, `Stage2Flavor::for_arch` (`xtask/src/boot_image.rs`), `chain_bins` (`tests-integration/src/fat_disk.rs`), `Console::for_arch` (`tests-integration/src/console/mod.rs`), the pinned free memory in `tests-integration/tests/rom_release.rs`, and the usage text in `xtask/src/main.rs` (M2 names it "usage text").
- Chooses by port name but stays as it is, by design: the default-arch accessors keep x86_64 as the default (`xtask/src/arch.rs` `x86_64()`, `integration_arch` and `split_arch` in `xtask/src/main.rs`, `DEFAULT_ARCH` in `tests-integration/src/arch.rs`); `check-isa` is x86_32-only (`xtask/src/main.rs` lines 348 and 490); `boot-test` pins the built x86_32/x86_64 disks (`xtask/src/boot_test.rs`, the twin is out of boot-test scope); the A/B judge hardcodes `ROSX_ARCH=x86_64` (`xtask/src/bench_ab.rs` line 532 — the bench TSC clock exists on x86_64 only, and the judge stays x86_64-only); `not_ported_to_x86_32()` (`tests-integration/src/arch.rs`) and the `disk_boot` legacy cases are x86_32-only; `bench_baseline.rs` gates the icount bench on x86_64; the `bench_history.rs` hits are test fixtures.
- Test pins M2 updates when it registers the twin: the name-list test in `arch/runner-registry/src/lib.rs` and the both-x86 test in `tests-integration/src/console/mod.rs` (the registry is in M2's scope).

The second half of the settle — running the suite on the twin — happens at M2, as the plan says.

**Gate**, both through the `xtask-verify` suite script, verdicts read from `target/suite-logs/`:

- `cargo xtask check`: PASS, exit 0, head `a29c76939b4f`, 141 s, log `target/suite-logs/check.log`.
- `cargo xtask test`: PASS, exit 0, head `a29c76939b4f`, 439 s, log `target/suite-logs/test.log`; unit tests and the x86_64 QEMU integration suite all green, 0 failed.

What it proves: the base is green on x86_64 before the twin work starts, so any later failure is attributable to the port work.

**Kernel size at the plan head** — the release kernel the test run built on the clean tree, `target/rosx/release/rosx`, md5 `07ae50e65ca4750c90b5b9d1e78cc377`. Section attribution from `size -A`:

| | bytes |
|---|---|
| file | 1440976 |
| `.text` | 264190 |
| `.rodata` | 11022 |
| `.data` | 8760 |
| `.got` | 1528 |
| `.bss` | 70344 |
| `size -A` total | 355844 |

M1 records the kernel size against this baseline. No milestone of this plan touches x86_32 code, so its size is not part of this record.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

M0 | quiet-host.sh's load check died on gawk (`awk: fatal: cannot use gawk builtin 'load' as variable name`), so the test suite proceeded at load 2.18 against the 2.0 busy threshold; the suite passed anyway | ENV-TRAP | 0 rounds
M0 | first commit attempt failed in the pre-commit hook: the new todo file lacked a final newline, and the suite's check-style survey had skipped it because an untracked file is invisible to `git ls-files` | ENV-TRAP | 1 round
