# Init config in the ROM — implementation evidence log

Parent document: `plans/init-cfg-in-rom.md`. Base: `main@ca6f913`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **M3 grammar-test fallback (settled at M0):** `apps/init` has no host unit-test path — `cargo test -p init` exits 0 and runs zero tests (`#![no_std]` bin with `test = false`, no lib target; `cargo test -p usrlib` by contrast builds and runs host test binaries). Per the plan's fallback, M3 moves the surviving grammar tests (`parse_step`, `parse_program`, `conf_lines`) into `tests-integration` boot cases — the grammar is only observable through real boots — and records the loss of fine-grained unit coverage in the plan. The builder tests (`encode`, step/byte caps) die with the builder they pin. The grammar stays in `init` alone; no `system` or new-crate fallback.

## Milestones

### M0 — pin the behaviour

No code edits — M0 is pure characterisation on the unchanged tree (`6663b9c`); this log entry is the only edit. Every **Unverified:** claim of the plan, settled with the exact command and result:

1. **Protocol constant strings.** `rg -n "SERVICE_NAME|SOURCE_NAME_UART|SOURCE_NAME_PS2KEYBOARD" protocol`: `ata_protocol::wire::SERVICE_NAME` = `"ATA"` (`protocol/ata/src/wire.rs:1`); `block_protocol::manager::wire::SERVICE_NAME` = `"BLOCKD"` (`protocol/block/src/manager/wire.rs:5`); `vfs_protocol::wire::SERVICE_NAME` = `"VFS"` (`protocol/vfs/src/wire.rs:4`); `input_protocol::wire::SERVICE_NAME` = `"INPUTD"`, `SOURCE_NAME_PS2KEYBOARD` = `"PS2KEYBOARD"`, `SOURCE_NAME_UART` = `"UART"` (`protocol/input/src/wire.rs:3-5`); `pci_protocol::wire::SERVICE_NAME` = `"PCI"` (`protocol/pci/src/wire.rs:5`). The NE2K probe literal `"NE2K"` equals `net_protocol::wire::SERVICE_NAME` (`protocol/net/src/wire.rs:1`).
2. **ROM consumers.** `rg -n "rom::encode" xtask tests-integration`: three call sites — `xtask/src/main.rs:143` (`pack_rom`), `xtask/src/main.rs:608` (xtask's own recipe test), `tests-integration/src/fat_disk.rs:72` (`install_initrd_with`, which parses the *built* ROM and re-encodes it with extra entries). No consumer carries its own file list: every ROM consumer goes through `collect_rom_files`/`pack_rom` or re-encodes the built image. Claim holds.
3. **Banner text.** `rg -rn "boot plan of"` over the tree: no match in `tests-integration` or `xtask`; the only producer is the banner itself (`apps/init/src/main.rs:68`) plus past plan logs. The banner may change with no test touching it.
4. **`.cfg` vs the style gate.** `rg -n "\.cfg" xtask/src`: no match. `check_style.rs` surveys tracked `*.rs` files for the comment/hazard rules, while `final_newline_rule` walks every tracked file (`git ls-files`). `init.cfg` files are exempt from the comment rule but must end with a newline.
5. **`apps/init` host test path.** `cargo test -p init`: exit 0, zero tests (no `Running`/`test result` line at all). See the Decisions-taken entry: the M3 fallback applies.
6. **`init.cfg` ROM round trip.** `system::rom::encode` asserts a name ≤ `ROM_MAX_NAME_BYTES` (57); `init.cfg` is 8 bytes. `RomImage::parse` accepts any non-empty UTF-8 name ≤ 57 bytes; the round trip is pinned by `roundtrip_preserves_names_offsets_lengths_and_blobs` and `maximum_name_at_bound_parses` (`system/src/rom.rs`); `usrlib::rom::find` matches the exact name with no separate bound. Claim holds.
7. **Free-KiB slack arithmetic.** `tests-integration/tests/rom_release.rs` asserts `free + FREE_SLACK_KIB (24) >= pinned` (127848 / 128134 / 255650 KiB). One extra ROM entry adds `(1 + 8 + 8)` record bytes plus content (a few hundred bytes; ≤ 1 KiB total). The ROM is released page-rounded (`release_bytes ∈ [size, size + 4096)`), so the worst-case effect on post-release free is one extra 4 KiB page held — under the 24 KiB slack. The pins hold arithmetically; they are not edited unless the case fails.
8. **riscv64-virt wording.** `rg -n "BootPlan|boot_plan" docs`: no match in `docs/architecture/riscv64-virt.md` (matches are `AGENTS.md:47` and `docs/architecture/boot-plan.md`). But `riscv64-virt.md:19` describes "the seven-step boot plan of `docs/architecture/boot-plan.md`" — M4 rewrites that sentence around `init.cfg`.
9. **x86_32 plan block.** The `BootPlan` block of `arch/x86/x86_32/src/main.rs` is identical to x86_64's; only the path spellings differ (`system::boot_plan::BootPlan`, `kernel::future::FutureOwner::Kernel`).

**Gate.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → `PASS m0-check exit=0 head=6663b9c33db8 seconds=27` (`target/suite-logs/m0-check.log`); rerun on the edited tree as `m0-check-final`: `PASS exit=0 seconds=25` (DIRTY-TREE: this log's own edit, committed as `d0c4134` — the M0 commit). The three release kernels and the boot disks were built first with `cargo xtask build x86_64`, `x86_32`, `riscv64` (all green).

**Baseline case runs** (prebuilt release kernels, `--test-threads=1`; logs under `/home/ghisi/tmp/opencode/`):

- x86_64: `ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=<repo>/target/rosx/release/rosx cargo test -p tests-integration --test disk_boot --test rom_release -- --test-threads=1` → `disk_boot` 8 passed, `rom_release` 1 passed, exit 0.
- x86_32: same with `target/rosx-i486/release/rosx-x86_32` → 8 passed + 1 passed, exit 0.
- riscv64: same with `target/rosx-riscv64/release/riscv64` → the 8 `disk_boot` cases pass through the `requires_boot_disk` guard (riscv has no boot-disk flow; 0.00 s) and `rom_release` passes for real, exit 0.

**Baseline `[INIT]` sequences.** Manual headless captures on the built boot disks / direct kernel boot, runner-exact commands, the harness `spawn()` topology (no data disks, no NIC), TCG (`/dev/kvm` is not usable for this user). The captures live on the host (`/home/ghisi/tmp/opencode/boot-ARCH.log`); M2 re-captures the same way and compares:

- **x86_64** — `[ROM] addr=0xffff80000014e000 size=682089 files=9`; `[INIT] boot plan of 12 steps`; `starting rom:atad` / `ATA ready`; `starting rom:blockd` / `BLOCKD ready`; `running rom:attach`; `starting rom:vfsd` / `VFS ready`; `starting rom:inputd` / `INPUTD ready`; `starting rom:ps2d` / `PS2KEYBOARD ready`; `running rom:mount`; `/init.cfg not available`; `starting /srv/pcid` / `PCI ready`; `starting /srv/ne2kd` / `NE2K service exited before ready`; `handing over to /bin/shell`; `[ROM] released addr=0xffff80000014e000 bytes=684032`; `rose>`.
- **x86_32** — the identical 12-step sequence (`size=647497 files=9`, released `bytes=651264`).
- **riscv64** — `[ROM] addr=0x88200000 size=2344671 files=33`; `[INIT] boot plan of 7 steps`; `starting rom:vfsd` / `VFS ready`; `starting rom:inputd` / `INPUTD ready`; `starting rom:uartd` / `UART ready`; `running rom:mount` (then `mount ok device=ram dir=/` from the tool); the `conf rom:unpack.recipe` step logs nothing on success; `handing over to /bin/shell`; `[ROM] released addr=0x88200000 bytes=2344671`; `rose>`.

### M1 — ship `init.cfg` in the ROM

**Edits.**

- `arch/x86/x86_64/src/init.cfg` and `arch/x86/x86_32/src/init.cfg` (identical, 407 bytes): the 12-step x86 plan as plan-grammar text, probe strings as the M0 literals (`ATA`, `BLOCKD`, `VFS`, `INPUTD`, `PS2KEYBOARD`, `PCI`, `NE2K`), one `#` header comment. `arch/riscv/riscv64/src/init.cfg` (292 bytes): the 7 riscv64 steps, disk-less, keeping `conf rom:unpack.recipe`. Nothing reads the entries yet.
- `xtask/src/main.rs`: `INIT_CFG_NAME`, `init_cfg_path` (derives `<kernel_manifest dir>/src/init.cfg` from `PlatformFacts.kernel_manifest`), `read_init_cfg` (a `Result` whose error names the path); `collect_rom_files` takes the init.cfg bytes and always pushes the entry; `pack_rom_with` reads through `read_init_cfg` and fails the build with a message naming the path.
- Unit tests in `xtask/src/main.rs`: `a_roster_only_rom_carries_the_init_cfg_entry` (a roster-only ROM carries `init.cfg`, byte-verbatim through `encode` + `RomImage::parse`), `a_missing_init_cfg_file_errors_naming_its_path` (a fake platform spec errors naming `arch/absent/src/init.cfg`), `every_registered_platform_ships_its_init_cfg` (all three registered platforms ship a non-empty file). The two existing `collect_rom_files` tests moved to the new signature.
- Design-review map: added the `xtask/src/*` row (`boot-media-and-harness.md,kstatsd-and-rom.md`, sections 6,7) — the ROM packing in xtask had no owning row; the design-review skill requires adding it in the same commit.

**Decisions taken (design-review invariants applied).**

- Section 6, every consumer in the same commit: the ROM content list has one producer (`pack_rom`); `tests-integration/src/fat_disk.rs::install_initrd_with` parses and re-encodes the *built* ROM, so `init.cfg` flows through with no change. No test pins the ROM entry count (settled at M0).
- Section 7, documents: no document claim goes false in this commit — `boot-media-and-harness.md`'s "packs the bootstrap ELFs into `rom.img`" was never exhaustive (the `unpack.recipe` entry already coexisted with it), and M4 rewrites the boot docs around the file. Recorded here so the M4 sweep owns it.
- Stop-and-ask trigger "x86_32 path changed": `arch/x86/x86_32/src/init.cfg` is plan text packed into the ROM — not Rust, not an ELF; the 486 feature floor and the ISA audit are untouched (`check-isa` runs inside the gate and passes).
- Deviation from the plan's letter: the plan has `collect_rom_files` read the file; the read lives in `read_init_cfg` (returns `Result`) and the bytes are injected into `collect_rom_files`, because a `process::exit` failure path cannot be unit-tested and the plan requires a unit test for it. The behaviour is identical: a missing file fails the build naming the path.

**Gate.**

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` → `PASS m1-check exit=0 head=611a65df826f seconds=27`; rerun on the final tree as `m1-check-final`: `PASS exit=0 seconds=25` (both DIRTY-TREE: this milestone's own edits; committed next). The first run passed with the 406-byte files; the final-newline rule then rejected the commit, the files gained their newline (407/407/292 bytes), the ROMs repacked and the gate reran green. `cargo test -p xtask`: 117 passed, 0 failed.
- `cargo xtask build x86_64`, `x86_32` and `riscv64` all green; the three built ROM images were parsed with the ROSXROM1 format (the format the `system::rom` unit tests pin) and every entry list contains `init.cfg`: `target/rosx-user/rom.img` 10 entries (init.cfg 407 bytes), `target/rosx-i486-user/rom.img` 10 entries (407 bytes), `target/rosx-riscv64-user/rom.img` 34 entries (292 bytes).
- Size deltas over the M0 baseline: x86_64 682089 → 682513 (+424), x86_32 647497 → 647921 (+424), riscv64 2344671 → 2344980 (+309). All far inside the 24 KiB `FREE_SLACK_KIB`.
- Sanity boot (not a gate, extra evidence): the rebuilt x86_64 boot disk boots to `rose>` with `[ROM] size=682513 files=10` and the identical 12-step `[INIT]` sequence; the page-rounded release size is unchanged (684032), so free memory is untouched.

### M2 — switch the ports to `init <config>`

**Edits.**

- `apps/init/src/main.rs`: `run_plan` now reads `args[1]` — a missing argument prints the help overview (the required-argument rule, the `apps/mount` pattern), otherwise it prints `[INIT] boot config <token>` and runs the token through the existing `run_conf` machinery (`rom:` token → ROM entry, `/path` → volume, both as today). `SPEC.usage` is `init <config>`. The argv-step path is gone, so `run_steps` takes `origin: &str` instead of `Option<&str>` — the `None` branch had no caller left (no production surface without a caller). The failure policy is unchanged: log-and-continue, a failed `handoff` falls through, and `plan exhausted without a successful hand-off` still ends a plan with no successful hand-off. No step or byte cap on the ROM config (a mapped ROM entry); the disk `/init.cfg` keeps `MAX_CONF_BYTES`.
- The three arch `main.rs` files (`arch/x86/x86_64/`, `arch/x86/x86_32/`, `arch/riscv/riscv64/`): the `BootPlan` blocks are gone; each port holds `const INIT_ARGV: &[u8] = b"init\0rom:init.cfg\0";` and passes `INIT_ARGV.to_vec()` to `load_elf_program`. The `BootPlan` imports are dropped. The grammar still sits in `system`.
- The three port `Cargo.toml` files: the protocol deps whose only users were the dropped probe constants are removed — `ata-protocol`, `block-protocol`, `pci-protocol`, `vfs-protocol` on both x86 ports, and `input-protocol` + `vfs-protocol` on riscv64. `input-protocol` stays on both x86 ports: `src/interrupts.rs` still uses it to deliver PS/2 scancodes. `Cargo.lock` drops the removed edges.

**Decisions taken.**

- The unused-dependency removals go beyond the plan's letter ("drop the `BootPlan` import"): the toolchain warned on every build once the probe constants were gone, and a dead dep with a warning is worse than none. The removals are arrow-removals only; `arch-rules.txt` is untouched and `check-arch` passes. The compiler — not a grep of `main.rs` — decided each removal: the first attempt over-removed `input-protocol` on the x86 ports and the build named `interrupts.rs` as the remaining user; the manifests were corrected and all three builds then passed with zero warnings.
- The banner change (`boot plan of N steps` → `boot config <token>`) is the plan's Design, settled safe at M0 (no test matches the old text).
- The plan's M2 gate compares `[INIT]` sequences to the M0 baseline; the banner line differs by design, so the comparison holds for every other line.

**Gate.**

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check cargo xtask check` → `PASS m2-check exit=0 head=3ee8e3ca8acd seconds=25` (DIRTY-TREE: this milestone's own edits; committed next).
- `cargo xtask build x86_64`, `x86_32`, `riscv64`: all exit 0, zero warnings.
- Case runs (`ROSX_ARCH=x86_64|x86_32|riscv64 ROSX_KERNEL_ELF=<prebuilt kernel> cargo test -p tests-integration --test disk_boot --test rom_release -- --test-threads=1`; the four conf cases live in `disk_boot`): x86_64 8 + 1 passed, exit 0; x86_32 8 + 1 passed, exit 0; riscv64 8 passed through the `requires_boot_disk` guard + `rom_release` 1 passed for real, exit 0.
- `[INIT]` captures against the M0 baseline (same manual mechanism, same topology):
  - x86_64: `[INIT] boot config rom:init.cfg`, then the identical 12-step sequence (`size=682769 files=10`, released 684032 — the page-rounded release size is unchanged from the M0 baseline, so free memory is untouched).
  - x86_32: the identical sequence (`size=647861 files=10`, released 651264 — unchanged).
  - riscv64: `[INIT] boot config rom:init.cfg`, then the identical 7-step sequence (`size=2345052 files=34`, released 2345052).

### M3 — move the grammar out of `system`

**Edits.**

- `system/src/boot_plan.rs` is deleted (`git rm`); `pub mod boot_plan` (with its `#[cfg(feature = "alloc")]`) leaves `system/src/lib.rs`.
- `apps/init/src/plan.rs` is the new home: `Program`/`parse_program`, `Step`/`PlanError`/`parse_step`, `conf_lines`, the private `parse_program_name`/`parse_name_and_arguments` helpers and `MAX_CONF_BYTES`, moved code-for-code from the original except the deletions below. Deleted: the `BootPlan` builder and `encode`, `INIT_ARGV0`, `MAX_PLAN_STEPS`, `MAX_PLAN_BYTES`, the `crate::args` import they needed, and the six `VERB_*` constants (`parse_step` matches on the literals `"service"`/`"run"`/`"handoff"`/`"conf"`/`"mkdir"`/`"copy"` directly; `ROM_SOURCE_PREFIX` stays, now private). `main.rs` imports the grammar from `crate::plan`.
- `xtask/src/rom_recipe.rs`: own `const VERB_MKDIR`/`VERB_COPY` strings; its recipe test asserts on the line text (`mkdir /d`, `copy rom:<app> <dest>`, one copy per roster app) instead of `parse_step`.
- `xtask/src/main.rs`: the packed-recipe test asserts the same text shape from the image bytes instead of parsing.
- `tests-integration/tests/disk_boot.rs`: the `system::boot_plan::MAX_CONF_BYTES` import is replaced by `const CONF_REFUSAL_LIMIT_BYTES: usize = 4096` (named for the rule it tests); a new case `a_conf_file_with_malformed_lines_logs_each_line_and_the_plan_continues` seeds `/init.cfg` with a comment, a blank line, an unknown verb, a short `service` line and a good `run` line, and pins: `[INIT] /init.cfg:3 malformed step` (line numbering across comments and blanks — the `conf_lines` behaviour), `[INIT] /init.cfg:4 malformed step` (per-line rejection), the good line still running to completion (`[INIT] running /bin/mkdir` then `mkdir ok /fromconf`), and the plan continuing to hand-off (log-and-continue).
- Grammar unit tests: M0 fallback executed (recorded in the plan) — `apps/init` has no host test path, so the surviving coverage is the boot cases above plus riscv64's real `unpack.recipe` consumption; the per-variant `Malformed` granularity gap is recorded in the plan.

**Decisions taken.**

- The `VERB_*` constants are inlined as literals in `parse_step` rather than moved: with the builder gone their only use was the match itself, and one-use string constants beside the match they label add indirection, not meaning. This deviates from "code moved unchanged apart from deletions" in the narrowest possible way (six identifiers → the same six string literals); recorded here.
- `rom_release.rs`'s test *name* `rom_is_released_once_after_the_boot_plan` keeps its wording: the M3 gate forbids `system::boot_plan` *uses*, and a test name is not one; the name still describes what the test does (ROM released once after the boot sequence).
- `xtask/arch-rules.txt` untouched: no dependency arrow changed — `xtask` still depends on `system` (`boot_disk`, `rom`), `apps/init` deps unchanged, the removed port deps were M2's.

**Gate.**

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-check cargo xtask check` → `PASS m3-check exit=0 head=6c54824e0534 seconds=40` (DIRTY-TREE: this milestone's own edits; committed next). xtask suite 119 passed including the two rewritten recipe tests.
- `rg -n "boot_plan|BootPlan" system xtask arch tests-integration kernel apps usrlib protocol` → only the `rom_release.rs` test name above; no `system::boot_plan` use anywhere.
- `cargo xtask build x86_64`, `x86_32`, `riscv64`: all exit 0, zero warnings.
- Case runs (`ROSX_ARCH=x86_64|x86_32|riscv64 ROSX_KERNEL_ELF=<prebuilt kernel> cargo test -p tests-integration --test disk_boot --test rom_release -- --test-threads=1`): x86_64 9 + 1 passed, exit 0; x86_32 9 + 1 passed, exit 0; riscv64 9 passed through the `requires_boot_disk` guard (incl. the new case) + `rom_release` 1 passed for real, exit 0. The 9th disk_boot case is the new malformed-lines case; it first failed on my wrong expectation (`[INIT] running /bin/mkdir /fromconf` — `run_tool` logs only the token), corrected and re-run green (Friction below).
- Behaviour-invisibility check (extra evidence): the x86_64 `[INIT]` capture is line-for-line identical to the M2 capture except `[ROM] size` 682769 → 682273 — the 496-byte drop is the deleted builder and its `encode` leaving the link; `files=10`, the release size and every step line unchanged.

### M4 — docs and decision record

**Edits.**

- `docs/architecture/boot-plan.md` rewritten around the file: invariants now lead with the argv blob (`b"init\0rom:init.cfg\0"`, one const per port, no builder), the config as plan grammar shipped as the ROM entry `init.cfg` (packed by `cargo xtask build` from `<arch main dir>/src/init.cfg`, missing file fails the build), the grammar's home in `apps/init/src/plan.rs`, no caps on the ROM config (volume conf keeps `MAX_CONF_BYTES`), per-port ownership with accepted drift, and probe literals owned by the file's writer. The Design section keeps the step semantics, the service-watch, the token rules, the failure policy, the conf rules and the 8.3 folding; the twelve-step x86 and seven-step riscv64 plans are now described as the configs' contents.
- `AGENTS.md`: the invariant line becomes "Boot is plan-driven by the per-port `init.cfg` the kernel hands `init` as its only argument".
- `docs/architecture/boot-media-and-harness.md`: the plan paragraph opens with the plan being the ROM entry `init.cfg`; the closing riscv64 clause names the seven-step `init.cfg`.
- `docs/architecture/riscv64-virt.md`: line 8's "ramfs mounted by the boot plan" names the ROM's `init.cfg`; the boot-chain paragraph describes the argv blob and the config's home instead of "the seven-step boot plan".
- `.claude/skills/design-review/references/subsystem-map.tsv`: the dead `system/src/boot_plan.rs` row is deleted (the existing `apps/init/*` row already maps to boot-plan.md — keep-the-map-true).
- New `docs/decisions/init-cfg-probes-are-not-checked.md` (`status: open`, `revisit-when: PR #238 changes the service names`): the writer owns probe correctness; a typo shows as `[INIT] <probe> not ready` after the probe budget; the pinning alternatives and why they were rejected are recorded.
- `docs/todo/init-program-name-as-a-kernel-parameter.md` updated: the name now lives in six literals across the three `main.rs` files (three `rom::program("init")` sites plus three argv blobs); the config token is already data, not policy.
- Remaining "boot plan" mentions in other docs (text-editor, service-provisioning, isn-source, rom-release decisions) are conceptual — the plan still exists, now as a file — and stay.

**Decisions taken.**

- The M4 gate's `plan-lint.sh … prints plan ok` cannot be met on an executed branch, and the maintainer chose (2026-12-20, asked) to **record the deviation and proceed**: two of its rules encode plan-creation-phase discipline that executing the plan necessarily breaks — "a plan PR carries no code" (the branch carries M0–M3 commits by design) and "a new plan starts with an empty friction log" (the retro skill mandates recording friction). Every other plan-lint check passes: title, header labels, sections, M0/V milestones, gate lines, the Status base sha, and — after fixing my own `<arch>` placeholders in the impl log's command shapes — no placeholder text. No script or gate was changed.
- `cargo xtask check` also scans the docs indirectly (check-skills validates the map); the map edit keeps `docs-for` and the review flow truthful.

**Gate.**

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m4-check cargo xtask check` → `PASS m4-check exit=0 head=e2a7b3289711 seconds=25` (DIRTY-TREE: this milestone's own edits; committed next).
- `bash .claude/skills/plan-feature/scripts/plan-lint.sh plans/init-cfg-in-rom.md` → the two lifecycle rules above fail (deviation recorded); all document-hygiene rules pass.

### V — merge evidence

- `bash .claude/skills/xtask-verify/scripts/suite.sh verify cargo xtask verify` → **`PASS verify exit=0 head=6720df3cdf6c seconds=556`** on the final head with a clean tree. The log (`target/suite-logs/verify.log`) shows the real stages: the full gate, then build + integration for **all three arches** (x86_64, x86_32, riscv64 — the riscv64 integration stage is part of `verify`), then `boot-test: 26 checkpoints, 0 failures, 0 skipped`, closing with `verify: gate, build, integration on every arch, and boot-test all green`. 366 `test result: ok` lines, zero failures.
- riscv64 by hand at the same final head (the conf-case targets beyond verify's own coverage): `ROSX_ARCH=riscv64 … cargo test -p tests-integration --test disk_boot --test rom_release -- --test-threads=1` → 9 + 1 passed, exit 0 (the disk_boot cases pass through the `requires_boot_disk` guard; `rom_release` runs for real).
- The x86 conf-case runs at the identical code state are the M3 entries above (M4 touched docs only); the verify integration stages cover both x86 arches at the final head itself.

### Review round 1 (2026-12-20) — the grammar tests come home

The PR review asked one question and made one note.

**Question** (`apps/init/src/plan.rs`): the move deleted ~25 unit tests with no replacement — can the grammar file be included from a host test target so the parser tests stay as unit tests?

**Answer: yes, and done.** `tests-integration/src/init_grammar.rs` includes `apps/init/src/plan.rs` via `#[path]` under `#[cfg(test)]` (the crate root gains `extern crate alloc;` for the grammar's `alloc::vec::Vec` import; the workspace's `unused_extern_crates = "allow"` covers the non-test build). The 18 grammar tests port from the deleted `boot_plan.rs` suite verbatim — `parse_step` per-variant `Malformed` rejections, `parse_program`'s three source forms and its refusals, `conf_lines` numbering across comments/blank/CR lines — plus one new pin, `MAX_CONF_BYTES == 4096`, mirroring `disk_boot.rs`'s `CONF_REFUSAL_LIMIT_BYTES` and keeping the constant used on the host. The builder, `encode` and plan-cap tests died with the builder and are not resurrected. The tests run inside `cargo xtask check`'s "tests-integration unit tests" stage (`cargo test -p tests-integration --lib`), so the gap the M3 record left open — per-variant `Malformed` granularity — is closed, and the plan's coverage note records the restoration. `cargo test -p tests-integration --lib`: 118 passed (99 + 19), exit 0.

**Note** (`xtask/src/rom_recipe.rs`): the `"mkdir"`/`"copy"` literals now exist in `xtask` and in `plan.rs` with no check linking them; the reviewer marked it "No change is required." Acknowledged; the real parse proof remains the riscv64 boot consuming `unpack.recipe`, now backed by the host-side `a_recipe_of_mkdir_and_copy_lines_parses_with_parse_step` test that parses recipe-shaped text with the real `parse_step`.

**Gate.**

- `cargo test -p tests-integration --lib -- --test-threads=1` → 118 passed, exit 0 (on the review edits; full gate below).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet review1-check cargo xtask check` → `PASS review1-check exit=0 head=e4b13124471f seconds=26` (DIRTY-TREE: this round's own edits; committed next). The log shows all 19 `init_grammar::tests::*` inside the gate's tests-integration stage, 118 passed.
- Round 2 review (head `27d4149`, "No required findings") noted the dirty-tree caveat on `review1-check` and asked the PR body to carry the CI evidence: CI at `27d4149f636c` — `Unit Tests`, all three `Build Kernel` jobs, all three `Integration Tests` jobs (the x86_32 one completed after round 1's review saw it running) and `Custom BIOS Bootloader` — all `success`. Added to the PR body's Verification.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | resume.sh could not read PR 239: gh is unauthenticated in this environment; the branch had to be resolved by hand via git fetch pull/239/head plus git ls-remote | ENV-TRAP | a few minutes per resume; blocks the PR body/title update until a token exists
M0 | a background build chain was assumed killed by its explicit timeout at 10 minutes; it was not — a second identical chain was launched and both ran to completion | ENV-TRAP | one duplicated cold build chain of wall time; harmless because cargo serialises on the target lock
M1 | the three new init.cfg files were written without a final newline; the pre-commit gate rejected them and the ROMs were packed once with the 406-byte content before the fix | ENV-TRAP | one rejected commit, one ROM repack and two impl-log number corrections
M2 | the first dependency removal dropped input-protocol from both x86 ports, but src/interrupts.rs still uses it; the build caught it and the manifests were corrected | MISSING-FACT | one failed build round; the grep that scoped the removal covered only main.rs, not the whole port crate
M2 | piping cargo xtask check through head -20 killed the run with SIGPIPE (exit 134) and looked like a gate failure; the unpiped rerun was green | ENV-TRAP | one wasted gate run and a moment of false alarm
M3 | plan-status.sh named M4 as next because the M0 and M2 commit messages mention M3, so the table counted them as M3 hits; the plan order and the empty M3 impl entry are authoritative | PLAN-DEFECT | one status misread; the milestone was executed in plan order anyway
M3 | the new malformed-lines case expected '[INIT] running /bin/mkdir /fromconf', but run_tool logs only the token ('[INIT] running /bin/mkdir'); the case failed on a 120s timeout instead of the assertion | MISSING-FACT | one failed case run plus a killed rerun across arches; the captured boot log showed the real format and the expectation was corrected
M3 | pkill -f 'cargo test -p tests-integration' also matched the invoking shell's own command line (it contained the literal pattern) and killed the cleanup command with it | ENV-TRAP | no damage — the target processes died too — but the pattern must not appear literally in the killing command
V | suite.sh printed 'awk: fatal: cannot use gawk builtin load as variable name' from quiet-host.sh before its normal quiet line; the verdict and the wait were unaffected | ENV-TRAP | none — cosmetic noise in the suite output
