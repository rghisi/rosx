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
- M3 decision: the `xtask` `ArchSpec` statics become lazy registry-derived specs — `x86_64()`/`x86_32()` behind `OnceLock`, built by `from_registry` (panics when the name is not a registered runner); the `boot: x86_runner::Arch` field and `pub static ALL` are deleted. The M3 gate grep allows `x86_runner` only in the three residual builder files, and a `const`-initialized facts reference cannot come from anywhere but `x86-runner` itself; the design already directs `find`/`ALL` to delegate to the registry, so the specs now do. `find` keeps its semantics (its M1 test passes unchanged).
- M3 decision: `Stage2Flavor::for_arch` takes `&ArchSpec` and matches the registry name, with a panic arm for unknown names, inside `boot_image.rs` — the design's endorsed pattern for x86-specific comparisons ("compare the registry name"). The exhaustive enum match becomes a name match; the registry gates which names can arrive.
- M3 decision: the x86 free functions `qemu_command`, `attach_ne2k_isa`, `attach_ne2k_pci` become private, not deleted — the plan deletes them "once their last caller is gone", but `X86Runner::qemu_command`'s implementation and the M0 pinned-vector tests call them; what is gone is every caller outside the crate (harness and xtask). `run_medium` and `persistent_hdd_data_disks` stay `pub`: `xtask/src/boot_disk.rs` (an allowed residual file) wraps them for `main.rs`, and the `x86-runner` binary calls them too.
- M3 decision: `x86_runner::Arch` stays `pub` — its last caller is the `x86-runner` binary, which selects its runner by name through `Arch::from_name`, so the plan's deletion condition is not met. (The earlier note that `Stage2Flavor::for_arch` was the residual user is superseded: `for_arch` now takes `&ArchSpec`.)
- M3 decision: the harness spawn-failure panic names the pre-spawn `command.get_program()` instead of `Arch::current().boot().qemu_binary()`; the rendered text is unchanged and no test pins it.
- M3 decision: two M0 harness tests are deleted — `selection_maps_to_the_runner_boot_arch` and `the_unified_boot_disk_path_rule_agrees_with_the_runner` — because their subjects (the `boot()` back-reference, the harness-side path rule) are gone by design. Coverage is kept: the facts pins carry over into `the_registry_facts_are_pinned_per_arch`, and the path rule stays pinned in `runner-core` and `xtask`. `tests-integration --lib` goes 70 → 68.
- Review response (PR #222 second review, inline comment on `xtask/src/boot_disk.rs:26`): the comment names `prepare_medium` and `interactive_data_disks` as launch code, not builder residue — they call `x86_runner::run_medium` and `x86_runner::persistent_hdd_data_disks`, the trait has no boot-medium method, and the todo, the architecture paragraph and the PR body described `boot_disk.rs` only as builder residue. The instruction was to record the launch coupling in a `docs/todo/` file; done in `docs/todo/boot-disk-builder-is-x86-specific.md` (retitled to cover both), with the architecture paragraph and the PR body corrected to match. No trait method is added: the plan's residual-coupling section covers the builder only, and boot-medium resolution needs the RISC-V boot decision, which is the todo's trigger.
- Review response (PR #222 inline comment on `xtask/src/arch.rs:45`): the comment offered "build `find` from `runner_registry::all()`, or record the gap in `docs/todo/`". The registry option was taken, because goal B ("`xtask` and `tests-integration` select and launch through the core and the registry") and the design line "`xtask::arch::find`/`ALL` ... delegate to it" leave no todo worth filing. The per-family `X86_64_SPEC`/`X86_32_SPEC` `OnceLock`s are replaced by one `ALL_SPECS` built from `runner_registry::all()`; `find` iterates it, `x86_64()` (production default in `main.rs` ×3) is now `find("x86_64").expect(...)`, and the test-only `x86_32()` getter is deleted — its test call sites use a test-local `find("x86_32").expect(...)`. `verify_command` iterates `arch::all_specs()` instead of a hand-named `["x86_64", "x86_32"]` array, so a new family registered in `runner-registry` needs no xtask edit at all; at today's registry the iteration order and members are identical. A new pin `all_specs_covers_every_registered_runner` asserts `find` covers every registered runner. The plan's `ALL` constant was already deleted in M3; `all_specs()` is its registry-driven replacement with `find` and `verify_command` as callers.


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

### M3 — the harness builds sessions from a `SessionSpec`

Edits:

- `tests-integration/src/arch.rs`: rewritten as registry selection — `current() -> &'static dyn PlatformRunner` via `runner_registry::find` with the same `ROSX_ARCH` semantics (unset/empty → x86_64; unknown panics `ROSX_ARCH is set to '<v>'; valid values are: <registry names>`); `not_ported_to_x86_32` kept; the enum, its methods and the `boot()` back-reference are gone. Unit tests carried over per Decisions taken (70 → 68 lib tests). Callers of `current().facts()` need no trait import — a `&dyn PlatformRunner` receiver resolves the method without it (the same pattern M2's `xtask::launch` already used).
- `tests-integration/src/qemu.rs`: all eight public `QemuSession::spawn*` constructors keep their names and signatures and now build a `SessionSpec` (`LaunchMode::Headless`) through one private path — `boot_master(dir)` derives the stamped master, `headless_command(boot_disk, data_disks, nic)` calls `crate::arch::current().qemu_command(&session)`; the duplicated attach sequences and both `if=ide,index=1` strings are gone. The data disk rides `data_disks`, the NICs ride `Nic::Ne2kIsa { multicast }`/`Nic::Ne2kPci`; session-control knobs (accel, monitor, piped stdio) stay in `spawn_capturing` as the trait contract says.
- `tests-integration/src/kernel_build.rs`, `bench_history.rs`, `fat_disk.rs`: read `crate::arch::current().facts().<field>`; `chain_bins` and the missing-file panic texts match/read the facts name.
- `tests-integration/tests/disk_boot.rs`, `tests/rom_release.rs`: the x86_32 skip and the pinned free-KiB compare the registry name string (the design's endorsed pattern for x86-specific flows).
- `tests-integration/Cargo.toml` + `xtask/arch-rules.txt`: `runner-core` and `runner-registry` join the `tests-integration` arrows; `x86-runner` stays for the residual builder (`chain`).
- `arch/x86-runner/src/lib.rs`: `qemu_command`, `attach_ne2k_isa`, `attach_ne2k_pci` go private (see Decisions taken).
- `xtask/src/arch.rs`: the statics become `x86_64()`/`x86_32()` (`OnceLock`, registry-derived); the `boot` field and `ALL` are deleted; the facts pins keep every field assert and drop the two `boot` asserts.
- `xtask/src/main.rs`: `LaunchMode` comes from `runner_core`; `prepare_medium` and the interactive data disks go through the new `boot_disk::` wrappers; `Stage2Flavor::for_arch(arch)`/`(spec)`.
- `xtask/src/boot_disk.rs`: `prepare_medium` and `interactive_data_disks` wrappers — the residual `x86_runner` launch calls live here now.
- `xtask/src/boot_image.rs`: `Stage2Flavor::for_arch(&ArchSpec)` matches the registry name inside the residual file.

Gate:

- `git grep -n 'x86_runner' -- xtask tests-integration` prints exactly the allowed residual files: `xtask/src/boot_disk.rs` (chain, `run_medium`, `persistent_hdd_data_disks`), `xtask/src/boot_image.rs` (chain re-exports), `tests-integration/src/fat_disk.rs` (chain). `git grep -n 'if=ide' -- tests-integration` prints nothing.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=8febc64c2474 seconds=16 DIRTY-TREE` (dirty: the M3 edits were uncommitted at run time). Every stage ran: check-style, check-arch (the new `tests-integration` arrows hold), check-skills, skill-smoke, check-isa (486-clean), workspace unit tests.
- Unit tests: `tests-integration --lib` 68 (70 minus the two deleted tests), `xtask` 96, `x86-runner` 32, `runner-core` 1, `runner-registry` 2 — all green.
- x86_64 integration — suite `test64`: `PASS exit=0 head=8febc64c2474 seconds=182 DIRTY-TREE` (dirty: the M3 edits were uncommitted at run time). 2179 unit tests passed (M1's 2174 plus M2's 7 new runner-registry/x86-runner trait tests, minus the 2 deleted harness tests); integration: 61 passed, 6 ignored — equal to M0/M1; boot-test: 26 checkpoints, 0 failures, 0 skipped.
- x86_32 integration — suite `test32`: `PASS exit=0 head=8febc64c2474 seconds=180 DIRTY-TREE`. 2179 unit tests passed; integration: 61 passed, 6 ignored — equal to test64 and to the M0/M1 baselines; boot-test: 26 checkpoints, 0 failures, 0 skipped.

The harness now boots every session through `runner_registry` → `PlatformRunner::qemu_command`: the integration suites are the behavioural proof that the `SessionSpec` path reproduces the old hand-built QEMU vectors (the M0 pins) for both arches.

### M4 — docs and bookkeeping

Edits:

- `docs/architecture/boot-media-and-harness.md`: one invariant line (every QEMU session builds a `SessionSpec` and asks a `PlatformRunner`; one `PlatformFacts` table per platform; `runner_registry` is the name → runner mapping) and a "Platform runners" Detail paragraph — the treaty (core), the one table (facts), the implementation (x86-runner's `X86_64`/`X86_32` statics and its refusals), the registry (including why the `x86-runner` binary picks its static directly: the cycle), and the residual coupling (the three builder files, which the paragraph names as the only places outside the runner crates that reference `x86_runner` — exactly the M3 gate's result).
- `AGENTS.md`: unchanged — no fact it states moved (the workspace-layout `arch/*` covers both new crates; the boot-media pointer still resolves).
- `plans/platform-runner-abstraction.md`: the superseded Status line was already in the plan commit — verified, no edit.
- `docs/todo/arch-registry-for-new-families.md`: the deletion row is moot on this branch — PR #221 has not landed, the file exists only on #221's commits (`c694ef3`, `e94c166`) and not in this tree. `docs/todo/boot-disk-builder-is-x86-specific.md` (filed by the plan commit) stays: its residual statement is accurate after M3.

Gate:

- `git grep -n 'x86_runner::\|tests_integration::arch' -- docs AGENTS.md` prints two hits, both accurate residual-coupling statements and neither stale: the new "Platform runners" paragraph (naming `x86_runner::chain` as the builder residual) and the todo file's own statement. No `tests_integration::arch` or deleted-`Arch` reference remains in docs.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=96e191ed0cf0 seconds=15 DIRTY-TREE` (dirty: the docs edits were uncommitted at run time).

## V — merge evidence

`bash .claude/skills/xtask-verify/scripts/suite.sh --wait 10800 verify cargo xtask verify` → `PASS verify exit=0 head=b2188cd5dc9a seconds=334` — the final head, clean tree. The log shows every stage ran: the gate (check-style, check-arch, check-skills, skill-smoke, check-isa 486-clean), the build + integration stages for both arches, and the boot-test.

Per-arch counts extracted from `target/suite-logs/verify.log` (section-aware: unit vs integration targets), all equal to the M0/M1/M3 baselines:

- x86_64 — 2179 unit tests; integration 61 passed, 6 ignored.
- x86_32 — 2179 unit tests; integration 61 passed, 6 ignored.
- boot-test — 26 checkpoints, 0 failures, 0 skipped.

Boot disks — hashes differ from the M0 baseline, as M1 established they must (mtools stamps time-dependent FAT metadata; the row is unsatisfiable and was recorded as PLAN-DEFECT friction at M1). The fresh verify-build hashes: x86_64 `49087501fc55c85e5fff91af22fe24271e48cb86c654522b2f0b776adff72810`, x86_32 `dd8df3aef7b5af2fc25b97249142c26b9646294949272fcc1207061ea3ab728f`. Content equivalence against the M0 head (`84438be`, detached worktree `/tmp/opencode/rosx-content-cmp/m0-wt`; its x86_32 disk was rebuilt from that checkout for this comparison — no x86_32 baseline had been kept at M0) proves no content moved:

- x86_64: `diff -r` of the extracted FAT volumes (45 files) — identical; `cmp` of the first 1 MiB (MBR + stage2 region) — identical.
- x86_32: same two comparisons — both identical.

The M3 arrow check still holds on the final head: `git grep -n 'x86_runner' -- xtask tests-integration` prints only `xtask/src/boot_disk.rs`, `xtask/src/boot_image.rs`, `tests-integration/src/fat_disk.rs`; `git grep -n 'if=ide' -- tests-integration` prints nothing.

Findings: none. The refactor moved no boot-disk byte, no QEMU argument (the M0 pinned vectors), and no integration case outcome.

### V (final head, after the review fix)

The review fix `772c1cc` touches `xtask/`, so the `b2188cd` verdict above is no longer merge evidence. First run on the fix head FAILED at the x86_64 integration stage: `vfs_hdd_flow` timed out waiting for `rose>` after mark 3898 with an empty captured tail — the slow-first-boot-after-rebuild signature the xtask-verify skill names. The targeted rerun (`rerun-failed.sh verify --arch x86_64`) passed in 13 s, so the first failure was not real; but that run died before the x86_32 and boot-test stages, so a fresh full verify ran on the final head:

`bash .claude/skills/xtask-verify/scripts/suite.sh --wait 10800 verify cargo xtask verify` → `PASS verify exit=0 head=79b12669882e seconds=334`, clean tree, every stage ran.

- Per-arch counts (section-aware): x86_64 and x86_32 each 2180 unit tests — the 2179 baseline plus the review fix's `all_specs_covers_every_registered_runner` pin — and integration 61 passed / 6 ignored; boot-test 26 checkpoints, 0 failures, 0 skipped.
- Boot-disk content vs the M0 head extractions (`/tmp/opencode/rosx-v-cmp/m0-64`, `m0-32`): `diff -r` of the extracted FAT volumes (45 files each) — identical on both arches. The first-1-MiB `cmp` is not repeatable here (the M0 worktree's raw `.img` files were cleaned up), but `git diff b2188cd..79b1266` shows the review fix changed no disk-builder file (`xtask/src/arch.rs`, `xtask/src/main.rs`, one skill script, plans), so the `b2188cd` first-1-MiB identity carries over, and the 26 boot-test checkpoints boot the chain from these very disks.
- Arrow check on the final head: `git grep -n 'x86_runner' -- xtask tests-integration` prints only `xtask/src/boot_disk.rs`, `xtask/src/boot_image.rs`, `tests-integration/src/fat_disk.rs`; `git grep -n 'if=ide' -- tests-integration` prints nothing.
- The rerun exposed a tooling gap the M3 refactor left behind: `by-hand-env.sh` parsed the facts table from `xtask/src/arch.rs`, which no longer has one. `79b1266` points it at `arch/x86-runner/src/lib.rs`, the single source of truth; both arches resolve.

Findings: none.

### V (after the rebase onto main `af42d8d`)

`origin/main` advanced by PR #226 (init `/init.cfg` second stage) and the PR turned CONFLICTING. The branch was rebased onto `af42d8d` (every SHA above is superseded — `76b5614` is `f0f6c90` rebased). One conflict: `tests-integration/tests/disk_boot.rs` imports — #226 added `use system::boot_plan::MAX_CONF_BYTES`, M3 changed the harness import to `use tests_integration::arch`; resolved keeping both (the `Arch` type import is unused in the merged body, and `cargo test -p tests-integration --test disk_boot --no-run` compiles the target). The gate re-passed on the rebased head before the push: `PASS check exit=0 head=76b5614af0dc seconds=37`.

`bash .claude/skills/xtask-verify/scripts/suite.sh --wait 10800 verify cargo xtask verify` → `PASS verify exit=0 head=76b5614af0dc seconds=352`, clean tree, every stage ran.

- Per-arch counts (section-aware): x86_64 and x86_32 each 2187 unit tests — the pre-#226 baseline 2179, plus #226's 7 new unit tests, plus this PR's `all_specs_covers_every_registered_runner` pin — and integration 65 passed / 6 ignored (the 61 baseline plus #226's four `disk_boot` conf cases, which run on both arches); boot-test 26 checkpoints, 0 failures, 0 skipped.
- Boot-disk content: `git diff --name-only origin/main..HEAD` lists no file that feeds the disk — no `apps/`, `kernel/`, `system/`, bootloader or stage2 crate — so the disks this verify built carry main's bytes (modulo the mtools timestamp drift M1 recorded), and the 26 boot-test checkpoints boot them. The M0 content comparison above applies to the pre-rebase head; post-rebase the invariant is equality with main's disk, which the file-level diff pins.
- Arrow check on the rebased head: `git grep -n 'x86_runner' -- xtask tests-integration` prints only the three residual builder files; `git grep -n 'if=ide' -- tests-integration` prints nothing.

Findings: none.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | the plan's precondition 'Execute after PR #221 has merged' was unmet at takeover; the maintainer approved rebasing onto origin/main and executing on the pre-move layout | PLAN-DEFECT | 1 question round + 1 rebase
M0 | quiet-host.sh load check 'awk -v load=' is a fatal startup error on GNU Awk 5.3.2 (load is a gawk builtin), so the load guard never fires and every 30s wait iteration printed an awk error | ENV-TRAP | one diagnosis round; fix recorded in docs/todo/quiet-host-load-guard-is-dead-on-gawk.md
M0 | suite.sh test64/test32 exited 4 (host busy): a foreign bench-ab baseline run from /tmp/opencode/rosx-m0-baseline occupied QEMU; waited it out with quiet-host --wait 7200, then both suites passed | TASK | ~35 min wait
M0 | first run of the new pin tests failed to compile (Vec<String>::extend with a &str array; assert_eq! on Option<&ArchSpec> lacks Debug/PartialEq); the compiler caught both before any gate ran | TASK | 0
M1 | the M1 gate row 'the boot-disk hashes equal M0's' is unsatisfiable as written: two cargo xtask build runs of the same code 75s apart gave different sha256s (mtools stamps time-dependent FAT metadata), so hash equality cannot distinguish content change from timestamp drift | PLAN-DEFECT | one investigation round (double-build + content extraction comparison)
M1 | the test32 suite had to wait twice for the parallel session's bench-ab run to leave the host (quiet-host exit 4, then a 3h waiter) | TASK | ~50 min total wait across M0/M1
M2 | the M2 gate row 'manual cargo xtask run reaches the shell prompt' fails on a headless host before M2 code runs: interactive QEMU needs a display server and died at 'gtk initialization failed'; re-run under xvfb-run reached the prompt in ~6s | ENV-TRAP | 1 round; workarounded with xvfb-run, no code change
M2 | plan-status.sh attributed the M2 commit to M3 because the commit body says 'until M3'; plan-table.sh matches milestone tokens in commit messages | ENV-TRAP | 0 (caught by reading the impl log)
M3 | the M3 gate grep ('x86_runner' only in the three residual builder files) forces a refactor the M3 bullets never mention: the xtask ArchSpec statics could not const-initialise facts without naming x86-runner, so they became lazy registry-derived specs and the boot field went | PLAN-DEFECT | 1 design round (resolved via the design's own 'find/ALL delegate to the registry' direction)
