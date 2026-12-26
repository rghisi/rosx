# The x86_64-mmu port — implementation evidence log

Parent document: `plans/x86-64-mmu-port.md`. Base: `main@2f3b246`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M1 dependency arrows: `x86_64-generic` depends only on `kernel`, `system` and the third-party crates the port already used (`pic8259` 0.11, `spin` 0.10.0, `x86_64` 0.15 — the same versions as `arch/x86/x86_64/Cargo.toml`, so no new third-party dependency); the port depends on the shared crate. `xtask/arch-rules.txt` carries both arrows and `check-arch` keeps them down.
- M1 crate content: the shared crate holds only code that stays the same when user mode arrives (plan Design); CPU setup, interrupt table setup, syscall entry, context switch and first task entry stay per port because R3 changes them — a future move of `cpu.rs`/`interrupts.rs` needs the plan. The framebuffer and fonts stay in `x86_64` (plan: they have no caller).
- M1 comments ratchet: the moved files drop their baseline entries; the two `// SAFETY:` lines in `elf_arch.rs` become a `///` doc comment on `apply_relocation` linking the new `docs/rationale/elf64-relative-relocation.md` — the only comment form `check-style` allows on an item containing `unsafe`.
- M1 unsafe ratchet: `unsafe arch/x86/x86_64-generic 19` is moved code only — 17 tokens from the three files plus the 2 from the boot-info readers that left `main.rs`; the port drops 36 → 17; the total is preserved (36 = 17 + 19), no unsafe is new. The raise carries `docs/decisions/gate-baseline-unsafe-raised-2026-12-26.md`.
- M1 boot-info readers: `boot_info_memory` takes `kernel_end` as a parameter (plan: "kernel_phys_end is passed in"); the `kernel_phys_end` linker symbol stays in the port's `main.rs`, which passes `core::ptr::addr_of!(kernel_phys_end)`.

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

### M1 — `x86_64-generic`

M0 landed as `9a29ef7e`. M1 moves `apic.rs`, `interrupt_controller.rs`, `elf_arch.rs` and the two boot-info readers into the new lib crate `arch/x86/x86_64-generic` (package `x86_64-generic`); the port switches to `x86_64_generic::` paths, `boot_info_memory` takes `kernel_end` as a parameter, and the workspace member, both dependency arrows, the `AGENTS.md` sentence and the design-review subsystem-map line land with the move. The three moved files import nothing from the port (verified before the move), so the move needs no code change beyond the paths.

**Gate**, both through the `xtask-verify` suite script, verdicts read from `target/suite-logs/`:

- `cargo xtask check`: PASS, exit 0, head `9a29ef7eb130`, 30 s, log `target/suite-logs/m1-check.log`. DIRTY-TREE as expected: the tree carries the uncommitted M1 change; the pre-commit hook re-runs the gate on the staged content at commit.
- `cargo xtask test`: PASS, exit 0, head `9a29ef7eb130`, 364 s, log `target/suite-logs/m1-test.log`; 2832 passed, 0 failed across 48 test binaries, the x86_64 QEMU integration suite included (`the_built_boot_disk_boots_to_the_disk_shell ... ok`, `shell_vfs_filesystem_roundtrip ... ok`). DIRTY-TREE for the same reason.

What it proves: the move is behaviour-preserving on x86_64 — the kernel still boots the real disk to the shell and the whole suite is green with the code served from the new crate.

**Kernel size against M0** — the release kernel the test run used, `target/rosx/release/rosx`, md5 `31888764b065ee9a7ca8d44aeac2f7ed`. Section attribution from `size -A`, with the M0 column beside it:

| | M0 bytes | M1 bytes | Δ |
|---|---|---|---|
| file | 1440976 | 1443008 | +2032 |
| `.text` | 264190 | 264398 | +208 |
| `.rodata` | 11022 | 11070 | +48 |
| `.data` | 8760 | 8760 | 0 |
| `.got` | 1528 | 1616 | +88 |
| `.bss` | 70344 | 70344 | 0 |
| `size -A` total | 355844 | 356188 | +344 |

Attribution: the workspace release profile is `opt-level = 2` with no LTO, so the moved items (`cpu_supports_local_apic`, `arm_periodic_tick`, the boot-info readers) went from inlinable same-crate code to out-of-line cross-crate calls; `.text` +208 and `.got` +88 are that call overhead plus the relocated rodata strings. `.data` and `.bss` are unchanged, as a pure move must leave them. The plan asks for the record, not for a size freeze; the delta is the expected cost of the crate boundary.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

M0 | quiet-host.sh's load check died on gawk (`awk: fatal: cannot use gawk builtin 'load' as variable name`), so the test suite proceeded at load 2.18 against the 2.0 busy threshold; the suite passed anyway | ENV-TRAP | 0 rounds
M0 | first commit attempt failed in the pre-commit hook: the new todo file lacked a final newline, and the suite's check-style survey had skipped it because an untracked file is invisible to `git ls-files` | ENV-TRAP | 1 round
M1 | check-style attributed the new crate's 17 unsafe tokens to '.' because the crate files were untracked (attribution scans git ls-files); git add fixed it and the rerun attributed correctly | ENV-TRAP | 1 round
