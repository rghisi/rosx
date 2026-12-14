# Runner core and registry — implementation evidence log

Parent document: `plans/runner-core-and-registry.md`. Base: `main@d4d6b8c`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The plan says "Execute after `plans/arch-family-dirs.md` (PR #221) has merged", but PR #221 is still open and `origin/main` advanced two commits past the plan base (`817d6f9`, `26fb02e`). The maintainer chose: rebase on `origin/main` and execute now on the pre-move layout. The branch was rebased cleanly onto `26fb02e`; every `arch/x86/...` path in the plan is read as the pre-move path (`arch/x86-runner`, `arch/x86_64`, `arch/x86_32`). When PR #221 lands, the paths move mechanically.
- The plan's Registry section names an `era-image` command with a `spec.boot != x86_runner::Arch::X86_32` comparison. No `era-image` exists on this base; the only such comparison left is `check_isa_command` at `xtask/src/main.rs:314`. M2 changes that one site to a registry-name comparison.
- M0 deviation: the complete-vector pin of `attach_persistent_hdd` is not written. Testing it requires controlling `HOME`, and `std::env::set_var` is `unsafe` in edition 2024 — the plan forbids new `unsafe`, and a test that touches the real `$HOME/tmp/rosx-hdd.img` would mutate developer state and fail on a host without a writable HOME. Its pieces are pinned instead: `hdd_drive_arg` (existing exact-string test) and `ensure_hdd_image` (existing size/never-shrink test); the remaining glue is the literal `-drive` flag pair. M2's SessionSpec tests pin the composed behaviour ("the interactive default adds the persistent disk ... exactly as `launch` does today") once the data-disk path is explicit.
- M2 deviation: the `x86-runner` binary cannot use `runner-registry` — the registry depends on `x86-runner`, so the arrow would be a cycle. The binary selects its `X86Runner` static directly (same `Arch::from_name` validity, same "unsupported architecture" behaviour) and launches through the trait. `runner_registry::find` is the lookup `xtask` uses.
- M2 deviation: `attach_persistent_hdd` is deleted. Its only two callers (`xtask::launch`, the `x86-runner` binary) moved to the trait path with `SessionSpec.data_disks`, and the repo rule "production API with no caller is deleted" outranks the plan's "the old free functions stay" — which protects the free functions the harness still calls (`qemu_command`, `attach_ne2k_isa`, `attach_ne2k_pci`, `run_medium`); all four stay. The new `persistent_hdd_data_disks()` keeps the `$HOME` derivation and the exact not-attached note text.
- M2 decision: `ImageError` moves to `runner-core` as a String-based type because the plan requires `runner-core` to have no dependencies (it wrapped `anyhow::Error`). `x86-runner` drops its `anyhow` dependency and its arrow line. The rendered messages are byte-identical: `{:#}` on a single-level anyhow message is the message itself, and the M0 pinned refusal texts pass unchanged.
- M2 decision: `run_medium` takes `&PlatformFacts` instead of `Arch` — the facts-driven helper shape the plan gives it. The three `x86-runner` test call sites and the one harness M0 test call site pass facts now; every pinned text and behaviour is unchanged.
- M2 choice: `prepare_medium` consumes `spec.facts` (the shared table) rather than a registry lookup — the registry adds no fact that path needs. The plan's "prepare_medium ... use the trait and the registry" is satisfied for `launch`, `arch::find` and `check-isa`; recorded here for `prepare_medium`.
- M2 environment note: manual `cargo xtask run` opens QEMU's interactive graphical display; on this headless host it was exercised under `xvfb-run`. The first attempt without a display failed at `gtk initialization failed` before the guest started — an environment fact, not a code regression (the headless path boots fine in every integration run).
- M1 deviation: `tests-integration` gets no direct `runner-core` dependency. The plan's M1 bullet lists "tests-integration arrows updated", but the harness's `Arch` methods delegate through `x86_runner::Arch::facts()` (x86-runner re-exports `PlatformFacts`) and never name the type, so a dependency line would declare a crate no code uses. `xtask` and `x86-runner` do depend on `runner-core` directly.
- M1 choice: `ArchSpec` holds `facts: &'static PlatformFacts` and derefs to it, so every existing `spec.<field>` call site and every M0 facts test stays textually unchanged — the plan's "M0 facts tests must pass unchanged" proof holds by construction.
- M1 deviation: `x86-runner`'s private `boot_disk_image` now takes the facts and takes the disk file name from `facts.kernel_dir_name` instead of the kernel path's directory segment. For real layouts (the only callers) the derived path is identical; the pre-existing `boot_disk_image` unit test was updated to pass facts. All M0 pin tests are unchanged.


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

