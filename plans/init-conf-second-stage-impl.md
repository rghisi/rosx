# Init conf second stage — implementation evidence log

Parent document: `plans/init-conf-second-stage.md`. Base: `main@26fb02e`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 unit test `the_shipped_plan_encodes_within_the_budget_with_room_for_a_conf_step` asserts the slack floor (`>= "conf /init.conf".len() + 1`) instead of only recording it, so the settled 512-byte claim stays pinned by a runnable check. The wire probe strings are inlined as literals (`"ATA"`, `"BLOCKD"`, `"VFS"`, `"INPUTD"`, `"PS2KEYBOARD"`, `"PCI"`, `"NE2K"`) because `system` must not depend on `protocol/*`; the plan sanctioned "copied from the arch mains".
- **Plan contradiction (M0), resolved by the maintainer:** the FAT-name Unverified settled NEGATIVE. The extension `conf` is 4 bytes, past the 8.3 cap of 3, so `fs/fat` `fold_to_slot` refuses `/init.conf` (`InvalidName`, mapped to `Vfs(InvalidPath)` at the wire): no app can create it, and an mtools-staged `init.conf` lands as LFN + SFN `INIT~1.CON`, which the engine cannot see (LFN entries are skipped; the engine lists it as `init~1.con` and `lookup("/init.conf")` is `NotFound`). The maintainer approved the amendment: the conf file name is `/init.cfg` (and the M3 case file `/more.cfg`). The plan carries the amendment note; its `Today` section keeps the original question as history.

## Milestones

### M0 — pin the behaviour

