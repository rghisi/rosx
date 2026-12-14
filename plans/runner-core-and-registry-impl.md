# Runner core and registry — implementation evidence log

Parent document: `plans/runner-core-and-registry.md`. Base: `main@d4d6b8c`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The plan says "Execute after `plans/arch-family-dirs.md` (PR #221) has merged", but PR #221 is still open and `origin/main` advanced two commits past the plan base (`817d6f9`, `26fb02e`). The maintainer chose: rebase on `origin/main` and execute now on the pre-move layout. The branch was rebased cleanly onto `26fb02e`; every `arch/x86/...` path in the plan is read as the pre-move path (`arch/x86-runner`, `arch/x86_64`, `arch/x86_32`). When PR #221 lands, the paths move mechanically.
- The plan's Registry section names an `era-image` command with a `spec.boot != x86_runner::Arch::X86_32` comparison. No `era-image` exists on this base; the only such comparison left is `check_isa_command` at `xtask/src/main.rs:314`. M2 changes that one site to a registry-name comparison.
- M0 deviation: the complete-vector pin of `attach_persistent_hdd` is not written. Testing it requires controlling `HOME`, and `std::env::set_var` is `unsafe` in edition 2024 — the plan forbids new `unsafe`, and a test that touches the real `$HOME/tmp/rosx-hdd.img` would mutate developer state and fail on a host without a writable HOME. Its pieces are pinned instead: `hdd_drive_arg` (existing exact-string test) and `ensure_hdd_image` (existing size/never-shrink test); the remaining glue is the literal `-drive` flag pair. M2's SessionSpec tests pin the composed behaviour ("the interactive default adds the persistent disk ... exactly as `launch` does today") once the data-disk path is explicit.

## Milestones

### M0 — pin the behaviour

Base after rebase: `26fb02e` (plan written against `d4d6b8c`; PR #221 not merged, pre-move layout — see Decisions taken).

Re-grep of the plan's claims on this base (claim 12):

- `grep -c 'x86_runner::'`: `xtask/src/arch.rs` 3, `xtask/src/boot_disk.rs` 1, `xtask/src/boot_image.rs` 7, `xtask/src/main.rs` 6; `tests-integration/src/arch.rs` 5, `tests-integration/src/fat_disk.rs` 3, `tests-integration/src/qemu.rs` 6. Total 31 — equal to the plan's claim 3 counts.
- Line-number drift: the `x86-runner` test module now spans `lib.rs:163-441` (plan said 235-335); the `QemuSession::spawn*` constructors span `qemu.rs:40-127` (plan said 40-122); `if=ide,index=1` strings still at `qemu.rs:92,108` and `lib.rs` `hdd_drive_arg`; the path rule still at `boot_disk.rs:24` and `lib.rs` `boot_disk_image`; `ArchSpec` still at `xtask/src/arch.rs:9`; `arch-rules.txt` arrows still at lines 59, 68, 69.

Environment (claim 11, settled): `command -v qemu-system-i386 qemu-system-x86_64 mdel mtools mformat` → all found (`/usr/bin/...`). QEMU and mtools are available on this host; the gate rows below that need them are run, not assumed.

Edits (tests only, production code untouched):

- `arch/x86-runner/src/lib.rs`: complete argument-vector pins of `qemu_command` for all four arch x mode combinations (program, `-drive`, `-device`, `-debugcon stdio -no-reboot`, the mode tail, `-cpu 486` for x86_32); complete-vector pins of `attach_ne2k_isa` and `attach_ne2k_pci`; the `run_medium` refusals upgraded from `contains` to exact-text asserts (missing-disk text for both arches, plus the cannot-derive text). `attach_persistent_hdd` deviation: see Decisions taken.
- `xtask/src/arch.rs`: `#[cfg(test)]` module pinning per-arch facts (`name`, `kernel_package`, `kernel_target_spec`, `user_target_spec`, `kernel_dir_name`, `kernel_binary`, `user_dir_name`, `boot`, the `kernel_elf` path), the boot-disk path rule (`boot_disk_path` = `target/<kernel_dir_name>-boot-disk.img`), and `find` semantics.
- `tests-integration/src/arch.rs`: per-arch facts pins (`kernel_manifest`, `kernel_target_spec`, `kernel_dir_name`, `kernel_binary`, `user_dir_name`, `name`); the `ROSX_ARCH` panic test upgraded to the full text `ROSX_ARCH is set to 'mips'; valid values are: x86_64, x86_32`; a new test that the harness table and `x86_runner::run_medium` agree on the boot-disk path for both arches.

Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=fd6c21f seconds=121 DIRTY-TREE` (dirty: the pin tests were uncommitted at run time). The log shows every stage ran: check-style, check-arch, check-skills, skill-smoke, check-isa (486-clean), and the workspace unit-test stage. The new tests pass on the unchanged code.

Baseline artifacts (`cargo xtask build` and `cargo xtask build x86_32`, both green):

- `target/rosx-boot-disk.img` sha256 `121320a472fce6cbc61686857cc53237fad227b7f40fb16416b94b59534f2cf1`
- `target/rosx-i486-boot-disk.img` sha256 `0e83a7357ed283e64561d18f0c22c0ceb7544265e56594446a526f5b2cbdbfde`

Per-arch integration baseline (`cargo xtask test`, through the `xtask-verify` suite script; the host had to wait out a foreign bench-ab baseline run before the suites could start — see Friction log):

- x86_64 — suite `test64`: `PASS exit=0 head=fd6c21f seconds=183 DIRTY-TREE`. 2173 unit tests passed; integration: 61 passed, 6 ignored; boot-test: 26 checkpoints, 0 failures, 0 skipped.
- x86_32 (`ROSX_ARCH=x86_32`) — suite `test32`: `PASS exit=0 head=fd6c21f seconds=182 DIRTY-TREE`. 2173 unit tests passed; integration: 61 passed, 6 ignored; boot-test: 26 checkpoints, 0 failures, 0 skipped.

DIRTY-TREE on both: the pin tests were uncommitted at run time, per the execute-plan order (gate before commit). The verdicts belong to head `fd6c21f` plus the working tree described above.

M0 settles claim 10 partially: the pinned vectors are the ones `qemu_command` builds today; M2/M3 compare the trait path against them byte for byte. Claims 11 and 12 are settled above. The M0 gate is green and the baseline is recorded.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | the plan's precondition 'Execute after PR #221 has merged' was unmet at takeover; the maintainer approved rebasing onto origin/main and executing on the pre-move layout | PLAN-DEFECT | 1 question round + 1 rebase
M0 | quiet-host.sh load check 'awk -v load=' is a fatal startup error on GNU Awk 5.3.2 (load is a gawk builtin), so the load guard never fires and every 30s wait iteration printed an awk error | ENV-TRAP | one diagnosis round; fix recorded in docs/todo/quiet-host-load-guard-is-dead-on-gawk.md
M0 | suite.sh test64/test32 exited 4 (host busy): a foreign bench-ab baseline run from /tmp/opencode/rosx-m0-baseline occupied QEMU; waited it out with quiet-host --wait 7200, then both suites passed | TASK | ~35 min wait
M0 | first run of the new pin tests failed to compile (Vec<String>::extend with a &str array; assert_eq! on Option<&ArchSpec> lacks Debug/PartialEq); the compiler caught both before any gate ran | TASK | 0