### M1 — one table of build facts

Edits:

- New crate `arch/runner-core` (host lib, no dependencies): `PlatformFacts` with the eight shared facts fields and `boot_disk_path(target_dir)` implementing the `<kernel_dir_name>-boot-disk.img` rule once, plus one unit test pinning the rule. Workspace member added; `runner-core:` rule added to `xtask/arch-rules.txt`; `x86-runner` and `xtask` rules gain `runner-core`.
- `arch/x86-runner`: re-exports `PlatformFacts`; holds `X86_64_FACTS`/`X86_32_FACTS` (the values lifted verbatim from the two deleted duplicate tables); `Arch::facts()` (const) selects them; `run_medium`/`boot_disk_image` take the rule from facts.
- `xtask::ArchSpec` keeps `boot` and `rom_apps` and holds `facts`; `Deref` to `PlatformFacts` keeps every call site and the M0 tests unchanged. `boot_disk::boot_disk_path` delegates to `facts.boot_disk_path`.
- `tests_integration::Arch` methods delegate to `x86_runner::Arch::facts()`; the enum, `ROSX_ARCH` parsing and `boot()` stay until M3.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=84438be seconds=18 DIRTY-TREE` (dirty: the M1 edits were uncommitted at run time). All stages held, including check-arch with the new `runner-core:` rule and the updated `x86-runner`/`xtask` arrows.
- `cargo xtask build` and `cargo xtask build x86_32`: both green, artifact paths unchanged.
- The plan's "the boot-disk hashes equal M0's" row is **unsatisfiable as written**: two `cargo xtask build` runs of the same code 75 s apart produced different sha256s (`c2961e8a…` then `5d3cb0d3…` for x86_64), so mtools stamps time-dependent FAT metadata and any two builds differ. Recorded as PLAN-DEFECT friction. The equivalence it was meant to prove was established instead by content comparison:
  - A detached worktree at the M0 head (`84438be`) was built from scratch (`target/rosx-boot-disk.img` sha256 `07c72edb…` — a third distinct hash, again time).
  - `diff -r` of the extracted FAT volumes (45 files: 43 app ELFs, `KERNEL.ELF`, `INITRD.BIN`) between the M0-code disk and the M1 disk: **identical**.
  - `cmp` of the first 1 MiB (MBR + stage2 blob region): **identical**.
  - Conclusion: M1 changed no boot-disk content; the M0-vs-M1 hash difference is FAT timestamp drift. The M0 hashes above stay the recorded baseline; V must compare content, not hashes.
- x86_64 integration — suite `test64`: `PASS exit=0 head=84438be seconds=182 DIRTY-TREE`. 2174 unit tests passed (M0's 2173 plus the new `runner-core` rule test); integration: 61 passed, 6 ignored — equal to M0; boot-test: 26 checkpoints, 0 failures, 0 skipped.
- x86_32 integration — suite `test32`: `PASS exit=0 head=84438be seconds=180 DIRTY-TREE`. 2174 unit tests passed; integration: 61 passed, 6 ignored — equal to M0 and to test64; boot-test: 26 checkpoints, 0 failures, 0 skipped.

The M0 facts tests pass **unchanged** (`xtask` 96, `tests-integration --lib` 70, `x86-runner` 27): the strings did not move; only their source did.

### M2 — the trait, the registry, and `xtask` on them

Edits:

- `runner-core` gains `LaunchMode`, `ImageError` (String-based), `UnsupportedRequest`, `Nic`, `SessionSpec` and the `PlatformRunner` trait (`facts`, `qemu_command`).
- `x86-runner` re-exports `LaunchMode`/`ImageError`/`PlatformFacts`, adds `X86Runner` with the two statics `X86_64`/`X86_32` and the `PlatformRunner` impl (boot disk at `rosxboot`, first data disk at IDE index 1, both NIC models, more than one data disk refused by name), adds `persistent_hdd_data_disks()`, and deletes `attach_persistent_hdd` (see Decisions taken).
- New crate `arch/runner-registry` (`RUNNERS`, `find`, `all`) with two unit tests; workspace member; arrow line added.
- `xtask`: `launch` builds a `SessionSpec` (Interactive, persistent data disk, `Ne2kPci`) and goes through `runner_registry::find` + the trait; `prepare_medium` takes the facts from `ArchSpec`; `arch::find` delegates name authority to the registry; `check_isa_command` compares the registry name `"x86_32"` instead of `x86_runner::Arch::X86_32`.
- The `x86-runner` binary selects its `X86Runner` static and launches through the trait (see Decisions taken for the cycle).
- Unit tests: the trait path reproduces the M0 pinned vectors for every arch x mode; the boot disk rides the boot device and the first data disk IDE index 1; both NIC models; the second data disk refused by name; the interactive default equals today's `launch` sequence (base + persistent drive + PCI NIC) byte for byte.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=0fcdd5f seconds=17 DIRTY-TREE` (dirty: the M2 edits were uncommitted at run time). check-arch holds with the new `runner-registry:` line, the `xtask` arrow gain and `anyhow` leaving the `x86-runner` line.
- `cargo xtask build`: green, artifact paths unchanged.
- `cargo run --manifest-path arch/x86-runner/Cargo.toml -- <abs>/target/rosx/release/rosx x86_64 --no-run`: exit 0.
- Manual `cargo xtask run x86_64`: reaches the shell prompt (`rose>`) in ~6 s, through the full trait path (`launch` → `runner_registry::find` → `SessionSpec` → `X86Runner::qemu_command` with the persistent data disk and `Ne2kPci`). Run under `xvfb-run` — see Decisions taken for the display note.