Commit: `f707d89` (plus the amendment commit that follows it, which carries the plan rename and this log's friction lines).

Edits: one unit test in `system/src/boot_plan.rs` (`the_shipped_plan_encodes_within_the_budget_with_room_for_a_conf_step`) building the shipped 11-step plan with the real builder calls copied from the arch mains. No production change. The amendment commit retargets the test's slack token to `conf /init.cfg` (same 15+1 bytes).

Gate results (all on the working tree at `76235d6` plus the one test):

1. `cargo test -p system boot_plan` — 21 passed, 0 failed. The shipped plan encodes to **249 bytes of 512** (slack 263; the M3 `conf` step costs 16 bytes), 12 NUL-terminated arguments (argv0 + 11 steps). Settles the 512-byte **Unverified**: one more step fits with room to spare.
2. FAT-name **Unverified** — settled NEGATIVE, twice over:
   - In guest (x86_32, harness `QemuSession`, scratch test, not committed): `ted /init.conf` typed, `^S` save failed with `cannot open /init.conf for writing: Vfs(InvalidPath)`. The shell's launcher ran ted fine; the name is what failed.
   - Engine-side (host, `fs/fat` scratch test over a real mtools FAT16 image, not committed): `create("/init.conf")` → `Err(InvalidName)` (extension `conf` is 4 bytes > 3); an mcopy-staged `init.conf` is listed by the engine as `init~1.con` (mtools wrote LFN + SFN `INIT~1.CON`; the engine skips `ATTR_LFN` entries); `lookup("/init.conf")` → `Err(NotFound)`; `open("/INIT~1.CON")` → ok; `create("/init.cf3")` → ok.
   - Consequence: the plan's default `/init.conf`, and the M3 case files `/init.conf` and `/more.conf`, are unrepresentable on the FAT boot volume — both by engine create and by mtools staging. A plan amendment (an 8.3 rename, e.g. `/init.cfg`) needs the maintainer's approval before M1.
3. x86_64 harness **Unverified** — settled POSITIVE by a scratch harness test (not committed), run under `ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=<abs path from by-hand-env.sh>` after `cargo xtask build x86_64`: `create_bootable` + `write_seed` + a staged `/bin/shell` + `install_initrd`, then `QemuSession::spawn_with_master_disk` reached `mount ok device=ata0d0p0 dir=/`, `[INIT] handing over to /bin/shell` and `rose>` (1.31 s). The same scratch test passed on x86_32 earlier in the session. The x86_64 skip in `disk_boot.rs` is a convention of that suite, not a harness limitation; corroborating existing evidence: `elf_launch_failure.rs` runs `create_boot_master` + `write_seed` on both arches with no skip.
4. `ROSX_ARCH=x86_32 ROSX_KERNEL_ELF=<abs path from by-hand-env.sh> cargo test -p tests-integration --test disk_boot -- --test-threads=1` — 4 passed, 0 failed (5.36 s), on kernel `target/rosx-i486/release/rosx-x86_32` built from this head. The strings the plan keeps (`[INIT] handing over to …`, `[INIT] hand-off … unavailable`) hold on the unchanged code.
5. Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` — `PASS check exit=0 head=76235d6447dc seconds=16`, re-run after the scratch tests were removed, on the tree this commit carries. The gate proves the new unit test compiles and the style/arch/isa rules hold with it.

### M1 — rename `exec` to `handoff`

Edits (no behaviour change; log texts unchanged):

- `system/src/boot_plan.rs`: `VERB_EXEC`/`"exec"` → `VERB_HANDOFF`/`"handoff"`, `Step::Exec` → `Step::Handoff`, `BootPlan::exec` → `BootPlan::handoff`, the `parse_step` arm, and every test that named the verb (builder calls, encoded expectations, `parse_step` inputs, the `encode_appends_run_and_handoff_arguments_in_order` rename). The M0 slack token followed in the amendment commit (`conf /init.cfg`, same bytes).
- `apps/init/src/main.rs`: the dispatch arm `Step::Handoff`. The internal `hand_off` function name and the `[INIT] handing over to …`/`[INIT] hand-off … unavailable` log texts stay (the plan keeps them).
- `arch/x86_64/src/main.rs`, `arch/x86_32/src/main.rs`: `.handoff("/bin/shell")`, `.handoff("rom:shell")`.
- `docs/architecture/boot-plan.md`, `docs/architecture/boot-media-and-harness.md`: every verb mention (`handoff <program> [args…]`, the failed-handoff fall-through, the plan's closing pair). The only `exec` left in the two docs is "execution mode" in the icount paragraph — not the verb.
- `tests-integration/tests/disk_boot.rs` unchanged: its `hand_off` matches are a local variable, and the log strings it asserts do not change. Plans under `plans/` keep the old word (history), as the plan says.

Gate:

1. `grep -rnE "VERB_EXEC|Step::Exec|\.exec\(|\bexec (rom:|/bin)" --include=*.rs --include=*.md . | grep -v '^./plans/'` — prints nothing.
2. `cargo test -p system boot_plan` — 21 passed, 0 failed.
3. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` — `PASS check exit=0 head=48b7014c2d18 seconds=32`.
4. `ROSX_ARCH=x86_32 … suite.sh test32 cargo xtask test` — first run FAILED on `the_built_boot_disk_boots_to_the_disk_shell` only: `cargo xtask test` stamps the fresh kernel onto the pre-built disk, whose `INITRD.BIN` still carried the pre-rename init, so the new kernel's `handoff` steps decoded `UnknownVerb`. Not a code failure: `cargo xtask build x86_32` + `x86_64` refreshed both disks, and the rerun passed — `PASS test32 exit=0 head=48b7014c2d18 seconds=181`, 101 `test result: ok` lines, 0 FAILED; the `disk_boot` cases pass 4/4 including the built-disk case.
5. `ROSX_ARCH=x86_64 … suite.sh test64 cargo xtask test` — `PASS test64 exit=0 head=48b7014c2d18 seconds=177`, 101 ok lines, 0 FAILED.

What it proves: the verb is `handoff` everywhere outside `plans/`, the wire grammar decodes on both ports in QEMU, and the shipped logs the plan keeps are unchanged. The `system` grammar change is the one the plan records as maintainer-approved.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | scratch host FAT image formatted with bare mformat was refused by the engine (Unsupported); the repo's explicit FAT16 geometry flags were needed | ENV-TRAP | one scratch test rerun, ~5 min
M1 | cargo xtask test stamped the fresh kernel onto the stale pre-built disk whose INITRD.BIN still carried the pre-rename init: the_built_boot_disk_boots_to_the_disk_shell failed twice with UnknownVerb on handoff; cargo xtask build on both arches refreshed the disks, then both suites passed | ENV-TRAP | two failed suite runs plus diagnosis, ~15 min
