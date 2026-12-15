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

### M2 — the `conf` verb, the conf parser and init's recursion

M1 commit: `d0d8833`.

Edits:

- `system/src/boot_plan.rs`: `VERB_CONF = "conf"`, `Step::Conf { path }`, the `parse_step` arm (the path must decode as `Program::Vfs` — leading `/`, names something; anything else, an empty token from a double space, or any extra token is `Malformed`), `MAX_CONF_BYTES = 4096`, and `conf_lines(text)` yielding `(line number from 1, trimmed line)` for lines that are not blank and not `#` after trimming. Five new unit tests: the accept case, the six reject forms, blank/`#`/`\r` skipping with numbering across skipped lines, a last line without a newline, and every conf line kind parsing with `parse_step`. `BootPlan::conf` waits for M3, which gives it its caller.
- `apps/init/src/main.rs`: `run_plan` is now a thin caller of `run_steps(&rom, &steps[1..]) -> bool` (the old loop; `true` means a handoff succeeded); `run_one_step` holds the dispatch shared by the argv loop and the conf loop; `run_conf` connects `Vfs`, `stat`s, refuses a size above `MAX_CONF_BYTES`, `read_whole`s, checks UTF-8, disconnects **before** running the steps, then runs `conf_lines` with `[INIT] <path>:<number> malformed step …` logging. Log-and-continue everywhere; no loop guard (decision record).
- Behaviour on disk is unchanged: no shipped plan carries a `conf` step yet.

Choices the plan left open (all logged here, none deferred):

- `run_conf` carries its own numbered loop over `conf_lines` instead of calling `run_steps` directly, because the malformed log must carry the file line number the argv loop has no source for; both loops share `run_one_step`, so the dispatch is written once.
- A `read_whole` failure logs `[INIT] <path> cannot read: {error:?}` (the plan assigned logs to stat, size and UTF-8 but not to the read); a `Vfs::connect` failure logs `[INIT] <path> not available` like a stat error.
- `#` is recognised after trimming, so an indented comment is skipped too.

Gate:

1. `cargo test -p system boot_plan` — 26 passed, 0 failed (21 before, 5 new).
2. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` — `PASS check exit=0 head=d0d88335a2d1 seconds=23`.
3. `cargo xtask build x86_32` refreshed the prebuilt disk first (the M1 friction), then `ROSX_ARCH=x86_32 … suite.sh test32 cargo xtask test` — `PASS test32 exit=0 head=d0d88335a2d1 seconds=184`, 101 `test result: ok` lines, 0 FAILED; the `disk_boot` cases pass unchanged, proving the unchanged on-disk behaviour.

What it proves: the grammar accepts and rejects the `conf` line exactly as the plan says, `conf_lines` numbers and trims as specified, and init's recursion compiles and runs without changing any shipped boot.

### M3 — both ports add the step, and the integration cases

M2 commit: `dcb8241`.

Edits:

- `system/src/boot_plan.rs`: `BootPlan::conf(path)` (asserts like every builder call: non-empty, no spaces, `parse_program` must name a source) and its round-trip test. The M0 characterisation test became `the_shipped_plan_encodes_within_the_argument_budget`: it now builds the real 12-step shipped plan (with `.conf("/init.cfg")`), pins 13 arguments and the byte budget, and drops the now-spent slack-floor assertion.
- `arch/x86_64/src/main.rs`, `arch/x86_32/src/main.rs`: `.conf("/init.cfg")` between the mount step and the `/srv/pcid` service, identical on both ports.
- `tests-integration/tests/disk_boot.rs`: four new cases with the suite's skip rules and staging — nesting (`/init.cfg` with a comment, a blank line, `run /bin/mkdir /fromconf`, `conf /more.cfg`; `/more.cfg` with `run /bin/mkdir /nested`; both `[INIT] running /bin/mkdir` ordered before the hand-off; `ls` lists both), the missing file (`[INIT] /init.cfg not available` and still the shell), the conf `handoff /bin/shell` (exactly one `[INIT] handing over`, and no `[INIT] starting /srv/pcid` — the conf hand-off ends the plan), and the oversized file (`MAX_CONF_BYTES + 1` bytes of `#`, `[INIT] /init.cfg too large`, the plan continues).