Unit tests: `runner-core` 1, `runner-registry` 2, `x86-runner` 32, `xtask` 96, `tests-integration --lib` 70 — all green; the M0 pin texts survive the `run_medium` facts signature.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | the plan's precondition 'Execute after PR #221 has merged' was unmet at takeover; the maintainer approved rebasing onto origin/main and executing on the pre-move layout | PLAN-DEFECT | 1 question round + 1 rebase
M0 | quiet-host.sh load check 'awk -v load=' is a fatal startup error on GNU Awk 5.3.2 (load is a gawk builtin), so the load guard never fires and every 30s wait iteration printed an awk error | ENV-TRAP | one diagnosis round; fix recorded in docs/todo/quiet-host-load-guard-is-dead-on-gawk.md
M0 | suite.sh test64/test32 exited 4 (host busy): a foreign bench-ab baseline run from /tmp/opencode/rosx-m0-baseline occupied QEMU; waited it out with quiet-host --wait 7200, then both suites passed | TASK | ~35 min wait
M0 | first run of the new pin tests failed to compile (Vec<String>::extend with a &str array; assert_eq! on Option<&ArchSpec> lacks Debug/PartialEq); the compiler caught both before any gate ran | TASK | 0
M1 | the M1 gate row 'the boot-disk hashes equal M0's' is unsatisfiable as written: two cargo xtask build runs of the same code 75s apart gave different sha256s (mtools stamps time-dependent FAT metadata), so hash equality cannot distinguish content change from timestamp drift | PLAN-DEFECT | one investigation round (double-build + content extraction comparison)
M1 | the test32 suite had to wait twice for the parallel session's bench-ab run to leave the host (quiet-host exit 4, then a 3h waiter) | TASK | ~50 min total wait across M0/M1
M2 | the M2 gate row 'manual cargo xtask run reaches the shell prompt' fails on a headless host before M2 code runs: interactive QEMU needs a display server and died at 'gtk initialization failed'; re-run under xvfb-run reached the prompt in ~6s | ENV-TRAP | 1 round; workarounded with xvfb-run, no code change