Deviations (both apply rules the plan or the maintainer already fixed):

- The plan's fixture `/from-conf` is unrepresentable on FAT like `/init.conf` was: the engine's 8.3 fold refuses `-`. The fixture uses `/fromconf`; the plan's M3 text carries the note. Same class as the approved M0 amendment, no new decision needed.
- The nesting case waits for `rose>` before its first `ls` (the suite's own pattern): typing `ls` before the first prompt makes the expect match the initial prompt and return an empty listing.

Gate:

1. `cargo test -p system boot_plan` — 27 passed, 0 failed.
2. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` — `PASS check exit=0 head=dcb824100d70 seconds=15`.
3. Disks refreshed with `cargo xtask build` on both arches first (the M1 friction), then `ROSX_ARCH=x86_32 … suite.sh test32 cargo xtask test` — `PASS test32 exit=0 head=dcb824100d70 seconds=186`, 101 ok lines, 0 FAILED; `disk_boot` 8/8 including the four new cases.
4. `ROSX_ARCH=x86_64 … suite.sh test64 cargo xtask test` — `PASS test64 exit=0 head=dcb824100d70 seconds=177`, 101 ok lines, 0 FAILED; the new cases skip like the rest of `disk_boot` on x86_64.
5. `[IRQGUARD]` silent: the suites passed, and the gate's kernel checks include its assertions.

What it proves: a real `/init.cfg` on the FAT boot volume runs its steps in QEMU on x86_32 — including a nested `conf`, a `handoff` that ends the plan early, the missing-file and oversized refusals — and both ports boot the 12-step plan with no regression anywhere in either suite.

### M4 — docs

M3 commit: `6a3d8a9`.

Edits:

- `docs/architecture/boot-plan.md`: the invariant line the plan asked for (a conf file is plan grammar read from the mounted volume, at most 4 KiB, nesting unguarded, pointing at the decision record); the `conf <path>` verb in the grammar sentence; `conf /init.cfg` in the shared-plan enumeration with its new step count (twelve); the conf-file rules (skip and trim, same `parse_step` grammar, ROM tokens work, the 4096-byte whole-file refusal, the log-and-continue logs, the numbered malformed log, the conf `handoff` ending init); and the 8.3-fold naming fact with the reason the shipped name is `/init.cfg` — the lesson both M0 and the M3 fixture hit, now in the owning doc.
- `docs/architecture/boot-media-and-harness.md`: the plan sentence gains `conf /init.cfg` between the mount and the services; the `disk_boot` coverage list gains the four conf cases.

Gate:

1. `bash .claude/skills/design-review/scripts/docs-for.sh` — the changed paths name no stop-and-ask trigger (docs only); the seven review questions answered for the series.
2. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` — `PASS check exit=0 head=6a3d8a9014b3 seconds=16`.
3. `grep -rn "exec" docs/architecture/boot-plan.md docs/architecture/boot-media-and-harness.md` — the only hit is "execution mode" in the icount paragraph; no verb use.

What it proves: the docs claim exactly what the code does — the verb, the placement, the step count, the conf rules and the naming constraint that M0 proved.

## V — merge evidence

M4 commit: `b4c76a0`.

`PASS verify exit=0 head=b4c76a0e5307 seconds=340` — `cargo xtask verify` through the `xtask-verify` skill on the final milestone head: gate, build, integration on every arch, and boot-test all green (26 checkpoints, 0 failures, 0 skipped). Log: `target/suite-logs/verify.log`. The verdict belongs to head `b4c76a0`; the commit that records it is docs-only. Superseded as merge evidence by the follow-up round's `verify2` verdict on `d68adaf`, and then by review round 1's `verify3` verdict on `c7a7b69` (below).

## Follow-up round — x86_64 conf coverage (maintainer-directed, 2026-12-15)

The maintainer asked what proves conf execution and whether an integration test should cover x86_64 too; the answer chosen was "all four cases on both arches". The plan's M3 text already said the cases run "on every arch that the harness supports" — M0 had settled that the fat-disk harness works on x86_64 — so this applies the plan's own wording rather than widening scope.

Edits:

- `tests-integration/tests/disk_boot.rs`: the four conf cases use a new `conf_skip_reason()` (mtools only), like `elf_launch_failure.rs`; the legacy cases keep the x86_32-only `skip_reason()`.
- `docs/architecture/boot-media-and-harness.md`: the `disk_boot` sentence now says the legacy cases are x86_32-only and the conf cases run on both arches wherever mtools exists.

Gate:

1. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` — `PASS check exit=0 head=051ee83d2bd8 seconds=16`.
2. `ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=<abs> cargo test -p tests-integration --test disk_boot -- --test-threads=1 --nocapture` — 8 passed; the `--nocapture` run shows the four conf cases ran with no skip line while the three legacy cases still print `skipped:`. Conf execution with a real file is now proven on x86_64 too.
3. `PASS verify2 exit=0 head=d68adaf8ec69 seconds=345` — `cargo xtask verify` through the `xtask-verify` skill on the head that carries this change: gate, build, integration on every arch, and boot-test all green. Log: `target/suite-logs/verify2.log`. The x86_64 instance boots `disk_boot` 8/8 with the four conf cases really running. This verdict supersedes the `b4c76a0` one as the merge evidence; the commit recording it is docs-only.

## Review round 1 (PR #226 comments, 2026-12-15)

Two notes from `rghisi`'s review, neither blocking; both applied in one commit.

- **Note 1 — the plan's Status line** (`plans/init-conf-second-stage.md` L3): it still said "planned … Nothing in this plan is built yet". Fixed: the line now reads "executed", naming the impl log and the follow-up round.
- **Note 2 — the conf loop repeats `run_steps`' dispatch loop** (`apps/init/src/main.rs` L115): took the reviewer's first option, one shared function. `run_steps` now takes `origin: Option<&str>` and an `impl Iterator<Item = (usize, &'a str)>`: `run_plan` feeds it the argv lines numbered from 1 with `origin` set to `None`, so the malformed log keeps its unprefixed form; `run_conf` feeds it `conf_lines(text)` with `origin` set to `Some(path)`, so the malformed log keeps the `{path}:{number}` form. The copy is gone; `run_one_step` remains the single dispatch. This supersedes the M2 entry's "run_conf carries its own numbered loop" choice, which existed only because the plan prescribed `run_steps(rom, lines)` for the argv shape.

Gate:

1. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` — `PASS check exit=0 head=1039b03f2ca4 seconds=16` (first run failed at the cause: an anonymous lifetime in the `impl Trait` position; fixed with a named `'a`).
2. ROM and disks refreshed with `cargo xtask build` on both arches (the init binary changed), then `disk_boot` by hand on both arches — 8/8 on x86_32 (10.28 s) and 8/8 on x86_64 (5.56 s): the refactor changes no behaviour.
3. `PASS verify3 exit=0 head=c7a7b696ab58 seconds=348` — `cargo xtask verify` through the `xtask-verify` skill on the head carrying the review fixes: gate, build, integration on every arch, and boot-test all green. Log: `target/suite-logs/verify3.log`. This verdict supersedes the `d68adaf` one as the merge evidence; the commit recording it is docs-only.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | scratch host FAT image formatted with bare mformat was refused by the engine (Unsupported); the repo's explicit FAT16 geometry flags were needed | ENV-TRAP | one scratch test rerun, ~5 min
M1 | cargo xtask test stamped the fresh kernel onto the stale pre-built disk whose INITRD.BIN still carried the pre-rename init: the_built_boot_disk_boots_to_the_disk_shell failed twice with UnknownVerb on handoff; cargo xtask build on both arches refreshed the disks, then both suites passed | ENV-TRAP | two failed suite runs plus diagnosis, ~15 min
M3 | plan's fixture /from-conf carries a hyphen the engine's 8.3 fold refuses — same class as M0's /init.conf; applied the approved 8.3 naming to /fromconf | PLAN-DEFECT | one extra test iteration, ~5 min
review-round-1 | first gate run failed at the cause: anonymous lifetime in the impl Trait position of run_steps | TASK | one fix iteration, ~2 min
